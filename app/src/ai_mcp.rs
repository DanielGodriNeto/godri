//! External MCP servers: validation of the saved list and a handshake probe. The probe sends
//! only `initialize` and `notifications/initialized` (JSON-RPC over HTTP POST); it never calls
//! a tool and never stores a token or any other header from the server.
//!
//! Rules: https for remote hosts, plain http only for loopback (`localhost`, 127/8, ::1), no
//! user name, password, query or fragment. At most 10 servers, name up to 40 characters.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use serde_json::{json, Value};
use url::{Host, Url};

pub const MAX_MCP_SERVERS: usize = 10;
pub const MAX_NAME_CHARS: usize = 40;
pub const PROTOCOL_VERSION: &str = "2024-11-05";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const IO_TIMEOUT: Duration = Duration::from_secs(4);
const WINHTTP_TIMEOUT_MS: i32 = 4000;
const MAX_HEAD_LINE: usize = 16 * 1024;
const MAX_HEADERS: usize = 100;
const MAX_BODY: usize = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpEndpoint {
    pub https: bool,
    /// Domain or IP without brackets, for connecting and the Host header.
    pub host: String,
    pub port: u16,
    pub path: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum McpTestError {
    BadUrl,
    Connect,
    Status(u16),
    BadReply,
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Checks an MCP server address; `None` when it breaks any rule.
pub fn parse_url(raw: &str) -> Option<McpEndpoint> {
    let url = Url::parse(raw.trim()).ok()?;
    let https = match url.scheme() {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    if !https && !is_loopback(&url) {
        return None;
    }
    let host = match url.host()? {
        Host::Domain(name) => {
            if !crate::settings::is_host_name(name) {
                return None;
            }
            name.to_string()
        }
        Host::Ipv4(ip) => ip.to_string(),
        Host::Ipv6(ip) => ip.to_string(),
    };
    let port = url.port_or_known_default()?;
    let path = match url.path() {
        "" => "/".to_string(),
        p => p.to_string(),
    };
    Some(McpEndpoint { https, host, port, path })
}

/// Trims and checks one saved server.
pub fn validate_server(name: &str, url: &str) -> Result<McpServer, &'static str> {
    let name: String = name.chars().filter(|c| !c.is_control()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err("Dê um nome ao servidor MCP.");
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err("O nome do servidor MCP é longo demais (máx. 40).");
    }
    let url = url.trim();
    if parse_url(url).is_none() {
        return Err("Endereço inválido: use https:// (http:// só para este computador), sem usuário, senha, ? ou #.");
    }
    Ok(McpServer { name, url: url.to_string() })
}

/// Valid servers of the `mcpServers` setting, in order, at most `MAX_MCP_SERVERS`.
pub fn from_settings(settings: &Value) -> Vec<McpServer> {
    let Some(list) = settings.get("mcpServers").and_then(Value::as_array) else { return Vec::new() };
    let mut out = Vec::new();
    for item in list {
        if out.len() >= MAX_MCP_SERVERS {
            break;
        }
        let (Some(name), Some(url)) = (item.get("name").and_then(Value::as_str), item.get("url").and_then(Value::as_str)) else { continue };
        if let Ok(server) = validate_server(name, url) {
            out.push(server);
        }
    }
    out
}

/// The JSON for `onMcpTest`: fixed sentences, never server or network text.
pub fn test_json(result: &Result<(), McpTestError>) -> String {
    let (status, message) = match result {
        Ok(()) => ("ok", "MCP: initialize e notifications/initialized responderam."),
        Err(McpTestError::BadUrl) => ("error", "Endereço inválido: use https:// (http:// só para este computador), sem usuário, senha, ? ou #."),
        Err(McpTestError::Connect) => ("error", "Não foi possível conectar ao servidor MCP."),
        Err(McpTestError::Status(_)) => ("error", "O servidor MCP recusou o pedido (erro HTTP)."),
        Err(McpTestError::BadReply) => ("error", "O servidor respondeu, mas não como um servidor MCP."),
    };
    json!({ "status": status, "message": message }).to_string()
}

struct Reply {
    status: u16,
    session: Option<String>,
    body: Vec<u8>,
}

/// Runs the two-request handshake: `initialize` must answer with a JSON-RPC result for id 1,
/// then `notifications/initialized` must be accepted with any 2xx status.
pub fn handshake(endpoint: &McpEndpoint) -> Result<(), McpTestError> {
    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "godri", "version": "0" }
        }
    })
    .to_string();
    let headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Accept".to_string(), "application/json, text/event-stream".to_string()),
        ("Mcp-Protocol-Version".to_string(), PROTOCOL_VERSION.to_string()),
    ];
    let reply = post(endpoint, &headers, &init, true)?;
    if !(200..300).contains(&reply.status) {
        return Err(McpTestError::Status(reply.status));
    }
    let value = parse_reply_body(&reply.body).ok_or(McpTestError::BadReply)?;
    if value.get("id") != Some(&json!(1)) || value.get("error").is_some() || !value.get("result").is_some_and(Value::is_object) {
        return Err(McpTestError::BadReply);
    }
    let mut next = headers;
    if let Some(session) = &reply.session {
        next.push(("Mcp-Session-Id".to_string(), session.clone()));
    }
    let notify = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string();
    let reply = post(endpoint, &next, &notify, false)?;
    if !(200..300).contains(&reply.status) {
        return Err(McpTestError::Status(reply.status));
    }
    Ok(())
}

