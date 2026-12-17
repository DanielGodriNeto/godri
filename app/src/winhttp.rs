//! One small HTTPS GET through WinHTTP (already part of Windows, no extra crate). No cookies,
//! no redirects, no credentials, short timeouts, a capped body. Used for search suggestions.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::core::{w, HSTRING, PCWSTR};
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

// WinHTTP handles are opaque OS handles; a handle is only ever used by one call at a time
// (the AI pool hands each pooled session/connection to a single caller while it is checked out).
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from a WinHTTP open call and is closed once, here.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// The body of `https://host/path` when the answer is 200 and fits, within about one second.
pub fn get(host: &str, path: &str) -> Option<Vec<u8>> {
    let deadline = Instant::now() + TIMEOUT;
    // SAFETY: plain WinHTTP calls on handles owned by `Handle`; every pointer outlives its call.
    unsafe {
        let session = Handle::open(crate::net_proxy::open_winhttp_session(&HSTRING::from("Mozilla/5.0")))?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS).ok()?;
        let connection = Handle::open(WinHttpConnect(session.0, &HSTRING::from(host), HTTPS_PORT, 0))?;
        let request = Handle::open(WinHttpOpenRequest(connection.0, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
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
