//! A strict, minimal HTTP/1.1 response reader: status line, headers, and a body framed by
//! `Content-Length`, chunked coding or the end of the connection. It is attack surface, so
//! every size is capped and anything odd (folded headers, two different lengths, a coding it
//! cannot decode) is refused rather than guessed at.

use std::io::{self, Read};
use std::time::{Duration, Instant};

use crate::http_get::HttpError;

/// Status line plus headers, at most this many bytes.
pub const MAX_HEAD: usize = 16 * 1024;
const MAX_HEADERS: usize = 100;
const MAX_CHUNK_LINE: usize = 1024;
const READ_STEP: usize = 8 * 1024;

/// Something to read from; `arm` limits how long the next read may block.
pub trait Source: Read {
    fn arm(&mut self, _left: Duration) -> io::Result<()> {
        Ok(())
    }
}

impl Source for io::Cursor<Vec<u8>> {}

#[derive(Debug, PartialEq, Eq)]
pub struct Head {
    pub status: u16,
    headers: Vec<(String, String)>,
}

impl Head {
    /// The first header with this (lowercase) name.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.headers.iter().filter(move |(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

fn parse_head(bytes: &[u8]) -> Result<Head, HttpError> {
    let text = std::str::from_utf8(bytes).map_err(|_| HttpError::Protocol)?;
    let mut lines = text.split("\r\n");
    let status_line = lines.next().ok_or(HttpError::Protocol)?;
    let code = status_line
        .strip_prefix("HTTP/1.1 ")
        .or_else(|| status_line.strip_prefix("HTTP/1.0 "))
        .and_then(|rest| rest.get(..3))
        .filter(|code| code.bytes().all(|b| b.is_ascii_digit()))
        .ok_or(HttpError::Protocol)?;
    let status: u16 = code.parse().map_err(|_| HttpError::Protocol)?;
    let mut headers = Vec::new();
    for line in lines.filter(|l| !l.is_empty()) {
        if headers.len() >= MAX_HEADERS || line.starts_with([' ', '\t']) || line.contains(['\r', '\n', '\0']) {
            return Err(HttpError::Protocol);
        }
        let (name, value) = line.split_once(':').ok_or(HttpError::Protocol)?;
        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c.is_control()) {
            return Err(HttpError::Protocol);
        }
        headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
    }
    Ok(Head { status, headers })
}

enum Framing {
    Length(usize),
    Chunked,
    UntilClose,
}

fn framing_of(head: &Head) -> Result<Framing, HttpError> {
    let chunked = match head.all("transfer-encoding").collect::<Vec<_>>().as_slice() {
        [] => false,
        [only] if only.eq_ignore_ascii_case("chunked") => true,
        _ => return Err(HttpError::Protocol),
    };
    let mut lengths = head.all("content-length").map(|v| if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) { v.parse::<usize>().ok() } else { None });
    let length = match lengths.next() {
        None => None,
        Some(first) => {
            let first = first.ok_or(HttpError::Protocol)?;
            if lengths.any(|other| other != Some(first)) {
                return Err(HttpError::Protocol);
            }
            Some(first)
        }
    };
    if head.all("content-encoding").any(|v| !v.eq_ignore_ascii_case("identity")) {
        return Err(HttpError::Protocol);
    }
    match (chunked, length) {
        (true, Some(_)) => Err(HttpError::Protocol),
        (true, None) => Ok(Framing::Chunked),
        (false, Some(n)) => Ok(Framing::Length(n)),
        (false, None) => Ok(Framing::UntilClose),
    }
}

/// Buffered reader over a `Source`, with one deadline for everything it reads.
pub struct Wire<S: Source> {
    src: S,
    buf: Vec<u8>,
    pos: usize,
    deadline: Instant,
}

impl<S: Source> Wire<S> {
    pub fn new(src: S, deadline: Instant) -> Self {
        Self { src, buf: Vec::new(), pos: 0, deadline }
    }

    /// Bytes read past what was consumed so far.
    pub fn buffered(&self) -> usize {
        self.buf.len() - self.pos
    }

    pub fn into_inner(self) -> S {
        self.src
    }

