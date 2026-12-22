//! A small client for Obscura's MCP server over HTTP (`POST /mcp`, JSON-RPC, bearer token).
//! Obscura offers many tools, among them clicks, form filling, script evaluation, cookies and
//! storage. This client can call exactly two of them, `browser_navigate` and `browser_markdown`:
//! the `Tool` enum is the whole allowlist, so no code path can name any other tool.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// Most bytes accepted in one reply.
const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;
/// Longest line of the reply head.
const MAX_HEAD_LINE: u64 = 16 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// A page can take a while: Obscura's own navigation limit is 30 s.
const CALL_TIMEOUT: Duration = Duration::from_secs(60);
const PROTOCOL_VERSION: &str = "2024-11-05";

/// The tools Godri may call. Nothing else is reachable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Navigate,
    Markdown,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::Navigate => "browser_navigate",
            Self::Markdown => "browser_markdown",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum McpError {
    /// The helper did not answer in time, or died while starting.
    NotReady,
    /// The connection failed or the reply was not HTTP.
    Transport,
    /// HTTP status other than 200, for example 401 for a wrong token.
    Status(u16),
    /// The reply was too big or not the JSON we expect.
    BadReply,
    /// The tool ran and reported an error (a page that did not load, for example).
    Tool,
    /// The helper answered a request that carried no token: it does not enforce the token, so
    /// any local program could drive it. Godri refuses to use it.
    Unprotected,
}

pub struct HttpMcp {
    addr: SocketAddr,
    token: String,
    session: Option<String>,
    next_id: u64,
}

impl HttpMcp {
    /// Waits until the helper on `port` answers `initialize`, up to `wait`. `alive` says whether
    /// the process is still running, so a helper that died ends the wait at once.
    pub fn connect(port: u16, token: &str, wait: Duration, mut alive: impl FnMut() -> bool) -> Result<Self, McpError> {
        let mut client = Self { addr: SocketAddr::from((Ipv4Addr::LOCALHOST, port)), token: token.to_string(), session: None, next_id: 1 };
        let deadline = Instant::now() + wait;
        loop {
            if !alive() {
                return Err(McpError::NotReady);
            }
            if TcpStream::connect_timeout(&client.addr, CONNECT_TIMEOUT).is_ok() {
                match client.initialize() {
                    Ok(()) => return client.require_token().map(|()| client),
                    Err(McpError::Status(401 | 403)) => return Err(McpError::Status(401)),
                    Err(_) => {}
                }
            }
            if Instant::now() >= deadline {
                return Err(McpError::NotReady);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// A request without the token must be refused. If the helper ignores `OBSCURA_MCP_TOKEN`,
    /// its tools (clicks, scripts, cookies) would be open to every local program.
    /// A lost connection proves neither case: it stays an error of its own.
    fn require_token(&self) -> Result<(), McpError> {
        let body = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": PROTOCOL_VERSION, "capabilities": {}, "clientInfo": {"name": "godri", "version": "0"}}}).to_string();
        match self.post(&body, true, false) {
            Err(McpError::Status(401 | 403)) => Ok(()),
            Err(McpError::Transport) => Err(McpError::Transport),
            _ => Err(McpError::Unprotected),
        }
    }

    fn initialize(&mut self) -> Result<(), McpError> {
        let params = json!({"protocolVersion": PROTOCOL_VERSION, "capabilities": {}, "clientInfo": {"name": "godri", "version": "0"}});
        self.request("initialize", params)?;
        self.notify("notifications/initialized");
        Ok(())
    }

    /// Calls `tool` and returns its text.
    pub fn call(&mut self, tool: Tool, arguments: Value) -> Result<String, McpError> {
        let result = self.request("tools/call", json!({"name": tool.name(), "arguments": arguments}))?;
        let text: String = result
            .get("content")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter(|i| i["type"] == "text").filter_map(|i| i["text"].as_str()).collect::<Vec<_>>().join("\n"))
            .ok_or(McpError::BadReply)?;
        if result.get("isError").and_then(Value::as_bool).unwrap_or(false) { Err(McpError::Tool) } else { Ok(text) }
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, McpError> {
        let id = self.next_id;
        self.next_id += 1;
        let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
        let reply = self.post(&body, true, true)?;
        let value = parse_reply_body(&reply.body)?;
        if value.get("id") != Some(&json!(id)) || value.get("error").is_some() {
            return Err(McpError::BadReply);
        }
        if method == "initialize" {
            self.session = reply.session;
        }
        value.get("result").cloned().ok_or(McpError::BadReply)
    }

    /// A notification has no id and no answer worth reading.
    fn notify(&mut self, method: &str) {
        let body = json!({"jsonrpc": "2.0", "method": method}).to_string();
        let _ = self.post(&body, false, true);
    }

    fn post(&self, body: &str, read_body: bool, with_token: bool) -> Result<Reply, McpError> {
        let mut stream = TcpStream::connect_timeout(&self.addr, CONNECT_TIMEOUT).map_err(|_| McpError::Transport)?;
        let timeout = if read_body { CALL_TIMEOUT } else { Duration::from_secs(2) };
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(CALL_TIMEOUT));
        let session = self.session.as_ref().map(|s| format!("Mcp-Session-Id: {s}\r\n")).unwrap_or_default();
        let auth = if with_token { format!("Authorization: Bearer {}\r\n", self.token) } else { String::new() };
        let head = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{auth}Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMcp-Protocol-Version: {PROTOCOL_VERSION}\r\n{session}Content-Length: {}\r\nConnection: close\r\n\r\n",
            self.addr.port(),
            body.len()
        );
        stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body.as_bytes())).map_err(|_| McpError::Transport)?;
        read_reply(stream, read_body)
    }
}