fn post(endpoint: &McpEndpoint, headers: &[(String, String)], body: &str, read_body: bool) -> Result<Reply, McpTestError> {
    if endpoint.https {
        let target = crate::ai_provider::Endpoint { https: true, host: endpoint.host.clone(), port: endpoint.port, base_path: String::new() };
        let response = crate::ai_http::post(&target, &endpoint.path, headers, body.as_bytes(), MAX_BODY, WINHTTP_TIMEOUT_MS).map_err(|e| match e {
            crate::ai_http::HttpError::TooBig => McpTestError::BadReply,
            _ => McpTestError::Connect,
        })?;
        // WinHTTP path does not expose response headers, so no session id is forwarded on https.
        return Ok(Reply { status: response.status as u16, session: None, body: if read_body { response.body } else { Vec::new() } });
    }
    let ip = resolve_loopback(&endpoint.host, endpoint.port).ok_or(McpTestError::Connect)?;
    let addr = SocketAddr::new(ip, endpoint.port);
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|_| McpTestError::Connect)?;
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let host_header = if endpoint.host.contains(':') { format!("[{}]", endpoint.host) } else { endpoint.host.clone() };
    let mut head = format!(
        "POST {} HTTP/1.1\r\nHost: {host_header}:{}\r\n",
        endpoint.path, endpoint.port
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\nConnection: close\r\n\r\n", body.len()));
    stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body.as_bytes())).map_err(|_| McpTestError::Connect)?;
    read_reply(stream, read_body)
}

fn resolve_loopback(host: &str, port: u16) -> Option<IpAddr> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return ip.is_loopback().then_some(ip);
    }
    let addrs: Vec<IpAddr> = (host, port).to_socket_addrs().ok()?.map(|a| a.ip()).collect();
    crate::ai_provider::pick_loopback(&addrs)
}

