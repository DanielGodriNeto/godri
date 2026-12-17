//! A blocking HTTPS GET through Windows' WinHTTP (no extra crate). Certificates are checked by
//! the system, redirects are followed but never from HTTPS down to HTTP (the WinHTTP default),
//! and the body is capped. Call it from a worker thread, never the event loop.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpConnect, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_QUERY_ETAG, WINHTTP_QUERY_LAST_MODIFIED, WINHTTP_QUERY_LOCATION,
};

use crate::winhttp::{read_body, status_code, Handle, ReadError};

const TIMEOUT_MS: i32 = 30_000;

#[derive(Debug, PartialEq, Eq)]
pub enum HttpError {
    Network,
    Status(u32),
    TooBig,
    /// Only from `get_no_redirect`: the answer was a redirect to this `Location` (as sent, maybe relative).
    Redirect(String),
}

fn open_handle(raw: *mut std::ffi::c_void) -> Result<Handle, HttpError> {
    Handle::open(raw).ok_or(HttpError::Network)
}

fn send(request: &Handle, headers: Option<&[u16]>) -> Result<(), HttpError> {
    // SAFETY: the request handle is open; no body, caller-provided headers or none.
    unsafe {
        WinHttpSendRequest(request.0, headers, None, 0, 0, 0).map_err(|_| HttpError::Network)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| HttpError::Network)
    }
}

fn response_header(request: &Handle, level: u32) -> Option<String> {
    let mut buffer = vec![0u16; 2_048];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: `buffer` is `size` writable bytes.
    unsafe { WinHttpQueryHeaders(request.0, level, PCWSTR::null(), Some(buffer.as_mut_ptr().cast()), &mut size, std::ptr::null_mut()) }.ok()?;
    let text = String::from_utf16(&buffer[..(size as usize / 2).min(buffer.len())]).ok()?;
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn location_of(request: &Handle) -> Option<String> {
    response_header(request, WINHTTP_QUERY_LOCATION)
}

/// A response body (or a 304 without one) plus the validators for the next conditional GET.
pub struct Conditional {
    pub not_modified: bool,
    pub body: Vec<u8>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// Fetches `https://host/path_and_query` and returns the body of a 200 answer. WinHTTP follows redirects.
pub fn get(host: &str, path_and_query: &str, max: usize) -> Result<Vec<u8>, HttpError> {
    Ok(request(host, path_and_query, max, true, None)?.body)
}

/// Like `get`, but never follows a redirect: a 301, 302, 303, 307 or 308 answer is `Redirect(location)`,
/// so the caller can check the new address before asking for it.
pub fn get_no_redirect(host: &str, path_and_query: &str, max: usize) -> Result<Vec<u8>, HttpError> {
    let response = request(host, path_and_query, max, false, None)?;
    if response.not_modified {
        Err(HttpError::Status(304))
    } else {
        Ok(response.body)
    }
}

/// `get_no_redirect` with conditional headers; a 304 answer has `not_modified = true` and no body.
pub fn get_no_redirect_conditional(
    host: &str,
    path_and_query: &str,
    max: usize,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<Conditional, HttpError> {
    let mut headers = String::new();
    if let Some(value) = etag.filter(|v| !v.contains(['\r', '\n'])) {
        headers.push_str(&format!("If-None-Match: {value}\r\n"));
    }
    if let Some(value) = last_modified.filter(|v| !v.contains(['\r', '\n'])) {
        headers.push_str(&format!("If-Modified-Since: {value}\r\n"));
    }
    let extra = (!headers.is_empty()).then_some(headers.as_str());
    request(host, path_and_query, max, false, extra)
}

fn request(host: &str, path_and_query: &str, max: usize, follow: bool, extra_headers: Option<&str>) -> Result<Conditional, HttpError> {
    // SAFETY: plain WinHTTP calls; every handle is owned by a `Handle` and closed on drop.
    let (_session, _connection, request) = unsafe {
        let session = open_handle(crate::net_proxy::open_winhttp_session(&HSTRING::from("Godri")))?;
        let _ = WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS);
        let connection = open_handle(WinHttpConnect(session.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = open_handle(WinHttpOpenRequest(connection.0, &HSTRING::from("GET"), &HSTRING::from(path_and_query), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        (session, connection, request)
    };
    if !follow {
        // SAFETY: the option value is a 4-byte flag, as WinHTTP expects.
        unsafe { WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&WINHTTP_DISABLE_REDIRECTS.to_ne_bytes())) }.map_err(|_| HttpError::Network)?;
    }
    let wide: Vec<u16> = extra_headers.unwrap_or("").encode_utf16().collect();
    let headers = (!wide.is_empty()).then_some(wide.as_slice());
    send(&request, headers)?;
    // SAFETY: `request` has received its response from `send`.
    match unsafe { status_code(&request) }.ok_or(HttpError::Network)? {
        200 => {
            let body = unsafe { read_body(&request, max, None) }.map_err(|e| match e {
                ReadError::Network => HttpError::Network,
                ReadError::TooBig => HttpError::TooBig,
            })?;
            Ok(Conditional {
                not_modified: false,
                body,
                etag: response_header(&request, WINHTTP_QUERY_ETAG),
                last_modified: response_header(&request, WINHTTP_QUERY_LAST_MODIFIED),
            })
        }
        304 if !follow => Ok(Conditional { not_modified: true, body: Vec::new(), etag: None, last_modified: None }),
        301 | 302 | 303 | 307 | 308 if !follow => Err(location_of(&request).map_or(HttpError::Status(302), HttpError::Redirect)),
        other => Err(HttpError::Status(other)),
    }
}
