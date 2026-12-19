//! Serves the UI files embedded at build time over the `tandem` custom
//! protocol (the name is kept on purpose: see `SCHEME`). Only the embedded table is consulted: no filesystem access.

use std::borrow::Cow;

use wry::http::{header, Request, Response, StatusCode};

include!(concat!(env!("OUT_DIR"), "/ui_files.rs"));

/// Scheme name registered with wry; WebView2 exposes it as `http://tandem.localhost/`. It keeps the
/// old product name on purpose: the browser stores the UI's localStorage (custom themes, start
/// page background, panel layout, reader settings) per origin, and a new origin would lose it
/// all. The user never sees this address.
pub const SCHEME: &str = "tandem";
/// Address of the UI entry page.
pub const INDEX_URL: &str = "http://tandem.localhost/index.html";

/// Host the UI is served from (`SCHEME` seen through WebView2).
const UI_HOST: &str = "tandem.localhost";

/// True when an IPC message comes from the embedded UI: scheme `http`, host exactly `tandem.localhost`,
/// no userinfo, default port. Anything else (another site, `about:blank`, `file:`) is not the UI.
pub fn ui_origin_ok(uri: &wry::http::Uri) -> bool {
    let Some(authority) = uri.authority() else { return false };
    uri.scheme_str() == Some("http")
        && !authority.as_str().contains('@')
        && authority.host().eq_ignore_ascii_case(UI_HOST)
        && matches!(authority.port_u16(), None | Some(80))
}

type Table =[(&'static str, &'static [u8])];

/// Content type for a file name, by extension.
pub fn content_type(path: &str) -> &'static str {
    let extension = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match extension.as_deref() {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        Some("json") => "application/json; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Looks up a request path in `files`. Anything that is not a plain relative
/// path (parent segments, backslashes, empty segments) is rejected.
fn lookup(files: &Table, request_path: &str) -> Option<&'static [u8]> {
    let trimmed = request_path.strip_prefix('/').unwrap_or(request_path);
    let path = if trimmed.is_empty() { "index.html" } else { trimmed };
    let clean = path.split('/').all(|s| !s.is_empty() && s != "." && s != "..");
    if !clean || path.contains('\\') {
        return None;
    }
    files.iter().find(|(name, _)| *name == path).map(|(_, bytes)| *bytes)
}

fn respond_from(files: &Table, request_path: &str) -> Response<Cow<'static, [u8]>> {
    let Some(bytes) = lookup(files, request_path) else {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY)
            .body(Cow::Borrowed(&b"not found"[..]))
            .unwrap_or_default();
    };
    let name = request_path.strip_prefix('/').unwrap_or(request_path);
    let name = if name.is_empty() { "index.html" } else { name };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type(name))
        .header(header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY)
        .body(Cow::Borrowed(bytes))
        .unwrap_or_default()
}

/// Content-Security-Policy sent with every UI response: only the embedded files, no plugins,
/// frames, base rewrite, form posts or external embeds. Inline styles are allowed because the
/// UI sets element styles; inline scripts, eval and event-handler attributes are not.
pub const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https://icons.duckduckgo.com; font-src 'self' data:; connect-src 'self' data: blob: https://geocoding-api.open-meteo.com https://api.open-meteo.com; media-src 'self' blob:; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'";

