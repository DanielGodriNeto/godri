//! A fake Obscura MCP server on loopback for tests. The real binary is not available to the
//! tests (Godri never downloads it), so this stands in for it: it speaks the same HTTP/JSON-RPC
//! protocol for the two tools Godri calls, checks the bearer token, serves pages from a table and
//! records which tools were called, so tests can prove nothing else was.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

#[derive(Default)]
struct Log {
    tools: Vec<String>,
    urls: Vec<String>,
    requests: Vec<String>,
    last_session: Option<String>,
}

struct Current {
    text: String,
}

pub struct FakeObscura {
    port: u16,
    log: Arc<Mutex<Log>>,
    stop: Arc<AtomicBool>,
}

impl FakeObscura {
    /// Starts the server. An empty `token` makes it accept anyone (a helper that ignores the token). `pages` maps a full URL to the markdown the fake returns for it.
    pub fn start(token: &str, pages: &[(&str, &str)]) -> Self {
        Self::start_with_redirects(token, pages, &[])
    }

    /// Like `start`, but `redirects` maps a requested URL to the final URL the fake reports
    /// from `browser_navigate` (simulating a redirect). The page text is looked up by the
    /// requested URL first, then by the final URL.
    pub fn start_with_redirects(token: &str, pages: &[(&str, &str)], redirects: &[(&str, &str)]) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let log = Arc::new(Mutex::new(Log::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let pages: Vec<(String, String)> = pages.iter().map(|(u, t)| (u.to_string(), t.to_string())).collect();
        let redirects: Vec<(String, String)> = redirects.iter().map(|(u, f)| (u.to_string(), f.to_string())).collect();
        let (token, thread_log, thread_stop) = (token.to_string(), log.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut current: Option<Current> = None;
            while !thread_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => serve(stream, &token, &pages, &redirects, &mut current, &thread_log),
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
                }
            }
        });
        Self { port, log, stop }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Names of the tools called, in order.
    pub fn tools_called(&self) -> Vec<String> {
        self.log.lock().unwrap().tools.clone()
    }

    /// URLs given to `browser_navigate`, in order.
    pub fn urls_visited(&self) -> Vec<String> {
        self.log.lock().unwrap().urls.clone()
    }

    pub fn last_session(&self) -> Option<String> {
        self.log.lock().unwrap().last_session.clone()
    }

    /// Every authenticated JSON-RPC request received, in order (`initialize`, `tools/call`, ...).
    pub fn requests_received(&self) -> Vec<String> {
        self.log.lock().unwrap().requests.clone()
    }
}

impl Drop for FakeObscura {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn serve(
    stream: TcpStream,
    token: &str,
    pages: &[(String, String)],
    redirects: &[(String, String)],
    current: &mut Option<Current>,
    log: &Mutex<Log>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let (mut length, mut auth, mut session) = (0usize, String::new(), None);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse().unwrap_or(0),
                "authorization" => auth = value.trim().to_string(),
                "mcp-session-id" => session = Some(value.trim().to_string()),
                _ => {}
            }
        }
    }
    let mut body = vec![0u8; length];
    let _ = reader.read_exact(&mut body);
    let mut out = stream;
    if !request_line.starts_with("POST /mcp ") {
        return respond(&mut out, 404, "", None);
    }
    if !token.is_empty() && auth != format!("Bearer {token}") {
        return respond(&mut out, 401, "{\"error\":\"unauthorized\"}", None);
    }
    let Ok(request) = serde_json::from_slice::<Value>(&body) else { return respond(&mut out, 400, "{}", None) };
    let method = request["method"].as_str().unwrap_or("");
    {
        let mut log = log.lock().unwrap();
        let label = if method == "tools/call" { format!("tool:{}", request["params"]["name"].as_str().unwrap_or("")) } else { method.to_string() };
        log.requests.push(label);
        if session.is_some() {
            log.last_session = session;
        }
    }
    if request.get("id").is_none() {
        return respond(&mut out, 202, "", None);
    }
    let result = match method {
        "initialize" => json!({"protocolVersion": "2024-11-05", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake-obscura", "version": "0"}}),
        "tools/call" => tool_call(&request["params"], pages, redirects, current, log),
        _ => json!({}),
    };
    let reply = json!({"jsonrpc": "2.0", "id": request["id"], "result": result}).to_string();
    respond(&mut out, 200, &reply, (method == "initialize").then_some("sess-1"));
}

fn tool_call(
    params: &Value,
    pages: &[(String, String)],
    redirects: &[(String, String)],
    current: &mut Option<Current>,
    log: &Mutex<Log>,
) -> Value {
    let name = params["name"].as_str().unwrap_or("").to_string();
    log.lock().unwrap().tools.push(name.clone());
    let text_result = |text: &str, is_error: bool| json!({"content": [{"type": "text", "text": text}], "isError": is_error});
    match name.as_str() {
        "browser_navigate" => {
            let url = params["arguments"]["url"].as_str().unwrap_or("").to_string();
            log.lock().unwrap().urls.push(url.clone());
            let final_url = redirects.iter().find(|(u, _)| *u == url).map(|(_, f)| f.clone()).unwrap_or_else(|| url.clone());
            let text = pages
                .iter()
                .find(|(u, _)| *u == url)
                .or_else(|| pages.iter().find(|(u, _)| *u == final_url))
                .map(|(_, t)| t.clone());
            match text {
                Some(text) => {
                    *current = Some(Current { text });
                    text_result(&format!("Navigated to {final_url} \u{2014} \"\""), false)
                }
                None => text_result("navigation failed", true),
            }
        }
        "browser_markdown" => match current {
            Some(current) => text_result(&current.text, false),
            None => text_result("no page", true),
        },
        _ => text_result("unknown tool", true),
    }
}

fn respond(out: &mut TcpStream, status: u16, body: &str, session: Option<&str>) {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Bad Request",
    };
    let session = session.map(|s| format!("Mcp-Session-Id: {s}\r\n")).unwrap_or_default();
    // Chunked on purpose: some machines have a loopback interceptor that rewrites Content-Length
    // replies into a broken chunked form, and it leaves replies that are already chunked alone.
    let chunk = if body.is_empty() { String::new() } else { format!("{:x}\r\n{body}\r\n", body.len()) };
    let head = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n{session}Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n{chunk}0\r\n\r\n");
    let _ = out.write_all(head.as_bytes());
    // Close our side and wait for the client to close: dropping the socket right after the write
    // sometimes reaches the client as a reset (os error 10054) behind a loopback filter.
    let _ = out.shutdown(Shutdown::Write);
    let _ = std::io::copy(out, &mut std::io::sink());
}