    /// Reads more bytes; `Ok(false)` at the end of the connection.
    fn fill(&mut self) -> Result<bool, HttpError> {
        let left = self.deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or(HttpError::Network)?;
        self.src.arm(left).map_err(|_| HttpError::Network)?;
        if self.pos > 0 && self.pos == self.buf.len() {
            self.buf.clear();
            self.pos = 0;
        }
        let mut step = [0u8; READ_STEP];
        match self.src.read(&mut step) {
            Ok(0) => Ok(false),
            Ok(n) => {
                self.buf.extend_from_slice(&step[..n]);
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => Err(HttpError::Tls),
            Err(_) => Err(HttpError::Network),
        }
    }

    /// Status line and headers; the body starts right after.
    pub fn read_head(&mut self) -> Result<Head, HttpError> {
        loop {
            let window = &self.buf[self.pos..];
            if let Some(end) = window.windows(4).position(|w| w == b"\r\n\r\n") {
                if end > MAX_HEAD {
                    return Err(HttpError::Protocol);
                }
                let head = parse_head(&window[..end])?;
                self.pos += end + 4;
                return Ok(head);
            }
            if window.len() > MAX_HEAD {
                return Err(HttpError::Protocol);
            }
            if !self.fill()? {
                return Err(HttpError::Network);
            }
        }
    }

    /// The body of an answer, at most `max` bytes; `TooBig` otherwise.
    pub fn read_body(&mut self, head: &Head, max: usize) -> Result<Vec<u8>, HttpError> {
        match framing_of(head)? {
            Framing::Length(n) if n > max => Err(HttpError::TooBig),
            Framing::Length(n) => {
                let mut body = Vec::with_capacity(n.min(READ_STEP));
                self.take_exact(n, &mut body)?;
                Ok(body)
            }
            Framing::Chunked => self.read_chunked(max),
            Framing::UntilClose => self.read_until_close(max),
        }
    }

    fn take_exact(&mut self, mut n: usize, out: &mut Vec<u8>) -> Result<(), HttpError> {
        while n > 0 {
            if self.buffered() == 0 && !self.fill()? {
                return Err(HttpError::Network); // the connection ended before the promised bytes
            }
            let take = n.min(self.buffered());
            out.extend_from_slice(&self.buf[self.pos..self.pos + take]);
            self.pos += take;
            n -= take;
        }
        Ok(())
    }

    fn read_until_close(&mut self, max: usize) -> Result<Vec<u8>, HttpError> {
        let mut body = Vec::new();
        loop {
            if body.len() + self.buffered() > max {
                return Err(HttpError::TooBig);
            }
            body.extend_from_slice(&self.buf[self.pos..]);
            self.pos = self.buf.len();
            if !self.fill()? {
                return Ok(body);
            }
        }
    }

    /// One line without its `\r\n`, at most `limit` bytes.
    fn read_line(&mut self, limit: usize) -> Result<Vec<u8>, HttpError> {
        loop {
            let window = &self.buf[self.pos..];
            if let Some(end) = window.windows(2).position(|w| w == b"\r\n") {
                let line = window[..end].to_vec();
                self.pos += end + 2;
                return Ok(line);
            }
            if window.len() > limit {
                return Err(HttpError::Protocol);
            }
            if !self.fill()? {
                return Err(HttpError::Network);
            }
        }
    }

    fn read_chunked(&mut self, max: usize) -> Result<Vec<u8>, HttpError> {
        let mut body = Vec::new();
        loop {
            let line = self.read_line(MAX_CHUNK_LINE)?;
            let hex = line.split(|b| *b == b';').next().unwrap_or_default();
            let size = std::str::from_utf8(hex)
                .ok()
                .map(str::trim)
                .filter(|h| !h.is_empty() && h.len() <= 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                .and_then(|h| usize::from_str_radix(h, 16).ok())
                .ok_or(HttpError::Protocol)?;
            if size == 0 {
                return self.skip_trailers().map(|()| body);
            }
            if size > max - body.len().min(max) || body.len() + size > max {
                return Err(HttpError::TooBig);
            }
            self.take_exact(size, &mut body)?;
            if !self.read_line(2)?.is_empty() {
                return Err(HttpError::Protocol);
            }
        }
    }

    fn skip_trailers(&mut self) -> Result<(), HttpError> {
        let mut total = 0;
        loop {
            let line = self.read_line(MAX_CHUNK_LINE)?;
            if line.is_empty() {
                return Ok(());
            }
            total += line.len();
            if total > MAX_HEAD {
                return Err(HttpError::Protocol);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(bytes: &[u8]) -> Wire<io::Cursor<Vec<u8>>> {
        Wire::new(io::Cursor::new(bytes.to_vec()), Instant::now() + Duration::from_secs(5))
    }

    fn read(bytes: &[u8], max: usize) -> Result<(u16, Vec<u8>), HttpError> {
        let mut w = wire(bytes);
        let head = w.read_head()?;
        let body = w.read_body(&head, max)?;
        Ok((head.status, body))
    }

    #[test]
    fn content_length_is_read_exactly_and_the_rest_is_left_alone() {
        let (status, body) = read(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloEXTRA", 100).unwrap();
        assert_eq!((status, body.as_slice()), (200, &b"hello"[..]));
    }

    #[test]
    fn chunked_bodies_with_extensions_and_trailers_are_decoded() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n5;ext=1\r\nhello\r\n6\r\n world\r\n0\r\nX-Trailer: 1\r\n\r\n";
        assert_eq!(read(raw, 100).unwrap().1, b"hello world");
    }

    #[test]
    fn a_body_without_a_length_ends_with_the_connection() {
        assert_eq!(read(b"HTTP/1.0 200 OK\r\n\r\nabc", 100).unwrap().1, b"abc");
    }

    #[test]
    fn bodies_over_the_limit_are_too_big_in_every_framing() {
        assert_eq!(read(b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\nhello world", 10), Err(HttpError::TooBig));
        assert_eq!(read(b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999999999999\r\n\r\n", 10), Err(HttpError::Protocol));
        assert_eq!(read(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n6\r\nhello \r\n6\r\nworld!\r\n0\r\n\r\n", 10), Err(HttpError::TooBig));
        assert_eq!(read(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n", 10), Err(HttpError::TooBig));
        assert_eq!(read(b"HTTP/1.1 200 OK\r\n\r\n0123456789ab", 10), Err(HttpError::TooBig));
    }

    #[test]
    fn a_huge_header_block_is_refused() {
        let mut raw = b"HTTP/1.1 200 OK\r\nX-Big: ".to_vec();
        raw.extend(std::iter::repeat(b'a').take(MAX_HEAD + 10));
        raw.extend_from_slice(b"\r\n\r\n");
        assert_eq!(wire(&raw).read_head(), Err(HttpError::Protocol));
        let mut many = b"HTTP/1.1 200 OK\r\n".to_vec();
        for i in 0..=MAX_HEADERS {
            many.extend_from_slice(format!("X-{i}: v\r\n").as_bytes());
        }
        many.extend_from_slice(b"\r\n");
        assert_eq!(wire(&many).read_head(), Err(HttpError::Protocol));
    }

    #[test]
    fn malformed_heads_are_refused() {
        for raw in [
            &b"garbage\r\n\r\n"[..],
            b"HTTP/2 200 OK\r\n\r\n",
            b"HTTP/1.1 2x0 OK\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nno colon here\r\n\r\n",
            b"HTTP/1.1 200 OK\r\n folded: header\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nBad Name: x\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nX: a\0b\r\n\r\n",
        ] {
            assert_eq!(wire(raw).read_head(), Err(HttpError::Protocol), "{:?}", String::from_utf8_lossy(raw));
        }
    }

    #[test]
    fn ambiguous_or_undecodable_framing_is_refused() {
        for raw in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nContent-Length: 4\r\n\r\nabc"[..],
            b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: +3\r\n\r\nabc",
            b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 3\r\n\r\nabc",
        ] {
            assert_eq!(read(raw, 100), Err(HttpError::Protocol), "{:?}", String::from_utf8_lossy(raw));
        }
    }

    #[test]
    fn truncated_answers_are_network_errors() {
        assert_eq!(read(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc", 100), Err(HttpError::Network));
        assert_eq!(read(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel", 100), Err(HttpError::Network));
        assert_eq!(read(b"HTTP/1.1 200 OK\r\nContent-Le", 100), Err(HttpError::Network));
    }

    #[test]
    fn bad_chunk_framing_is_refused() {
        assert_eq!(read(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n", 100), Err(HttpError::Protocol));
        assert_eq!(read(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabcXX0\r\n\r\n", 100), Err(HttpError::Protocol));
    }

    #[test]
    fn the_location_header_is_found_whatever_its_case() {
        let head = wire(b"HTTP/1.1 301 Moved\r\nLoCaTiOn:  https://b.example/x \r\n\r\n").read_head().unwrap();
        assert_eq!((head.status, head.header("location")), (301, Some("https://b.example/x")));
    }
}
