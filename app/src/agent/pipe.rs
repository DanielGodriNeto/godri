//! The named-pipe server: `\\.\pipe\godri-agent`, current user only, local
//! clients only, JSON lines. It knows nothing about commands; every request
//! line goes to the handler and its answer goes back as one line.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use super::winsec;

pub const PIPE_NAME: &str = r"\\.\pipe\godri-agent";

/// Pipe name for this process. Only a debug build with the test-only
/// `agent-test-hooks` feature (issue #101) can add a suffix through
/// `GODRI_AGENT_TEST_PIPE`, so parallel local measurements do not share the pipe.
pub fn name() -> String {
    #[cfg(feature = "agent-test-hooks")]
    if let Ok(value) = std::env::var("GODRI_AGENT_TEST_PIPE") {
        if let Some(rest) = value.strip_prefix(r"\\.\pipe\godri-agent-") {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
                return value;
            }
        }
    }
    PIPE_NAME.to_string()
}
/// Longest request line accepted; a longer one ends the connection.
pub const MAX_REQUEST: usize = 64 * 1024;
const MAX_CONNECTIONS: usize = 16;
/// A connection that sends nothing for this long is closed.
pub const IDLE_LIMIT: Duration = Duration::from_secs(60);
/// Refused requests (bad JSON or wrong token) a connection may make before it is closed.
const MAX_STRIKES: u8 = 3;

/// State of one connection that the handler can change.
#[derive(Default)]
pub struct Conn {
    strikes: u8,
    /// The handler asks for the connection to end after this reply.
    pub close: bool,
}

impl Conn {
    /// Counts a refused request; the third one closes the connection.
    pub fn strike(&mut self) {
        self.strikes = self.strikes.saturating_add(1);
        if self.strikes >= MAX_STRIKES {
            self.close = true;
        }
    }
}

pub type Handler = Arc<dyn Fn(&str, &mut Conn) -> String + Send + Sync>;

pub struct Server {
    stop: Arc<AtomicBool>,
}

impl Server {
    /// Stops accepting connections; the pipe name disappears when the last
    /// open connection ends.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        // The accept loop is blocked in ConnectNamedPipe; a throwaway client wakes it.
        let _ = std::fs::OpenOptions::new().read(true).write(true).open(name());
    }
}

