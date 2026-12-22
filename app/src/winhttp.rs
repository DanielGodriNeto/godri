//! One small HTTPS GET through WinHTTP (already part of Windows, no extra crate). No cookies,
//! no redirects, no credentials, short timeouts, a capped body. Used for search suggestions.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::core::{w, HSTRING, PCWSTR};

use crate::net_proxy::NetProxy;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
    WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

const TIMEOUT: Duration = Duration::from_secs(1);
const TIMEOUT_MS: i32 = 1000;
const MAX_BODY: usize = 64 * 1024;
const CHUNK: usize = 64 * 1024;
const HTTPS_PORT: u16 = 443;

pub(crate) enum ReadError {
    Network,
    TooBig,
}

/// A WinHTTP handle that closes itself.
pub(crate) struct Handle(pub(crate) *mut c_void);

impl Handle {
    pub(crate) fn open(raw: *mut c_void) -> Option<Self> {
        (!raw.is_null()).then_some(Self(raw))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from a WinHTTP open call and is closed once, here.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Bench/tests: `GODRI_BENCH_HTTP_BASE=host:port` sends the GET to this plain-HTTP local
/// fixture instead of the real HTTPS host (same path and query).
pub(crate) fn bench_http_base() -> Option<(String, u16)> {
    let base = std::env::var("GODRI_BENCH_HTTP_BASE").ok()?;
    parse_host_port(&base)
}

fn parse_host_port(base: &str) -> Option<(String, u16)> {
    let rest = base.trim().trim_start_matches("http://").trim_end_matches('/');
    let (host, port) = rest.rsplit_once(':')?;
    let port: u16 = port.parse().ok()?;
    (!host.is_empty() && port > 0).then(|| (host.to_string(), port))
}

/// A value opened for one proxy and kept until the proxy is another one.
struct Reuse<S>(Option<(NetProxy, S)>);

impl<S> Reuse<S> {
    fn get(&mut self, proxy: &NetProxy, open: impl FnOnce() -> Option<S>) -> Option<&S> {
        if self.0.as_ref().is_none_or(|(held, _)| held != proxy) {
            // The old one closes first, so nothing can still go through the old proxy.
            self.0 = None;
            self.0 = Some((proxy.clone(), open()?));
        }
        self.0.as_ref().map(|(_, value)| value)
    }
}

/// A WinHTTP session kept between GETs, so connections can be reused. It stays on one thread.
pub struct Client(Reuse<Handle>);

impl Default for Client {
    fn default() -> Self {
        Self(Reuse(None))
    }
}

fn open_session() -> Option<Handle> {
    // SAFETY: plain WinHTTP calls; the new handle is owned by `Handle`.
    unsafe {
        let session = Handle::open(crate::net_proxy::open_winhttp_session(&HSTRING::from("Mozilla/5.0")))?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS).ok()?;
        Some(session)
    }
}

impl Client {
    /// The body of `https://host/path` when the answer is 200 and fits, within about one second.
    pub fn get(&mut self, host: &str, path: &str) -> Option<Vec<u8>> {
        let session = self.0.get(&crate::net_proxy::current(), open_session)?;
        get_on(session, host, path)
    }
}

/// One GET with a session of its own.
pub fn get(host: &str, path: &str) -> Option<Vec<u8>> {
    Client::default().get(host, path)
}

fn get_on(session: &Handle, host: &str, path: &str) -> Option<Vec<u8>> {
    let deadline = Instant::now() + TIMEOUT;
    let (connect_host, port, secure) = match bench_http_base() {
        Some((h, p)) => (h, p, false),
        None => (host.to_string(), HTTPS_PORT, true),
    };
    let flags = if secure { WINHTTP_FLAG_SECURE } else { windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(0) };
    // SAFETY: plain WinHTTP calls on handles owned by `Handle`; every pointer outlives its call.
    unsafe {
        let connection = Handle::open(WinHttpConnect(session.0, &HSTRING::from(connect_host), port, 0))?;
        let request = Handle::open(WinHttpOpenRequest(connection.0, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        let off = (WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS).to_ne_bytes();
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off)).ok()?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
        (status_code(&request) == Some(200)).then_some(())?;
        read_body(&request, MAX_BODY, Some(deadline)).ok()
    }
}

/// SAFETY: `request` must be a request handle whose response has arrived.
pub(crate) unsafe fn status_code(request: &Handle) -> Option<u32> {
    let (mut code, mut size) = (0u32, size_of::<u32>() as u32);
    let flags = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
    WinHttpQueryHeaders(request.0, flags, PCWSTR::null(), Some(std::ptr::from_mut(&mut code).cast()), &mut size, std::ptr::null_mut()).ok()?;
    Some(code)
}

/// SAFETY: `request` must be a request handle whose response has arrived.
pub(crate) unsafe fn read_body(request: &Handle, max: usize, deadline: Option<Instant>) -> Result<Vec<u8>, ReadError> {
    let (mut body, mut chunk) = (Vec::new(), vec![0u8; CHUNK]);
    loop {
        if deadline.is_some_and(|d| Instant::now() > d) {
            return Err(ReadError::Network);
        }
        let mut read = 0u32;
        WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), CHUNK as u32, &mut read).map_err(|_| ReadError::Network)?;
        if read == 0 {
            return Ok(body);
        }
        if body.len() + read as usize > max {
            return Err(ReadError::TooBig);
        }
        body.extend_from_slice(&chunk[..read as usize]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proxy_change_drops_the_session() {
        struct Session(u32, std::rc::Rc<std::cell::RefCell<Vec<u32>>>);
        impl Drop for Session {
            fn drop(&mut self) {
                self.1.borrow_mut().push(self.0);
            }
        }
        let closed = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut opened = 0;
        let mut reuse = Reuse(None);
        let mut ask = |proxy: &NetProxy, works: bool| {
            let closed_before_open = closed.clone();
            reuse
                .get(proxy, || {
                    opened += 1;
                    if opened == 2 {
                        assert_eq!(*closed_before_open.borrow(), [1], "the old session closes first");
                    }
                    works.then(|| Session(opened, closed.clone()))
                })
                .map(|s| s.0)
        };
        assert_eq!(ask(&NetProxy::System, true), Some(1));
        assert_eq!(ask(&NetProxy::System, true), Some(1));
        assert_eq!(ask(&NetProxy::Direct, true), Some(2));
        // A failed open keeps nothing, so the old proxy's session cannot come back.
        assert_eq!(ask(&NetProxy::System, false), None);
        assert_eq!(*closed.borrow(), [1, 2]);
        assert_eq!(ask(&NetProxy::System, true), Some(4));
    }

    #[test]
    fn bench_http_base_parses_host_and_port_only() {
        assert_eq!(parse_host_port("127.0.0.1:8123"), Some(("127.0.0.1".into(), 8123)));
        assert_eq!(parse_host_port("http://127.0.0.1:8123/"), Some(("127.0.0.1".into(), 8123)));
        for bad in ["", "127.0.0.1", "http://127.0.0.1", ":80", "127.0.0.1:0", "127.0.0.1:x", "127.0.0.1:99999"] {
            assert_eq!(parse_host_port(bad), None, "{bad}");
        }
    }
}
