//! A blocking HTTPS GET through Windows' WinHTTP (no extra crate). Certificates are checked by
//! the system, redirects are followed but never from HTTPS down to HTTP (the WinHTTP default),
//! and the body is capped. Call it from a worker thread, never the event loop.

use std::ffi::c_void;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
};

const TIMEOUT_MS: i32 = 30_000;
const CHUNK: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum HttpError {
    Network,
    Status(u32),
    TooBig,
    /// The name resolves to an address that is not public (`net_guard`).
    Blocked,
    /// The certificate or the TLS handshake was refused.
    Tls,
    /// The answer is not valid HTTP/1.1 or breaks a limit on headers.
    Protocol,
    /// Only from `get_no_redirect`: the answer was a redirect to this `Location` (as sent, maybe relative).
    Redirect(String),
}

/// A WinHTTP handle that closes itself.
struct Handle(*mut c_void);

impl Handle {
    fn open(raw: *mut c_void) -> Result<Self, HttpError> {
        if raw.is_null() { Err(HttpError::Network) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from WinHTTP and is closed exactly once, here.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn status_of(request: &Handle) -> Result<u32, HttpError> {
    let (mut status, mut size) = (0u32, 4u32);
    // SAFETY: `status` is 4 writable bytes and `size` says so.
    unsafe {
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(std::ptr::from_mut(&mut status).cast()), &mut size, std::ptr::null_mut())
    }
    .map_err(|_| HttpError::Network)?;
    Ok(status)
}

fn send(request: &Handle) -> Result<(), HttpError> {
    // SAFETY: the request handle is open; no body, no extra headers.
    unsafe {
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|_| HttpError::Network)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| HttpError::Network)
    }
}

fn read_body(request: &Handle, max: usize) -> Result<Vec<u8>, HttpError> {
    let (mut body, mut chunk) = (Vec::new(), vec![0u8; CHUNK]);
    loop {
        let mut read = 0u32;
        // SAFETY: `chunk` is CHUNK writable bytes.
        unsafe { WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), CHUNK as u32, &mut read) }.map_err(|_| HttpError::Network)?;
        if read == 0 {
            return Ok(body);
        }
        if body.len() + read as usize > max {
            return Err(HttpError::TooBig);
        }
        body.extend_from_slice(&chunk[..read as usize]);
    }
}

fn location_of(request: &Handle) -> Option<String> {
    let mut buffer = vec![0u16; 2_048];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: `buffer` is `size` writable bytes.
    unsafe { WinHttpQueryHeaders(request.0, WINHTTP_QUERY_LOCATION, PCWSTR::null(), Some(buffer.as_mut_ptr().cast()), &mut size, std::ptr::null_mut()) }.ok()?;
    String::from_utf16(&buffer[..(size as usize / 2).min(buffer.len())]).ok()
}

/// Fetches `https://host/path_and_query` and returns the body of a 200 answer. WinHTTP follows redirects.
pub fn get(host: &str, path_and_query: &str, max: usize) -> Result<Vec<u8>, HttpError> {
    request(host, path_and_query, max, true)
}

/// Like `get`, but never follows a redirect: a 301, 302, 303, 307 or 308 answer is `Redirect(location)`,
/// so the caller can check the new address before asking for it.
pub fn get_no_redirect(host: &str, path_and_query: &str, max: usize) -> Result<Vec<u8>, HttpError> {
    request(host, path_and_query, max, false)
}

fn request(host: &str, path_and_query: &str, max: usize, follow: bool) -> Result<Vec<u8>, HttpError> {
    // SAFETY: plain WinHTTP calls; every handle is owned by a `Handle` and closed on drop.
    let (_session, _connection, request) = unsafe {
        let session = Handle::open(crate::net_proxy::open_winhttp_session(&HSTRING::from("Godri")))?;
        let _ = WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS);
        let connection = Handle::open(WinHttpConnect(session.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = Handle::open(WinHttpOpenRequest(connection.0, &HSTRING::from("GET"), &HSTRING::from(path_and_query), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        (session, connection, request)
    };
    if !follow {
        // SAFETY: the option value is a 4-byte flag, as WinHTTP expects.
        unsafe { WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&WINHTTP_DISABLE_REDIRECTS.to_ne_bytes())) }.map_err(|_| HttpError::Network)?;
    }
    send(&request)?;
    match status_of(&request)? {
        200 => read_body(&request, max),
        301 | 302 | 303 | 307 | 308 if !follow => Err(location_of(&request).map_or(HttpError::Status(302), HttpError::Redirect)),
        other => Err(HttpError::Status(other)),
    }
}