/// Claims the pipe name and starts accepting connections on a background thread.
pub fn start(handler: Handler) -> io::Result<Server> {
    let name = name();
    let first = winsec::create_pipe_instance(&name, true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::Builder::new()
        .name("agent-pipe".into())
        .spawn(move || accept_loop(first, &name, &flag, &handler))?;
    Ok(Server { stop })
}

fn accept_loop(mut pipe: File, name: &str, stop: &AtomicBool, handler: &Handler) {
    let active = Arc::new(AtomicUsize::new(0));
    loop {
        if winsec::wait_for_client(&pipe).is_err() || stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(next) = winsec::create_pipe_instance(name, false) else { return };
        let connection = std::mem::replace(&mut pipe, next);
        if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            active.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let (handler, active) = (handler.clone(), active.clone());
        let spawned = std::thread::Builder::new().name("agent-conn".into()).spawn(move || {
            serve(connection, &handler);
            active.fetch_sub(1, Ordering::SeqCst);
        });
        if spawned.is_err() {
            return;
        }
    }
}

fn serve(connection: File, handler: &Handler) {
    let connection = Arc::new(connection);
    let clock = Arc::new(IdleClock::new());
    let (done, watching) = mpsc::channel::<()>();
    let (dog_connection, dog_clock) = (connection.clone(), clock.clone());
    let _ = std::thread::Builder::new().name("agent-idle".into()).spawn(move || watch_idle(&dog_connection, &dog_clock, &watching));
    let mut reader = BufReader::new(&*connection);
    let mut writer = &*connection;
    let mut conn = Conn::default();
    loop {
        clock.reading();
        let line = read_line_capped(&mut reader, MAX_REQUEST);
        clock.busy();
        let (reply, last) = match line {
            Ok(Line::Text(line)) => (handler(&line, &mut conn), conn.close),
            Ok(Line::TooLong) => (r#"{"ok":false,"error":"request_too_large"}"#.to_string(), true),
            Ok(Line::End) | Err(_) => break,
        };
        if writer.write_all(reply.as_bytes()).and_then(|()| writer.write_all(b"\n")).is_err() || last {
            break;
        }
    }
    let _ = writer.flush();
    drop(done); // wakes the watchdog so it ends with the connection
}

/// When the connection last started waiting for a request, in ms since it opened.
struct IdleClock {
    start: Instant,
    /// `u64::MAX` while a request is being handled.
    waiting_since: AtomicU64,
}

impl IdleClock {
    fn new() -> Self {
        Self { start: Instant::now(), waiting_since: AtomicU64::new(0) }
    }

    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn reading(&self) {
        self.waiting_since.store(self.now_ms(), Ordering::SeqCst);
    }

    fn busy(&self) {
        self.waiting_since.store(u64::MAX, Ordering::SeqCst);
    }

    fn expired(&self) -> bool {
        idle_expired(self.waiting_since.load(Ordering::SeqCst), self.now_ms(), IDLE_LIMIT)
    }
}

/// True when a connection has waited for a request longer than `limit`.
/// `waiting_since` is `u64::MAX` while a request is being handled.
pub fn idle_expired(waiting_since_ms: u64, now_ms: u64, limit: Duration) -> bool {
    waiting_since_ms != u64::MAX && now_ms.saturating_sub(waiting_since_ms) > limit.as_millis() as u64
}

/// Cancels the blocked read of an idle connection so its thread can end.
fn watch_idle(connection: &File, clock: &IdleClock, finished: &mpsc::Receiver<()>) {
    while let Err(mpsc::RecvTimeoutError::Timeout) = finished.recv_timeout(Duration::from_secs(1)) {
        if clock.expired() {
            winsec::cancel_pending_io(connection);
            return;
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Line {
    Text(String),
    TooLong,
    End,
}

/// Reads one `\n`-terminated line of at most `max` bytes.
pub fn read_line_capped<R: BufRead>(reader: &mut R, max: usize) -> io::Result<Line> {
    let mut buf = Vec::new();
    // Room for `max` content bytes plus a `\r\n` terminator.
    let read = reader.by_ref().take(max as u64 + 2).read_until(b'\n', &mut buf)?;
    if read == 0 {
        return Ok(Line::End);
    }
    if buf.last() == Some(&b'\n') {
        buf.pop();
        if buf.last() == Some(&b'\r') {
            buf.pop();
        }
        if buf.len() > max {
            return Ok(Line::TooLong);
        }
        return Ok(Line::Text(String::from_utf8_lossy(&buf).into_owned()));
    }
    if buf.len() > max {
        return Ok(Line::TooLong);
    }
    Ok(Line::Text(String::from_utf8_lossy(&buf).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn splits_lines_and_strips_the_terminator() {
        let mut input = Cursor::new(b"one\r\ntwo\n".to_vec());
        assert_eq!(read_line_capped(&mut input, 100).unwrap(), Line::Text("one".into()));
        assert_eq!(read_line_capped(&mut input, 100).unwrap(), Line::Text("two".into()));
        assert_eq!(read_line_capped(&mut input, 100).unwrap(), Line::End);
    }

    #[test]
    fn the_request_cap_is_64_kb() {
        assert_eq!(MAX_REQUEST, 64 * 1024);
    }

    #[cfg(not(feature = "agent-test-hooks"))]
    #[test]
    fn release_builds_ignore_the_test_pipe_name_override() {
        let chosen = r"\\.\pipe\godri-agent-other";
        std::env::set_var("GODRI_AGENT_TEST_PIPE", chosen);
        let got = name();
        std::env::remove_var("GODRI_AGENT_TEST_PIPE");
        assert_eq!(got, PIPE_NAME);
    }

    #[cfg(feature = "agent-test-hooks")]
    #[test]
    fn test_pipe_override_accepts_only_a_suffixed_agent_pipe() {
        let chosen = r"\\.\pipe\godri-agent-matrix-1234";
        std::env::remove_var("GODRI_AGENT_TEST_PIPE");
        assert_eq!(name(), PIPE_NAME);
        std::env::set_var("GODRI_AGENT_TEST_PIPE", chosen);
        assert_eq!(name(), chosen);
        std::env::set_var("GODRI_AGENT_TEST_PIPE", r"\\.\pipe\other-pipe");
        assert_eq!(name(), PIPE_NAME);
        std::env::set_var("GODRI_AGENT_TEST_PIPE", r"\\.\pipe\godri-agent-bad\x");
        assert_eq!(name(), PIPE_NAME);
        std::env::remove_var("GODRI_AGENT_TEST_PIPE");
    }

    #[test]
    fn the_third_refused_request_closes_the_connection() {
        let mut conn = Conn::default();
        conn.strike();
        conn.strike();
        assert!(!conn.close);
        conn.strike();
        assert!(conn.close);
    }

    #[test]
    fn idle_connections_expire_only_while_waiting_for_a_request() {
        let limit = Duration::from_secs(60);
        assert!(!idle_expired(0, 59_000, limit));
        assert!(idle_expired(0, 61_000, limit));
        assert!(!idle_expired(u64::MAX, 10_000_000, limit), "a request being handled is not idle");
        assert!(!idle_expired(5_000, 4_000, limit));
    }

    #[test]
    fn a_line_longer_than_the_cap_is_rejected() {
        let mut input = Cursor::new(vec![b'a'; 50]);
        assert_eq!(read_line_capped(&mut input, 10).unwrap(), Line::TooLong);
    }

    #[test]
    fn a_line_exactly_at_the_cap_is_accepted() {
        let mut data = vec![b'a'; 10];
        data.push(b'\n');
        assert_eq!(read_line_capped(&mut Cursor::new(data), 10).unwrap(), Line::Text("a".repeat(10)));
    }

    #[test]
    fn a_crlf_line_exactly_at_the_cap_is_accepted() {
        let mut data = vec![b'a'; MAX_REQUEST];
        data.extend_from_slice(b"\r\n");
        assert_eq!(read_line_capped(&mut Cursor::new(data), MAX_REQUEST).unwrap(), Line::Text("a".repeat(MAX_REQUEST)));
    }

    #[test]
    fn a_terminated_line_over_the_cap_is_rejected() {
        let mut data = vec![b'a'; 11];
        data.extend_from_slice(b"\n");
        assert_eq!(read_line_capped(&mut Cursor::new(data), 10).unwrap(), Line::TooLong);
        let mut data = vec![b'a'; 11];
        data.extend_from_slice(b"\r\n");
        assert_eq!(read_line_capped(&mut Cursor::new(data), 10).unwrap(), Line::TooLong);
    }

    #[test]
    fn a_last_line_without_terminator_is_still_read() {
        assert_eq!(read_line_capped(&mut Cursor::new(b"tail".to_vec()), 100).unwrap(), Line::Text("tail".into()));
    }

    #[test]
    fn serves_each_complete_reply_line_without_sync_all() {
        let name = format!(r"\\.\pipe\godri-test-reply-{}", std::process::id());
        let listener = winsec::create_pipe_instance(&name, true).unwrap();
        let handler: Handler = Arc::new(|line, _conn| format!("reply:{line}"));
        let server = std::thread::spawn(move || {
            winsec::wait_for_client(&listener).unwrap();
            serve(listener, &handler);
        });
        let started = Instant::now();
        let client = loop {
            match std::fs::OpenOptions::new().read(true).write(true).open(&name) {
                Ok(file) => break file,
                Err(e) if e.raw_os_error() == Some(231) && started.elapsed() < Duration::from_secs(5) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("connect failed: {e}"),
            }
        };
        let mut writer = &client;
        writer.write_all(b"one\ntwo\n").unwrap();
        let mut reader = BufReader::new(&client);
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        let mut second = String::new();
        reader.read_line(&mut second).unwrap();
        assert_eq!(first, "reply:one\n");
        assert_eq!(second, "reply:two\n", "the last reply line must arrive complete before close");
        drop(reader);
        drop(client);
        server.join().unwrap();
    }
}