fn read_line(reader: &mut impl BufRead) -> Result<String, McpTestError> {
    let mut line = String::new();
    reader.by_ref().take(MAX_HEAD_LINE as u64).read_line(&mut line).map_err(|_| McpTestError::Connect)?;
    if line.is_empty() || !line.ends_with('\n') {
        return Err(McpTestError::Connect);
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn read_reply(source: impl Read, read_body: bool) -> Result<Reply, McpTestError> {
    let mut reader = BufReader::new(source);
    let status_line = read_line(&mut reader)?;
    let status: u16 = status_line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or(McpTestError::BadReply)?;
    let (mut length, mut chunked, mut session) = (None, false, None);
    for _ in 0..MAX_HEADERS {
        let line = read_line(&mut reader)?;
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse::<usize>().ok(),
            "transfer-encoding" => chunked = value.to_ascii_lowercase().contains("chunked"),
            "mcp-session-id" => session = Some(value.chars().filter(|c| c.is_ascii_graphic()).take(200).collect()),
            _ => {}
        }
    }
    if !read_body {
        return Ok(Reply { status, session, body: Vec::new() });
    }
    let body = if chunked {
        read_chunked(&mut reader)?
    } else {
        let mut body = Vec::new();
        match length {
            Some(n) if n > MAX_BODY => return Err(McpTestError::BadReply),
            Some(n) => {
                body.resize(n, 0);
                reader.read_exact(&mut body).map_err(|_| McpTestError::Connect)?;
            }
            None => {
                reader.take(MAX_BODY as u64 + 1).read_to_end(&mut body).map_err(|_| McpTestError::Connect)?;
                if body.len() > MAX_BODY {
                    return Err(McpTestError::BadReply);
                }
            }
        }
        body
    };
    Ok(Reply { status, session, body })
}

fn read_chunked(reader: &mut impl BufRead) -> Result<Vec<u8>, McpTestError> {
    let mut body = Vec::new();
    loop {
        let size_line = read_line(reader)?;
        let size = usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16).map_err(|_| McpTestError::BadReply)?;
        if size == 0 {
            return Ok(body);
        }
        let total = body.len().checked_add(size).filter(|n| *n <= MAX_BODY).ok_or(McpTestError::BadReply)?;
        let start = body.len();
        body.resize(total, 0);
        reader.read_exact(&mut body[start..]).map_err(|_| McpTestError::Connect)?;
        read_line(reader)?;
    }
}