/// The wry handler: answers a request from the embedded table.
pub fn handle(_: wry::WebViewId, request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    respond_from(UI_FILES, request.uri().path())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: &Table = &[("index.html", b"<html>"), ("css/app.css", b"a{}"), ("secret.txt", b"x")];

    fn origin(text: &str) -> bool {
        // A text that is not even a valid URI never reaches `ui_origin_ok`: wry hands over a parsed `Uri`.
        text.parse::<wry::http::Uri>().is_ok_and(|uri| ui_origin_ok(&uri))
    }

    #[test]
    fn the_embedded_ui_origin_is_accepted() {
        assert!(origin(INDEX_URL));
        assert!(origin("http://tandem.localhost/"));
        assert!(origin("http://tandem.localhost/css/app.css"));
        assert!(origin("http://tandem.localhost:80/index.html"));
        assert!(origin("http://TANDEM.localhost/index.html"));
    }

    #[test]
    fn any_other_origin_is_refused() {
        for uri in [
            "http://tandem.localhost.evil.com/",
            "http://evil.tandem.localhost/",
            "https://tandem.localhost/",
            "http://user@tandem.localhost/",
            "http://tandem.localhost@evil.com/",
            "http://tandem.localhost:8080/",
            "http://tandem.localhost./",
            "http://127.0.0.1/",
            "http://localhost/",
            "about:blank",
            "file:///C:/x.html",
            "tandem://localhost/",
            "/index.html",
        ] {
            assert!(!origin(uri), "{uri} must be refused");
        }
    }

    /// Without an icon link, WebView2 asks the UI origin for `/favicon.ico`, gets a 404 and logs a
    /// console error on every load. The embedded UI has no such file, so the page must declare one.
    #[test]
    fn the_ui_page_declares_an_icon_so_no_favicon_request_is_made() {
        let index = UI_FILES.iter().find(|(name, _)| *name == "index.html").expect("index.html is embedded").1;
        let index = std::str::from_utf8(index).expect("index.html is utf-8");
        let head = &index[..index.find("</head>").expect("index.html has a head")];
        assert!(head.contains("rel=\"icon\""), "index.html needs <link rel=\"icon\"> in its head");
        assert!(lookup(UI_FILES, "/favicon.ico").is_none(), "no favicon.ico is embedded, so the link must not point at one");
    }

    #[test]
    fn finds_files_and_defaults_to_index() {
        assert_eq!(lookup(FILES, "/index.html"), Some(&b"<html>"[..]));
        assert_eq!(lookup(FILES, "/"), Some(&b"<html>"[..]));
        assert_eq!(lookup(FILES, "/css/app.css"), Some(&b"a{}"[..]));
    }

    #[test]
    fn unknown_paths_are_404() {
        assert_eq!(lookup(FILES, "/nope.js"), None);
        assert_eq!(respond_from(FILES, "/nope.js").status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn rejects_traversal() {
        assert_eq!(lookup(FILES, "/../secret.txt"), None);
        assert_eq!(lookup(FILES, "/css/../secret.txt"), None);
        assert_eq!(lookup(FILES, "/css\\..\\secret.txt"), None);
        assert_eq!(lookup(FILES, "//secret.txt"), None);
        assert_eq!(lookup(FILES, "/%2e%2e/secret.txt"), None);
    }

    #[test]
    fn content_types_by_extension() {
        assert!(content_type("a.html").starts_with("text/html"));
        assert!(content_type("a.css").starts_with("text/css"));
        assert!(content_type("a.js").starts_with("text/javascript"));
        assert_eq!(content_type("a.svg"), "image/svg+xml");
        assert_eq!(content_type("a.png"), "image/png");
        assert_eq!(content_type("a.woff2"), "font/woff2");
        assert!(content_type("a.json").starts_with("application/json"));
        assert_eq!(content_type("a.bin"), "application/octet-stream");
        assert_eq!(content_type("noext"), "application/octet-stream");
    }

    #[test]
    fn ok_response_carries_type_and_body() {
        let response = respond_from(FILES, "/css/app.css");
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/css"));
        assert_eq!(response.body().as_ref(), b"a{}");
    }

    #[test]
    fn every_ui_response_carries_a_restrictive_csp() {
        for (name, _) in UI_FILES {
            let response = respond_from(UI_FILES, &format!("/{name}"));
            assert_eq!(response.status(), StatusCode::OK, "{name}");
            let csp = response
                .headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_else(|| panic!("{name} has no Content-Security-Policy header"));
            assert!(csp.contains("default-src 'self'"), "{name}: {csp}");
            assert!(csp.contains("script-src 'self'"), "{name}: {csp}");
            assert!(csp.contains("object-src 'none'"), "{name}: {csp}");
            assert!(csp.contains("frame-src 'none'"), "{name}: {csp}");
            assert!(csp.contains("base-uri 'none'"), "{name}: {csp}");
            assert!(!csp.contains("unsafe-eval"), "{name}: {csp}");
            assert!(!csp.contains("script-src 'unsafe-inline'"), "{name}: {csp}");
        }
    }

    #[test]
    fn prop_lookup_only_returns_exact_embedded_files() {
        crate::proptest::check("protocol_lookup_no_traversal", 0x119_0016, 400, |rng| {
            let fuzz = rng.gen_adversarial_str(64);
            let trav = format!("/../{fuzz}");
            if lookup(FILES, &trav).is_some() || lookup(FILES, &format!("/css\\..\\{fuzz}")).is_some() {
                return Err(format!("traversal succeeded for {trav:?}"));
            }
            if let Some(bytes) = lookup(FILES, &fuzz) {
                let matched = FILES.iter().any(|(name, data)| {
                    let trimmed = fuzz.strip_prefix('/').unwrap_or(&fuzz);
                    let expected = if trimmed.is_empty() { "index.html" } else { trimmed };
                    *name == expected && *data == bytes
                });
                if !matched {
                    return Err(format!("lookup returned unexpected file for {fuzz:?}"));
                }
            }
            Ok(())
        });
    }
}