#[derive(Debug)]
struct Reply {
    body: Vec<u8>,
    session: Option<String>,
}

fn read_reply(source: impl Read, read_body: bool) -> Result<Reply, McpError> {
    let mut reader = BufReader::new(source);
    let status_line = read_line(&mut reader)?;
    let status: u16 = status_line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or(McpError::Transport)?;
    let (mut length, mut chunked, mut session) = (None, false, None);
    loop {
        let line = read_line(&mut reader)?;
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse::<usize>().ok(),
            "transfer-encoding" => chunked = value.eq_ignore_ascii_case("chunked"),
            "mcp-session-id" => session = Some(value.chars().filter(|c| c.is_ascii_graphic()).take(200).collect()),
            _ => {}
        }
    }
    if !(200..300).contains(&status) {
        return Err(McpError::Status(status));
    }
    if !read_body {
        return Ok(Reply { body: Vec::new(), session });
    }
    let body = if chunked { read_chunked(&mut reader)? } else { read_sized(&mut reader, length)? };
    Ok(Reply { body, session })
}

fn read_line(reader: &mut impl BufRead) -> Result<String, McpError> {
    let mut line = String::new();
    reader.by_ref().take(MAX_HEAD_LINE).read_line(&mut line).map_err(|_| McpError::Transport)?;
    if line.is_empty() || !line.ends_with('\n') {
        return Err(McpError::Transport);
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn read_sized(reader: &mut impl Read, length: Option<usize>) -> Result<Vec<u8>, McpError> {
    let mut body = Vec::new();
    match length {
        Some(n) if n > MAX_REPLY_BYTES => return Err(McpError::BadReply),
        Some(n) => {
            body.resize(n, 0);
            reader.read_exact(&mut body).map_err(|_| McpError::Transport)?;
        }
        None => {
            reader.take(MAX_REPLY_BYTES as u64 + 1).read_to_end(&mut body).map_err(|_| McpError::Transport)?;
            if body.len() > MAX_REPLY_BYTES {
                return Err(McpError::BadReply);
            }
        }
    }
    Ok(body)
}

fn read_chunked(reader: &mut impl BufRead) -> Result<Vec<u8>, McpError> {
    let mut body = Vec::new();
    loop {
        let size_line = read_line(reader)?;
        let size = usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16).map_err(|_| McpError::Transport)?;
        if size == 0 {
            return Ok(body);
        }
        // The helper picks `size`: the sum must not wrap around the limit.
        let total = body.len().checked_add(size).filter(|n| *n <= MAX_REPLY_BYTES).ok_or(McpError::BadReply)?;
        let start = body.len();
        body.resize(total, 0);
        reader.read_exact(&mut body[start..]).map_err(|_| McpError::Transport)?;
        read_line(reader)?;
    }
}

/// The JSON of a reply: plain JSON, or the first `data:` line of an event stream.
fn parse_reply_body(body: &[u8]) -> Result<Value, McpError> {
    let text = std::str::from_utf8(body).map_err(|_| McpError::BadReply)?.trim();
    let json = if text.starts_with('{') { text } else { text.lines().find_map(|l| l.strip_prefix("data:")).map(str::trim).ok_or(McpError::BadReply)? };
    serde_json::from_str(json).map_err(|_| McpError::BadReply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::obscura::fake::FakeObscura;

    const TOKEN: &str = "t0ken";

    fn connect(fake: &FakeObscura) -> HttpMcp {
        HttpMcp::connect(fake.port(), TOKEN, Duration::from_secs(3), || true).expect("connect")
    }

    #[test]
    fn it_navigates_and_reads_the_page_as_text() {
        let fake = FakeObscura::start(TOKEN, &[("http://news.test/a", "# Title\nbody text")]);
        let mut client = connect(&fake);
        client.call(Tool::Navigate, json!({"url": "http://news.test/a"})).unwrap();
        assert_eq!(client.call(Tool::Markdown, json!({})).unwrap(), "# Title\nbody text");
        assert_eq!(fake.tools_called(), ["browser_navigate", "browser_markdown"]);
    }

    #[test]
    fn a_tool_error_is_an_error_not_text() {
        let fake = FakeObscura::start(TOKEN, &[]);
        let mut client = connect(&fake);
        assert_eq!(client.call(Tool::Navigate, json!({"url": "http://missing.test/"})).unwrap_err(), McpError::Tool);
    }

    #[test]
    fn a_wrong_token_is_refused_at_once() {
        let fake = FakeObscura::start(TOKEN, &[]);
        let result = HttpMcp::connect(fake.port(), "wrong", Duration::from_secs(3), || true);
        assert!(matches!(result, Err(McpError::Status(401))));
        assert!(fake.tools_called().is_empty());
    }

    #[test]
    fn a_helper_that_died_ends_the_wait_and_a_silent_port_times_out() {
        let port = crate::obscura::process::free_loopback_port().unwrap();
        assert!(matches!(HttpMcp::connect(port, TOKEN, Duration::from_secs(5), || false), Err(McpError::NotReady)));
        // Each try is followed by a 100 ms sleep, so a 300 ms wait asks `alive` at most 4 times
        // however loaded the machine is.
        let mut tries = 0;
        let silent = HttpMcp::connect(port, TOKEN, Duration::from_millis(300), || {
            tries += 1;
            tries <= 4
        });
        assert!(matches!(silent, Err(McpError::NotReady)));
        assert!((1..=4).contains(&tries), "{tries}");
    }

    #[test]
    fn a_helper_that_ignores_the_token_is_refused() {
        let fake = FakeObscura::start("", &[]);
        let result = HttpMcp::connect(fake.port(), TOKEN, Duration::from_secs(5), || true);
        assert!(matches!(result, Err(McpError::Unprotected)));
    }

    #[test]
    fn a_lost_connection_during_the_token_check_is_a_transport_error() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || drop(listener.accept()));
        let client = HttpMcp { addr, token: TOKEN.to_string(), session: None, next_id: 1 };
        assert_eq!(client.require_token(), Err(McpError::Transport));
    }

    #[test]
    fn the_session_id_from_initialize_is_sent_back() {
        let fake = FakeObscura::start(TOKEN, &[("http://a.test/", "x")]);
        let mut client = connect(&fake);
        client.call(Tool::Navigate, json!({"url": "http://a.test/"})).unwrap();
        assert_eq!(fake.last_session().as_deref(), Some("sess-1"));
    }

    #[test]
    fn replies_in_chunks_or_as_an_event_stream_are_understood() {
        let chunked = b"4\r\nabcd\r\n3\r\nefg\r\n0\r\n\r\n".to_vec();
        assert_eq!(read_chunked(&mut BufReader::new(&chunked[..])).unwrap(), b"abcdefg");
        let sse = parse_reply_body(b"event: message\ndata: {\"id\":1}\n\n").unwrap();
        assert_eq!(sse["id"], 1);
        assert_eq!(parse_reply_body(b"nonsense").unwrap_err(), McpError::BadReply);
    }

    #[test]
    fn chunk_sizes_that_overflow_or_pass_the_limit_are_refused_without_allocating() {
        let first = "4\r\nabcd\r\n";
        for size in [usize::MAX, usize::MAX - 3, usize::MAX - 4, MAX_REPLY_BYTES - 3] {
            let raw = format!("{first}{size:x}\r\n");
            assert_eq!(read_chunked(&mut BufReader::new(raw.as_bytes())).unwrap_err(), McpError::BadReply, "size {size:x}");
        }
        let alone = format!("{:x}\r\n", usize::MAX);
        assert_eq!(read_chunked(&mut BufReader::new(alone.as_bytes())).unwrap_err(), McpError::BadReply);
        let two_halves = format!("{:x}\r\n{}\r\n{:x}\r\n", MAX_REPLY_BYTES / 2, "a".repeat(MAX_REPLY_BYTES / 2), MAX_REPLY_BYTES / 2 + 1);
        assert_eq!(read_chunked(&mut BufReader::new(two_halves.as_bytes())).unwrap_err(), McpError::BadReply);
    }

    #[test]
    fn a_reply_with_a_content_length_is_read_to_that_length() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\ncontent-length: 7\r\nMcp-Session-Id: s9\r\n\r\n{\"a\":1}trailing";
        let reply = read_reply(&raw[..], true).unwrap();
        assert_eq!(reply.body, b"{\"a\":1}");
        assert_eq!(reply.session.as_deref(), Some("s9"));
        assert_eq!(read_reply(&b"HTTP/1.1 500 Oops\r\n\r\n"[..], true).unwrap_err(), McpError::Status(500));
        assert_eq!(read_reply(&b"garbage"[..], true).unwrap_err(), McpError::Transport);
    }

    #[test]
    fn an_oversized_reply_is_refused() {
        assert_eq!(read_sized(&mut &b""[..], Some(MAX_REPLY_BYTES + 1)).unwrap_err(), McpError::BadReply);
        let huge = format!("{:x}\r\n", MAX_REPLY_BYTES + 1);
        assert_eq!(read_chunked(&mut BufReader::new(huge.as_bytes())).unwrap_err(), McpError::BadReply);
    }

    #[test]
    fn prop_mcp_wire_caps_reject_oversized_or_wrapping_chunks() {
        crate::proptest::check("obscura_mcp_caps", 0x119_0014, 300, |rng| {
            let over = MAX_REPLY_BYTES + 1 + rng.gen_range(10_000);
            if read_sized(&mut &b""[..], Some(over)) != Err(McpError::BadReply) {
                return Err(format!("read_sized accepted {over}"));
            }
            let huge_chunk = format!("{:x}\r\n", over);
            if read_chunked(&mut BufReader::new(huge_chunk.as_bytes())) != Err(McpError::BadReply) {
                return Err("read_chunked accepted oversized chunk".into());
            }
            let fuzz = rng.gen_adversarial_str(100);
            let _ = parse_reply_body(fuzz.as_bytes());
            let _ = read_reply(fuzz.as_bytes(), true);
            Ok(())
        });
    }
}
