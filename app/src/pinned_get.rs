//! A read-only HTTPS client that connects to the address `net_guard` approved. The name is
//! resolved once, every address must be public, the socket goes to one of those addresses, and
//! TLS (SNI and certificate check) and the `Host` header use the original name. No cookies, no
//! automatic redirects, a capped body and a 30 second budget. Blocking: call it from a worker.
//!
//! With a manual proxy (settings) the socket goes to the proxy and the destination is checked
//! first; the proxy then resolves the name by itself for the `CONNECT`, so rebinding is only
//! closed on direct connections. In the system-proxy mode this client connects directly
//! (WinHTTP's automatic proxy discovery is not available to a raw socket).

use std::io::{self, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use rustls_platform_verifier::BuilderVerifierExt;

use crate::http_get::HttpError;
use crate::http_wire::{Source, Wire};
use crate::net_guard::{self, Refusal, Resolver, SystemResolver};

const TOTAL: Duration = Duration::from_secs(30);
const CONNECT: Duration = Duration::from_secs(10);

/// A finished answer. The body is read only for 2xx; a redirect carries its `Location` as sent.
#[derive(Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub location: Option<String>,
    pub body: Vec<u8>,
}

/// Where a socket must be opened.
pub enum Dest<'a> {
    /// An address `net_guard` approved.
    Pinned(SocketAddr),
    /// The configured proxy, by name and port.
    Proxy(&'a str, u16),
}

type Dial<'a> = &'a dyn Fn(&Dest) -> io::Result<TcpStream>;

impl Source for TcpStream {
    fn arm(&mut self, left: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(left))
    }
}

impl Source for StreamOwned<ClientConnection, TcpStream> {
    fn arm(&mut self, left: Duration) -> io::Result<()> {
        self.sock.set_read_timeout(Some(left))
    }
}

/// The parts of a request that tests replace: resolver, sockets, TLS trust, port and proxy.
struct Client<'a> {
    resolver: &'a dyn Resolver,
    tls: Arc<ClientConfig>,
    dial: Dial<'a>,
    port: u16,
    proxy: Option<(String, u16)>,
}

/// Fetches `https://host/path_and_query`. The host must resolve only to public addresses
/// (`Blocked` otherwise, before any socket is opened).
pub fn get(host: &str, path_and_query: &str, resolver: &dyn Resolver, max: usize) -> Result<Response, HttpError> {
    let tls = platform_tls().ok_or(HttpError::Tls)?;
    let proxy = match crate::net_proxy::current() {
        crate::net_proxy::NetProxy::Manual(p) => Some((p.host().to_string(), p.port())),
        _ => None,
    };
    Client { resolver, tls, dial: &dial_real, port: 443, proxy }.get(host, path_and_query, max)
}

/// TLS that trusts what Windows trusts. One config for the whole run.
fn platform_tls() -> Option<Arc<ClientConfig>> {
    static CONFIG: OnceLock<Option<Arc<ClientConfig>>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
            let builder = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().ok()?;
            let mut config = builder.with_platform_verifier().ok()?.with_no_client_auth();
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
            Some(Arc::new(config))
        })
        .clone()
}