/// Plain JSON, or the first `data:` line of an event stream.
fn parse_reply_body(body: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(body).ok()?.trim();
    let json = if text.starts_with('{') {
        text
    } else {
        text.lines().find_map(|l| l.strip_prefix("data:")).map(str::trim)?
    };
    serde_json::from_str(json).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    #[test]
    fn urls_and_names_follow_the_rules() {
        assert_eq!(parse_url("https://mcp.example.com/mcp").unwrap(), McpEndpoint { https: true, host: "mcp.example.com".into(), port: 443, path: "/mcp".into() });
        assert_eq!(parse_url("http://127.0.0.1:8787/rpc").unwrap(), McpEndpoint { https: false, host: "127.0.0.1".into(), port: 8787, path: "/rpc".into() });
        assert_eq!(parse_url("http://localhost:3000").unwrap().path, "/");
        assert!(parse_url("http://[::1]:4000/mcp").is_some());
        for bad in ["http://mcp.example.com/mcp", "http://192.168.1.5/mcp", "http://localhost.evil.test/mcp", "https://u:p@mcp.example.com/mcp", "https://mcp.example.com/mcp?x=1", "https://mcp.example.com/mcp#x", "ftp://mcp.example.com/mcp", "nope", ""] {
            assert_eq!(parse_url(bad), None, "{bad}");
        }
        assert_eq!(validate_server("  Meu\n servidor ", "https://m.example.com/mcp").unwrap().name, "Meu servidor");
        assert_eq!(validate_server("  ", "https://m.example.com/mcp"), Err("Dê um nome ao servidor MCP."));
        assert!(validate_server(&"a".repeat(MAX_NAME_CHARS + 1), "https://m.example.com/mcp").is_err());
        assert!(validate_server("ok", "http://remote.example.com/mcp").is_err());
        let many: Vec<Value> = (0..MAX_MCP_SERVERS + 3).map(|i| json!({"name": format!("s{i}"), "url": "https://a.example.com/mcp"})).collect();
        assert_eq!(from_settings(&json!({"mcpServers": many})).len(), MAX_MCP_SERVERS);
        let got = from_settings(&json!({"mcpServers": [7, {"name": "ok", "url": "https://a.example.com/mcp"}, {"name": "bad", "url": "http://a.example.com/mcp"}, {"name": "", "url": "https://a.example.com/mcp"}]}));
        assert_eq!(got, vec![McpServer { name: "ok".into(), url: "https://a.example.com/mcp".into() }]);
        assert!(from_settings(&json!({})).is_empty());
    }

    fn fake_mcp(status2: u16, bad_init: bool) -> (u16, Arc<Mutex<Vec<(String, String, String)>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let record = seen.clone();
        std::thread::spawn(move || {
            for i in 0..2 {
                let Ok((stream, _)) = listener.accept() else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut len, mut sess) = (0usize, String::new());
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim_end().is_empty() { break; }
                    if let Some((k, v)) = line.trim_end().split_once(':') {
                        if k.eq_ignore_ascii_case("content-length") { len = v.trim().parse().unwrap_or(0); }
                        if k.eq_ignore_ascii_case("mcp-session-id") { sess = v.trim().to_string(); }
                    }
                }
                let mut body = vec![0u8; len];
                let _ = reader.read_exact(&mut body);
                let body = String::from_utf8_lossy(&body).to_string();
                let method = serde_json::from_str::<Value>(&body).ok().and_then(|v| v["method"].as_str().map(str::to_string)).unwrap_or_default();
                record.lock().unwrap().push((method, body, sess));
                let mut out = stream;
                let (code, extra, text) = if i == 0 && bad_init {
                    ("200 OK", "\r\nMcp-Session-Id: sess-1", "{\"jsonrpc\":\"2.0\",\"id\":1}".to_string())
                } else if i == 0 {
                    ("200 OK", "\r\nContent-Type: application/json\r\nMcp-Session-Id: sess-1", "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{}}}".to_string())
                } else if status2 == 204 {
                    ("204 No Content", "", String::new())
                } else {
                    ("500 Nope", "", String::new())
                };
                // Chunked on purpose, as in `obscura::fake`: some loopback filters rewrite a
                // Content-Length reply to `/mcp` into a chunked head over an unframed body.
                let chunk = if text.is_empty() { String::new() } else { format!("{:x}\r\n{text}\r\n", text.len()) };
                let _ = write!(out, "HTTP/1.1 {code}{extra}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{chunk}0\r\n\r\n");
            }
        });
        (port, seen)
    }

    #[test]
    fn the_handshake_sends_initialize_then_notification_and_replays_the_session() {
        let (port, seen) = fake_mcp(204, false);
        let ep = parse_url(&format!("http://127.0.0.1:{port}/mcp")).unwrap();
        assert_eq!(handshake(&ep), Ok(()));
        let r = seen.lock().unwrap();
        assert_eq!((r.len(), r[0].0.as_str(), r[1].0.as_str()), (2, "initialize", "notifications/initialized"));
        assert!(r[0].1.contains("\"protocolVersion\":\"2024-11-05\"") && r[1].2 == "sess-1");
        assert!(test_json(&Ok(())).contains("\"ok\""));
    }

    #[test]
    fn bad_replies_http_errors_and_unreachable_servers_fail() {
        let (port, _) = fake_mcp(500, false);
        assert_eq!(handshake(&parse_url(&format!("http://127.0.0.1:{port}/")).unwrap()), Err(McpTestError::Status(500)));
        let (port, _) = fake_mcp(204, true);
        assert_eq!(handshake(&parse_url(&format!("http://127.0.0.1:{port}/")).unwrap()), Err(McpTestError::BadReply));
        let port = { let l = TcpListener::bind("127.0.0.1:0").unwrap(); l.local_addr().unwrap().port() };
        assert_eq!(handshake(&parse_url(&format!("http://127.0.0.1:{port}/")).unwrap()), Err(McpTestError::Connect));
        for err in [McpTestError::BadUrl, McpTestError::Connect, McpTestError::Status(500), McpTestError::BadReply] {
            let json = test_json(&Err(err));
            assert!(json.contains("\"error\"") && !json.contains("500\""), "{json}");
        }
    }

    #[test]
    fn replies_in_chunks_or_sse_are_understood() {
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nMcp-Session-Id: s9\r\n\r\n4\r\nabcd\r\n0\r\n\r\n";
        let reply = read_reply(&chunked[..], true).unwrap();
        assert_eq!((reply.status, reply.body.as_slice(), reply.session.as_deref()), (200, &b"abcd"[..], Some("s9")));
        assert_eq!(parse_reply_body(b"event: message\ndata: {\"id\":1}\n\n").unwrap()["id"], 1);
        assert!(parse_reply_body(b"nonsense").is_none());
        assert_eq!(read_reply(&b"HTTP/1.1 200 OK\r\nContent-Length: 999999999\r\n\r\n"[..], true).err(), Some(McpTestError::BadReply));
    }
}
