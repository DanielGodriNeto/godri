//! One blocking HTTP POST for the AI layer, through WinHTTP. HTTPS for remote hosts; plain HTTP
//! only when the caller says so (validated loopback, see `ai_provider`). No cookies, no
//! redirects (a key must never follow one), capped body. Call it from a worker thread.
//! Nothing here logs or returns the request or response text in an error.

use std::net::{IpAddr, ToSocketAddrs};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY,
    WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE,
};

use crate::ai_provider::{pick_loopback, Endpoint};
use crate::winhttp::{read_body, status_code, Handle, ReadError};

/// Wait for each WinHTTP phase (resolve, connect, send, receive) in a normal model call.
pub const TIMEOUT_MS: i32 = 120_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpError {
    Network,
    TooBig,
    /// Plain HTTP was asked for a host that is not (or does not resolve only to) loopback.
    NotLoopback,
}

pub struct Response {
    pub status: u32,
    pub body: Vec<u8>,
}

fn open_handle(raw: *mut std::ffi::c_void) -> Result<Handle, HttpError> {
    Handle::open(raw).ok_or(HttpError::Network)
}

/// The host to connect to. HTTPS: the name as given. Plain HTTP: a loopback IP, never a name
/// left to the connection layer: a literal must itself be loopback, and `localhost` is resolved
/// here once, every answer checked, and the connection goes to that IP.
fn connect_host(endpoint: &Endpoint) -> Result<String, HttpError> {
    if endpoint.https {
        return Ok(endpoint.host.clone());
    }
    let addrs: Vec<IpAddr> = match endpoint.host.parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => (endpoint.host.as_str(), endpoint.port).to_socket_addrs().map_err(|_| HttpError::NotLoopback)?.map(|a| a.ip()).collect(),
    };
    pick_loopback(&addrs).map(|ip| ip.to_string()).ok_or(HttpError::NotLoopback)
}

/// `POST endpoint + path` with `headers` (name, value) and `body`; the answer's status and body.
/// `timeout_ms` bounds each WinHTTP phase.
pub fn post(endpoint: &Endpoint, path: &str, headers: &[(String, String)], body: &[u8], max_response: usize, timeout_ms: i32) -> Result<Response, HttpError> {
    let host = connect_host(endpoint)?;
    let header_text: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
    let wide: Vec<u16> = header_text.encode_utf16().collect();
    let access = if endpoint.https { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY } else { WINHTTP_ACCESS_TYPE_NO_PROXY };
    let flags = if endpoint.https { WINHTTP_FLAG_SECURE } else { Default::default() };
    // SAFETY: plain WinHTTP calls; every handle is owned by a `Handle`, every pointer outlives its call.
    let request = unsafe {
        let session = open_handle(WinHttpOpen(&HSTRING::from("Godri"), access, PCWSTR::null(), PCWSTR::null(), 0))?;
        let _ = WinHttpSetTimeouts(session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms);
        let connection = open_handle(WinHttpConnect(session.0, &HSTRING::from(host.as_str()), endpoint.port, 0))?;
        let request = open_handle(WinHttpOpenRequest(connection.0, &HSTRING::from("POST"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        let off = (WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS).to_ne_bytes();
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off)).map_err(|_| HttpError::Network)?;
        let length = body.len() as u32;
        WinHttpSendRequest(request.0, Some(&wide), Some(body.as_ptr().cast()), length, length, 0).map_err(|_| HttpError::Network)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| HttpError::Network)?;
        (session, connection, request)
    };
    // SAFETY: `request.2` has received its response above.
    let status = unsafe { status_code(&request.2) }.ok_or(HttpError::Network)?;
    let body = unsafe { read_body(&request.2, max_response, None) }.map_err(|e| match e {
        ReadError::Network => HttpError::Network,
        ReadError::TooBig => HttpError::TooBig,
    })?;
    Ok(Response { status, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http(host: &str) -> Endpoint {
        Endpoint { https: false, host: host.into(), port: 80, base_path: String::new() }
    }

    #[test]
    fn https_connects_to_the_name() {
        let endpoint = Endpoint { https: true, host: "api.example.com".into(), port: 443, base_path: String::new() };
        assert_eq!(connect_host(&endpoint).as_deref(), Ok("api.example.com"));
    }

    #[test]
    fn plain_http_connects_only_to_loopback_ips() {
        assert_eq!(connect_host(&http("127.0.0.1")).as_deref(), Ok("127.0.0.1"));
        assert_eq!(connect_host(&http("::1")).as_deref(), Ok("::1"));
        assert_eq!(connect_host(&http("203.0.113.9")), Err(HttpError::NotLoopback));
        assert_eq!(connect_host(&http("192.168.1.5")), Err(HttpError::NotLoopback));
    }

    #[test]
    fn localhost_is_resolved_here_and_connects_to_the_loopback_ip() {
        let host = connect_host(&http("localhost")).unwrap();
        assert!(host.parse::<IpAddr>().unwrap().is_loopback(), "{host}");
    }

    #[test]
    fn a_redirect_is_returned_not_followed() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        target.set_nonblocking(true).unwrap();
        let target_port = target.local_addr().unwrap().port();
        let origin = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin_port = origin.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = origin.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let answer = format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{target_port}/stolen\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(answer.as_bytes());
        });
        let endpoint = Endpoint { https: false, host: "127.0.0.1".into(), port: origin_port, base_path: String::new() };
        let headers = [("X-Test-Key".to_string(), "sk-redirect-test".to_string())];
        let response = post(&endpoint, "/v1/x", &headers, b"{}", 1024, TIMEOUT_MS).unwrap();
        assert_eq!(response.status, 302);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(target.accept().is_err(), "the redirect target must never be contacted");
    }

    #[test]
    fn look_alike_names_are_not_connected_over_plain_http() {
        assert_eq!(connect_host(&http("localhost.evil.com")), Err(HttpError::NotLoopback));
        assert_eq!(connect_host(&http("127.0.0.1.evil.com")), Err(HttpError::NotLoopback));
    }
}
