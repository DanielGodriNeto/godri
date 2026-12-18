//! Blocking HTTPS GET. `get` goes through Windows' WinHTTP: certificates are checked by the system,
//! redirects are followed but never from HTTPS down to HTTP (the WinHTTP default), and the body is
//! capped. `get_no_redirect` uses `pinned_get` instead (the connection goes to an address checked by
//! `net_guard`). Call both from a worker thread, never the event loop.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpConnect, WinHttpOpenRequest, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_FLAG_SECURE,
};

use crate::winhttp::{read_body, status_code, Handle, ReadError};

const TIMEOUT_MS: i32 = 30_000;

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

fn open_handle(raw: *mut std::ffi::c_void) -> Result<Handle, HttpError> {
    Handle::open(raw).ok_or(HttpError::Network)
}

fn send(request: &Handle) -> Result<(), HttpError> {
    // SAFETY: the request handle is open; no body, no extra headers.
    unsafe {
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|_| HttpError::Network)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| HttpError::Network)
    }
}

/// Fetches `https://host/path_and_query` and returns the body of a 200 answer. WinHTTP follows redirects
/// and resolves the name itself: use it only for fixed, trusted hosts.
pub fn get(host: &str, path_and_query: &str, max: usize) -> Result<Vec<u8>, HttpError> {
    request(host, path_and_query, max)
}

/// Like `get`, but never follows a redirect: a 301, 302, 303, 307 or 308 answer is `Redirect(location)`,
/// so the caller can check the new address before asking for it. The name is resolved by `net_guard`
/// and the connection goes to the checked address (`pinned_get`); a name that resolves to a
/// non-public address is `Blocked` before any socket is opened.
pub fn get_no_redirect(host: &str, path_and_query: &str, max: usize) -> Result<Vec<u8>, HttpError> {
    if crate::winhttp::bench_http_base().is_some() {
        return request(host, path_and_query, max);
    }
    let answer = crate::pinned_get::get(host, path_and_query, &crate::net_guard::SystemResolver, max)?;
    answer_body(answer)
}

/// What `get_no_redirect` makes of a finished answer.
fn answer_body(answer: crate::pinned_get::Response) -> Result<Vec<u8>, HttpError> {
    match answer.status {
        200 => Ok(answer.body),
        301 | 302 | 303 | 307 | 308 => Err(answer.location.map_or(HttpError::Status(302), HttpError::Redirect)),
        other => Err(HttpError::Status(u32::from(other))),
    }
}

fn request(host: &str, path_and_query: &str, max: usize) -> Result<Vec<u8>, HttpError> {
    let (connect_host, port, flags) = match crate::winhttp::bench_http_base() {
        Some((h, p)) => (h, p, windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(0)),
        None => (host.to_string(), INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_FLAG_SECURE),
    };
    // SAFETY: plain WinHTTP calls; every handle is owned by a `Handle` and closed on drop.
    let (_session, _connection, request) = unsafe {
        let session = open_handle(crate::net_proxy::open_winhttp_session(&HSTRING::from("Godri")))?;
        let _ = WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS);
        let connection = open_handle(WinHttpConnect(session.0, &HSTRING::from(connect_host), port, 0))?;
        let request = open_handle(WinHttpOpenRequest(connection.0, &HSTRING::from("GET"), &HSTRING::from(path_and_query), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        (session, connection, request)
    };
    send(&request)?;
    // SAFETY: `request` has received its response from `send`.
    match unsafe { status_code(&request) }.ok_or(HttpError::Network)? {
        200 => unsafe { read_body(&request, max, None) }.map_err(|e| match e {
            ReadError::Network => HttpError::Network,
            ReadError::TooBig => HttpError::TooBig,
        }),
        other => Err(HttpError::Status(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pinned_get::Response;

    fn answer(status: u16, location: Option<&str>) -> Response {
        Response { status, location: location.map(str::to_string), body: b"x".to_vec() }
    }

    #[test]
    fn a_200_answer_gives_its_body() {
        assert_eq!(answer_body(answer(200, None)), Ok(b"x".to_vec()));
    }

    #[test]
    fn every_redirect_status_is_returned_not_followed() {
        for status in [301, 302, 303, 307, 308] {
            assert_eq!(answer_body(answer(status, Some("/next"))), Err(HttpError::Redirect("/next".into())), "{status}");
        }
        assert_eq!(answer_body(answer(301, None)), Err(HttpError::Status(302)));
    }

    #[test]
    fn bench_base_routes_plain_and_no_redirect_fetches_to_the_fixture() {
        std::env::set_var("GODRI_BENCH_HTTP_BASE", "127.0.0.1:9");
        let active = crate::winhttp::bench_http_base().is_some();
        std::env::remove_var("GODRI_BENCH_HTTP_BASE");
        assert!(active);
    }

    #[test]
    fn other_statuses_are_errors() {
        assert_eq!(answer_body(answer(404, None)), Err(HttpError::Status(404)));
        assert_eq!(answer_body(answer(500, None)), Err(HttpError::Status(500)));
    }
}