fn dial_real(dest: &Dest) -> io::Result<TcpStream> {
    let addresses: Vec<SocketAddr> = match dest {
        Dest::Pinned(address) => vec![*address],
        Dest::Proxy(host, port) => SystemResolver.lookup(host)?.into_iter().map(|ip| SocketAddr::new(ip, *port)).collect(),
    };
    let mut last = io::Error::from(io::ErrorKind::NotFound);
    for address in addresses {
        match TcpStream::connect_timeout(&address, CONNECT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn valid_host(host: &str) -> bool {
    !host.is_empty() && host.len() <= 253 && host.parse::<IpAddr>().is_err() && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn valid_path(path: &str) -> bool {
    path.starts_with('/') && path.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

fn map_io(error: io::Error) -> HttpError {
    if error.kind() == io::ErrorKind::InvalidData { HttpError::Tls } else { HttpError::Network }
}

impl Client<'_> {
    fn get(&self, host: &str, path_and_query: &str, max: usize) -> Result<Response, HttpError> {
        if !valid_host(host) || !valid_path(path_and_query) {
            return Err(HttpError::Protocol);
        }
        let addresses = net_guard::resolve_public(self.resolver, host).map_err(|refusal| match refusal {
            Refusal::NotPublic(_) => HttpError::Blocked,
            Refusal::Unresolved(_) => HttpError::Network,
        })?;
        let deadline = Instant::now() + TOTAL;
        let tcp = self.connect(host, &addresses)?;
        let name = ServerName::try_from(host.to_string()).map_err(|_| HttpError::Protocol)?;
        let conn = ClientConnection::new(self.tls.clone(), name).map_err(|_| HttpError::Tls)?;
        let mut tls = StreamOwned::new(conn, tcp);
        while tls.conn.is_handshaking() {
            tls.conn.complete_io(&mut tls.sock).map_err(map_io)?;
        }
        let request = format!("GET {path_and_query} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Godri\r\nAccept: */*\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n");
        tls.write_all(request.as_bytes()).and_then(|()| tls.flush()).map_err(map_io)?;
        let mut wire = Wire::new(tls, deadline);
        let head = wire.read_head()?;
        let body = if (200..300).contains(&head.status) { wire.read_body(&head, max)? } else { Vec::new() };
        Ok(Response { status: head.status, location: head.header("location").map(str::to_string), body })
    }

    /// A TCP stream to the approved address, or to the proxy with a tunnel to the host open.
    fn connect(&self, host: &str, addresses: &[IpAddr]) -> Result<TcpStream, HttpError> {
        let stream = match &self.proxy {
            None => addresses.iter().find_map(|ip| (self.dial)(&Dest::Pinned(SocketAddr::new(*ip, self.port))).ok()),
            Some((proxy_host, proxy_port)) => (self.dial)(&Dest::Proxy(proxy_host, *proxy_port)).ok(),
        };
        let stream = stream.ok_or(HttpError::Network)?;
        let _ = stream.set_nodelay(true); // the handshake and the request are small writes
        let _ = stream.set_write_timeout(Some(TOTAL));
        let _ = stream.set_read_timeout(Some(CONNECT));
        match self.proxy {
            None => Ok(stream),
            Some(_) => self.tunnel(stream, host),
        }
    }

    /// `CONNECT host:port`; nothing may follow the proxy's answer before the TLS hello.
    fn tunnel(&self, mut stream: TcpStream, host: &str) -> Result<TcpStream, HttpError> {
        let target = format!("{host}:{}", self.port);
        write!(stream, "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").map_err(map_io)?;
        let mut wire = Wire::new(stream, Instant::now() + CONNECT);
        let head = wire.read_head()?;
        if !(200..300).contains(&head.status) || wire.buffered() != 0 {
            return Err(HttpError::Network);
        }
        Ok(wire.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net_guard::FakeResolver;
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, KeyUsagePurpose};
    use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
    use rustls::{RootCertStore, ServerConfig, ServerConnection};
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::Mutex;
    use std::thread::JoinHandle;

    fn provider() -> Arc<rustls::crypto::CryptoProvider> {
        Arc::new(rustls::crypto::aws_lc_rs::default_provider())
    }

    /// A private CA and a server config with a certificate for `name`; the client config trusts the CA.
    fn pki(name: &str) -> (Arc<ServerConfig>, Arc<ClientConfig>) {
        let ca_key = KeyPair::generate().unwrap();
        let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        let ca = ca_params.self_signed(&ca_key).unwrap();
        let issuer = Issuer::new(ca_params, ca_key);
        let leaf_key = KeyPair::generate().unwrap();
        let leaf = CertificateParams::new(vec![name.to_string()]).unwrap().signed_by(&leaf_key, &issuer).unwrap();
        let key = PrivatePkcs8KeyDer::from(leaf_key.serialize_der());
        let server = ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![leaf.der().clone()], key.into())
            .unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(ca.der().to_vec())).unwrap();
        let mut client = ClientConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth();
        client.alpn_protocols = vec![b"http/1.1".to_vec()];
        (Arc::new(server), Arc::new(client))
    }

    #[derive(Default, Debug)]
    struct Seen {
        sni: Option<String>,
        request: String,
        connect_line: Option<String>,
    }

    /// A one-connection TLS server on loopback. With `proxy` it first plays an HTTP proxy.
    fn serve(config: Arc<ServerConfig>, proxy: bool, reply: Vec<u8>) -> (u16, JoinHandle<Seen>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let mut seen = Seen::default();
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            // Without this, Nagle plus delayed ACKs can stall the small answer for many seconds.
            sock.set_nodelay(true).unwrap();
            if proxy {
                let mut line = Vec::new();
                let mut byte = [0u8; 1];
                while !line.ends_with(b"\r\n\r\n") && sock.read(&mut byte).unwrap_or(0) == 1 {
                    line.push(byte[0]);
                }
                seen.connect_line = String::from_utf8_lossy(&line).lines().next().map(str::to_string);
                sock.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").unwrap();
            }
            let mut tls = StreamOwned::new(ServerConnection::new(config).unwrap(), sock);
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                match tls.read(&mut byte) {
                    Ok(1) => request.push(byte[0]),
                    _ => return seen, // handshake refused by the client
                }
            }
            seen.sni = tls.conn.server_name().map(str::to_string);
            seen.request = String::from_utf8_lossy(&request).into_owned();
            let _ = tls.write_all(&reply);
            let _ = tls.flush();
            tls.conn.send_close_notify();
            let _ = tls.flush();
            // Close politely: dropping a socket with unread input makes Windows send a reset
            // that can discard the answer before the client reads it.
            let _ = tls.sock.shutdown(std::net::Shutdown::Write);
            let _ = tls.sock.set_read_timeout(Some(Duration::from_secs(2)));
            while tls.sock.read(&mut byte).unwrap_or(0) > 0 {}
            seen
        });
        (port, handle)
    }

    struct Rig {
        dialed: Mutex<Vec<String>>,
        port: u16,
    }

    impl Rig {
        fn dial(&self, dest: &Dest) -> io::Result<TcpStream> {
            let label = match dest {
                Dest::Pinned(address) => address.to_string(),
                Dest::Proxy(host, port) => format!("proxy {host}:{port}"),
            };
            self.dialed.lock().unwrap().push(label);
            TcpStream::connect(("127.0.0.1", self.port))
        }

        fn run(&self, tls: Arc<ClientConfig>, resolver: &FakeResolver, proxy: Option<(String, u16)>, host: &str, path: &str, max: usize) -> Result<Response, HttpError> {
            let dial = |dest: &Dest| self.dial(dest);
            Client { resolver, tls, dial: &dial, port: 443, proxy }.get(host, path, max)
        }
    }

    fn rig(port: u16) -> Rig {
        Rig { dialed: Mutex::new(Vec::new()), port }
    }

    fn public(host: &str) -> FakeResolver {
        FakeResolver::default().with(host, &["8.8.8.8"])
    }

    const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello";

    #[test]
    fn connects_to_the_checked_address_with_the_original_name_in_sni_and_host() {
        let (server, client) = pki("feed.example");
        let (port, handle) = serve(server, false, OK.to_vec());
        let rig = rig(port);
        let answer = rig.run(client, &public("feed.example"), None, "feed.example", "/rss.xml?a=1", 100).unwrap();
        assert_eq!((answer.status, answer.body.as_slice()), (200, &b"hello"[..]));
        assert_eq!(*rig.dialed.lock().unwrap(), ["8.8.8.8:443"]);
        let seen = handle.join().unwrap();
        assert_eq!(seen.sni.as_deref(), Some("feed.example"));
        assert!(seen.request.starts_with("GET /rss.xml?a=1 HTTP/1.1\r\n"), "{}", seen.request);
        assert!(seen.request.contains("\r\nHost: feed.example\r\n"), "{}", seen.request);
        assert!(!seen.request.to_ascii_lowercase().contains("cookie"));
    }

    #[test]
    fn a_name_that_resolves_to_a_private_address_is_refused_before_any_socket() {
        let (_, client) = pki("feed.example");
        let rig = rig(1);
        for ip in ["10.0.0.5", "127.0.0.1", "169.254.169.254", "::1", "fd00::1"] {
            let resolver = FakeResolver::default().with("feed.example", &[ip]);
            assert_eq!(rig.run(client.clone(), &resolver, None, "feed.example", "/", 100), Err(HttpError::Blocked), "{ip}");
        }
        let mixed = FakeResolver::default().with("feed.example", &["8.8.8.8", "10.0.0.5"]);
        assert_eq!(rig.run(client.clone(), &mixed, None, "feed.example", "/", 100), Err(HttpError::Blocked));
        assert!(rig.dialed.lock().unwrap().is_empty());
    }

    #[test]
    fn a_name_that_does_not_resolve_is_a_network_error_without_a_socket() {
        let (_, client) = pki("feed.example");
        let rig = rig(1);
        let resolver = FakeResolver::default().failing("feed.example");
        assert_eq!(rig.run(client, &resolver, None, "feed.example", "/", 100), Err(HttpError::Network));
        assert!(rig.dialed.lock().unwrap().is_empty());
    }

    #[test]
    fn a_certificate_for_another_name_fails_the_handshake() {
        let (server, client) = pki("other.example");
        let (port, handle) = serve(server, false, OK.to_vec());
        let rig = rig(port);
        assert_eq!(rig.run(client, &public("feed.example"), None, "feed.example", "/", 100), Err(HttpError::Tls));
        assert!(handle.join().unwrap().request.is_empty(), "no request may be sent after a failed handshake");
    }

    #[test]
    fn an_answer_over_the_limit_is_too_big() {
        let (server, client) = pki("feed.example");
        let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n".iter().copied().chain(std::iter::repeat(b'x').take(100)).collect();
        let (port, handle) = serve(server, false, reply);
        assert_eq!(rig(port).run(client, &public("feed.example"), None, "feed.example", "/", 10), Err(HttpError::TooBig));
        handle.join().unwrap();
    }

    #[test]
    fn a_giant_header_is_refused() {
        let (server, client) = pki("feed.example");
        let mut reply = b"HTTP/1.1 200 OK\r\nX-Big: ".to_vec();
        reply.extend(std::iter::repeat(b'a').take(40_000));
        reply.extend_from_slice(b"\r\n\r\nbody");
        let (port, handle) = serve(server, false, reply);
        assert_eq!(rig(port).run(client, &public("feed.example"), None, "feed.example", "/", 100), Err(HttpError::Protocol));
        handle.join().unwrap();
    }

    #[test]
    fn chunked_answers_are_decoded() {
        let (server, client) = pki("feed.example");
        let reply = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n".to_vec();
        let (port, handle) = serve(server, false, reply);
        let answer = rig(port).run(client, &public("feed.example"), None, "feed.example", "/", 100).unwrap();
        assert_eq!(answer.body, b"abcde");
        handle.join().unwrap();
    }

    #[test]
    fn redirects_are_returned_and_never_followed() {
        for status in [301, 302, 303, 307, 308] {
            let (server, client) = pki("feed.example");
            let reply = format!("HTTP/1.1 {status} Moved\r\nLocation: https://elsewhere.example/feed\r\nContent-Length: 0\r\n\r\n").into_bytes();
            let (port, handle) = serve(server, false, reply);
            let rig = rig(port);
            let answer = rig.run(client, &public("feed.example"), None, "feed.example", "/old", 100).unwrap();
            assert_eq!((answer.status, answer.location.as_deref()), (status, Some("https://elsewhere.example/feed")));
            assert_eq!(rig.dialed.lock().unwrap().len(), 1, "{status}");
            handle.join().unwrap();
        }
    }

    #[test]
    fn with_a_proxy_the_destination_is_checked_first_and_then_tunnelled() {
        let (server, client) = pki("feed.example");
        let (port, handle) = serve(server, true, OK.to_vec());
        let rig = rig(port);
        let proxy = Some(("proxy.example".to_string(), 3128));
        let answer = rig.run(client.clone(), &public("feed.example"), proxy.clone(), "feed.example", "/", 100).unwrap();
        assert_eq!(answer.body, b"hello");
        assert_eq!(*rig.dialed.lock().unwrap(), ["proxy proxy.example:3128"]);
        let seen = handle.join().unwrap();
        assert_eq!(seen.connect_line.as_deref(), Some("CONNECT feed.example:443 HTTP/1.1"));
        assert_eq!(seen.sni.as_deref(), Some("feed.example"));

        let private = FakeResolver::default().with("feed.example", &["10.0.0.5"]);
        let blocked = self::rig(1);
        assert_eq!(blocked.run(client, &private, proxy, "feed.example", "/", 100), Err(HttpError::Blocked));
        assert!(blocked.dialed.lock().unwrap().is_empty(), "the proxy must not even be contacted");
    }

    #[test]
    fn hosts_and_paths_that_could_inject_headers_are_refused() {
        let (_, client) = pki("feed.example");
        let rig = rig(1);
        let resolver = public("feed.example");
        for (host, path) in [("feed.example", "/a b"), ("feed.example", "/a\r\nX: y"), ("feed.example", "no-slash"), ("feed.example\r\nX: y", "/"), ("", "/"), ("8.8.8.8", "/")] {
            assert_eq!(rig.run(client.clone(), &resolver, None, host, path, 100), Err(HttpError::Protocol), "{host:?} {path:?}");
        }
        assert!(rig.dialed.lock().unwrap().is_empty());
    }

    /// Needs the internet: run with `--ignored`. Checks the real Windows certificate verifier.
    #[test]
    #[ignore = "needs the internet"]
    fn a_real_site_is_fetched_with_the_windows_trust_store() {
        let answer = get("example.com", "/", &SystemResolver, 1 << 20).unwrap();
        assert_eq!(answer.status, 200);
        assert!(String::from_utf8_lossy(&answer.body).contains("Example Domain"));
        assert_eq!(get("self-signed.badssl.com", "/", &SystemResolver, 1 << 20), Err(HttpError::Tls));
    }
}
