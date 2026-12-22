//! Pure incremental parser for the model stream formats: server-sent events (OpenAI,
//! LM Studio, Anthropic) and newline-delimited JSON (Ollama native). It only splits frames
//! and bounds memory; it does not interpret JSON or know about providers.
//!
//! Limits: one line at most `MAX_LINE` bytes and the whole input at most `MAX_TOTAL` bytes.
//! Bytes are accumulated until a line ends, so a line (and a UTF-8 character) may be split
//! across any number of `feed` calls.

/// Longest accepted line, in bytes.
pub const MAX_LINE: usize = 64 * 1024;
/// Longest accepted stream, in bytes.
pub const MAX_TOTAL: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SseError {
    /// A line passed `MAX_LINE` bytes before its end.
    LineTooLong,
    /// The stream passed `MAX_TOTAL` bytes.
    TooBig,
}

/// One complete item from the stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The joined `data:` payload of one SSE event, or one NDJSON line.
    Data(String),
    /// The `[DONE]` sentinel.
    Done,
    /// A size limit was passed; no more events follow.
    Error(SseError),
}

#[derive(Default)]
pub struct SseParser {
    line: Vec<u8>,
    data: Vec<u8>,
    has_data: bool,
    total: usize,
    finished: bool,
    failed: bool,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds bytes and returns every event completed by them. After an error or `[DONE]`
    /// later calls return nothing.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Event> {
        let mut out = Vec::new();
        if self.finished || self.failed || bytes.is_empty() {
            return out;
        }
        if self.total.saturating_add(bytes.len()) > MAX_TOTAL {
            self.failed = true;
            out.push(Event::Error(SseError::TooBig));
            return out;
        }
        self.total += bytes.len();
        for &b in bytes {
            if b == b'\n' {
                let line = std::mem::take(&mut self.line);
                self.process_line(&line, &mut out);
                if self.finished || self.failed {
                    break;
                }
            } else {
                self.line.push(b);
                if self.line.len() > MAX_LINE {
                    self.failed = true;
                    self.line.clear();
                    self.data.clear();
                    self.has_data = false;
                    out.push(Event::Error(SseError::LineTooLong));
                    break;
                }
            }
        }
        out
    }

    /// Processes a final line and event that did not end with a newline (end of stream).
    pub fn finish(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        if self.finished || self.failed {
            return out;
        }
        if !self.line.is_empty() {
            let line = std::mem::take(&mut self.line);
            self.process_line(&line, &mut out);
        }
        if !self.finished && !self.failed && self.has_data {
            self.dispatch(&mut out);
        }
        out
    }

    fn process_line(&mut self, raw: &[u8], out: &mut Vec<Event>) {
        if self.finished || self.failed {
            return;
        }
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if line.is_empty() {
            if self.has_data {
                self.dispatch(out);
            }
            return;
        }
        if line[0] == b':' {
            return;
        }
        // Ollama native and other NDJSON lines are bare JSON objects.
        if line[0] == b'{' {
            let text = String::from_utf8_lossy(line).into_owned();
            if text.trim() == "[DONE]" {
                self.finished = true;
                out.push(Event::Done);
            } else {
                out.push(Event::Data(text));
            }
            return;
        }
        if line == b"[DONE]" {
            self.finished = true;
            out.push(Event::Done);
            return;
        }
        let (field, value) = match line.iter().position(|&b| b == b':') {
            Some(at) => (&line[..at], Some(&line[at + 1..])),
            None => (line, None),
        };
        if field != b"data" {
            return;
        }
        let value = value.map_or(&[][..], |v| v.strip_prefix(b" ").unwrap_or(v));
        if self.has_data {
            self.data.push(b'\n');
        }
        self.data.extend_from_slice(value);
        self.has_data = true;
    }

    fn dispatch(&mut self, out: &mut Vec<Event>) {
        let bytes = std::mem::take(&mut self.data);
        self.has_data = false;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if text.trim() == "[DONE]" {
            self.finished = true;
            out.push(Event::Done);
        } else {
            out.push(Event::Data(text));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(text: &str) -> Event {
        Event::Data(text.to_string())
    }

    #[test]
    fn splits_lines_and_utf8_across_chunks() {
        let mut p = SseParser::new();
        assert_eq!(p.feed(b"data: {\"text\":\"caf\xc3"), Vec::<Event>::new());
        assert_eq!(p.feed(b"\xa9\"}\n"), Vec::<Event>::new());
        assert_eq!(p.feed(b"\n"), vec![data("{\"text\":\"café\"}")]);
    }

    #[test]
    fn crlf_comments_and_events_without_data_are_ignored() {
        let mut p = SseParser::new();
        let ev = p.feed(b": keepalive\r\n\r\nevent: ping\r\n\r\nid: 7\r\n\r\ndata: a\r\n\r\n");
        assert_eq!(ev, vec![data("a")]);
    }

    #[test]
    fn multiline_data_is_joined_with_newlines() {
        let mut p = SseParser::new();
        assert_eq!(p.feed(b"data: linha1\ndata: linha2\n\n"), vec![data("linha1\nlinha2")]);
    }

    #[test]
    fn done_sentinel_ends_the_stream() {
        let mut p = SseParser::new();
        assert_eq!(p.feed(b"data: oi\n\ndata: [DONE]\n\ndata: depois\n\n"), vec![data("oi"), Event::Done]);
    }

    #[test]
    fn ndjson_lines_emit_data() {
        let mut p = SseParser::new();
        let ev = p.feed(b"{\"message\":{\"content\":\"oi\"}}\n{\"done\":true}\r\n");
        assert_eq!(ev, vec![data("{\"message\":{\"content\":\"oi\"}}"), data("{\"done\":true}")]);
    }

    #[test]
    fn a_giant_line_fails_without_waiting_for_its_end() {
        let mut p = SseParser::new();
        let mut bytes = b"data: ".to_vec();
        bytes.extend(std::iter::repeat(b'x').take(MAX_LINE));
        let ev = p.feed(&bytes);
        assert!(ev.contains(&Event::Error(SseError::LineTooLong)), "{ev:?}");
        assert!(p.feed(b"\n\ndata: ok\n\n").is_empty(), "no more events after an error");
    }

    #[test]
    fn a_line_at_the_limit_is_accepted() {
        let mut p = SseParser::new();
        let mut line = b"data: ".to_vec();
        line.extend(std::iter::repeat(b'x').take(MAX_LINE - 6));
        line.extend_from_slice(b"\n\n");
        let ev = p.feed(&line);
        assert!(matches!(ev.as_slice(), [Event::Data(s)] if s.len() == MAX_LINE - 6), "{}", ev.len());
    }

    #[test]
    fn total_limit_is_enforced() {
        let mut p = SseParser::new();
        let line = b": keepalive\n";
        let mut got_error = false;
        for _ in 0..(MAX_TOTAL / line.len() + 2) {
            if p.feed(line).iter().any(|e| *e == Event::Error(SseError::TooBig)) {
                got_error = true;
                break;
            }
        }
        assert!(got_error, "a stream over MAX_TOTAL must fail");
        assert!(p.feed(line).is_empty(), "no more events after an error");
    }

    #[test]
    fn finish_flushes_an_unterminated_event() {
        let mut p = SseParser::new();
        assert!(p.feed(b"data: oi").is_empty());
        assert_eq!(p.finish(), vec![data("oi")]);
    }
}
