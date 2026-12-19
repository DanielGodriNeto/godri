//! Safety rules of agent mode, as pure functions: which tabs an agent may
//! touch, which fields it may not type into, when a human must take over.

use serde::Deserialize;

// The local-fixture hook (`agent-test-hooks`, issue #101) must never exist in a
// release build: a release build with the feature fails at compile time.
#[cfg(all(feature = "agent-test-hooks", not(debug_assertions)))]
compile_error!("agent-test-hooks is test-only and cannot be built with a release profile");

/// The only workspace an agent can address.
pub const WORKSPACE: &str = "Agentes";

/// A tab is addressable only when the browser created it for an agent and it
/// still sits in the agent workspace. The user's own tabs are invisible.
pub fn addressable(workspace: &str, created_for_agent: bool) -> bool {
    created_for_agent && workspace == WORKSPACE
}

/// What the page told us about the element `type` was aimed at.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct ElementFacts {
    pub found: bool,
    pub error: String,
    pub tag: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub autocomplete: String,
    pub name: String,
    pub id: String,
    #[serde(rename = "ariaLabel")]
    pub aria_label: String,
    pub placeholder: String,
    pub editable: bool,
}

/// Pages where money changes hands: the human takes over before the agent clicks anything.
pub fn is_payment_page(url: &str) -> bool {
    const SEGMENTS: &[&str] = &[
        "checkout", "payment", "payments", "pagamento", "pagar", "pay", "billing", "cart", "carrinho", "finalizar",
        "finalizar-compra", "compra",
    ];
    const HOST_LABELS: &[&str] =
        &["pay", "checkout", "payments", "pagamento", "paypal", "stripe", "mercadopago", "pagseguro", "pagbank"];
    let Ok(parsed) = url::Url::parse(url) else { return false };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let in_host = host.split('.').any(|label| HOST_LABELS.contains(&label));
    let in_path = parsed
        .path_segments()
        .is_some_and(|mut s| s.any(|seg| SEGMENTS.contains(&seg.to_ascii_lowercase().as_str())));
    in_path || in_host
}

/// What the page script can find that needs a human, most urgent first.
const PRIORITY: &[&str] = &["payment", "frame_payment", "card", "password", "captcha"];

/// UI text for a detection code.
pub fn detection_reason(code: &str) -> Option<&'static str> {
    match code {
        "password" => Some("Campo de senha na página"),
        "card" => Some("Campo de cartão na página"),
        "captcha" => Some("Captcha na página"),
        "payment" => Some(PAYMENT_REASON),
        "frame_payment" => Some("Formulário de pagamento de outro site na página"),
        _ => None,
    }
}

/// The most urgent code in `codes` that is not `suppressed` (the one the human
/// just handled on this exact page). Unknown codes are ignored.
pub fn first_unresolved(codes: &[String], suppressed: Option<&str>) -> Option<&'static str> {
    PRIORITY.iter().copied().find(|p| Some(*p) != suppressed && codes.iter().any(|c| c == p))
}

pub const PAYMENT_REASON: &str = "Página de pagamento";

/// Substrings of an iframe address that mark a captcha.
pub const CAPTCHA_FRAMES: &[&str] = &["recaptcha", "hcaptcha", "challenges.cloudflare.com", "arkoselabs", "funcaptcha", "geetest"];
/// Hosts (and their subdomains) whose iframes are card or payment forms.
pub const PAYMENT_FRAME_HOSTS: &[&str] = &[
    "stripe.com", "stripe.network", "paypal.com", "paypalobjects.com", "mercadopago.com", "mercadopago.com.br",
    "mercadolibre.com", "pagseguro.uol.com.br", "pagbank.com.br", "pagar.me", "braintreegateway.com", "adyen.com",
    "checkout.com", "pay.google.com", "squareup.com", "cielo.com.br", "iugu.com", "asaas.com", "efipay.com.br",
];

/// What an iframe pointing at `src` is: `captcha`, `frame_payment` or nothing.
#[cfg(test)]
pub fn frame_kind(src: &str) -> Option<&'static str> {
    let lower = src.to_ascii_lowercase();
    if CAPTCHA_FRAMES.iter().any(|hint| lower.contains(hint)) {
        return Some("captcha");
    }
    let host = url::Url::parse(src).ok()?.host_str()?.to_ascii_lowercase();
    let known = PAYMENT_FRAME_HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")));
    known.then_some("frame_payment")
}

// ---- hosts the agent may not reach ----

/// Loopback, private, link-local and other non-public addresses.
pub fn is_blocked_ip(ip: std::net::IpAddr) -> bool {
    if ip.is_loopback() && test_loopback_allowed() {
        return false;
    }
    !crate::net_guard::is_public_ip(ip)
}

/// Test-only loopback escape hatch for the local fixtures (issue #101). It only
/// exists when the crate is compiled with `agent-test-hooks` (which a release
/// build rejects at compile time) and only when the test driver sets
/// `GODRI_AGENT_TEST_LOOPBACK=1` explicitly in the process environment.
#[cfg(feature = "agent-test-hooks")]
pub fn test_loopback_allowed() -> bool {
    std::env::var_os("GODRI_AGENT_TEST_LOOPBACK").is_some_and(|v| v.to_str() == Some("1"))
}

#[cfg(not(feature = "agent-test-hooks"))]
pub fn test_loopback_allowed() -> bool {
    false
}

/// True for names that point inside the user's machine or network.
fn is_local_name(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    if name.parse::<std::net::IpAddr>().is_ok_and(is_blocked_ip) {
        return true;
    }
    if test_loopback_allowed() && (name == "localhost" || name.ends_with(".localhost")) {
        return false;
    }
    const SUFFIXES: &[&str] = &[".localhost", ".local", ".internal", ".lan", ".home.arpa", ".localdomain", ".intranet"];
    name.is_empty() || !name.contains('.') || name == "localhost" || SUFFIXES.iter().any(|s| name.ends_with(s))
}

/// True when `url` is a web address the agent may not open: IP literals in
/// private ranges (any spelling the URL parser normalizes: `127.1`,
/// `2130706433`, `[::1]`), `localhost` and other local names.
pub fn is_blocked_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else { return false };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false; // about:blank and browser error pages are not network places
    }
    match parsed.host() {
        Some(url::Host::Ipv4(ip)) => is_blocked_ip(ip.into()),
        Some(url::Host::Ipv6(ip)) => is_blocked_ip(ip.into()),
        Some(url::Host::Domain(name)) => is_local_name(name),
        None => false,
    }
}

/// Called by the browser engine on every navigation of an agent tab, redirects
/// included (WebView2 NavigationStarting): private, loopback and link-local
/// places, as well as dangerous or internal schemes (`file:`, `javascript:`,
/// `data:`, `godri:`, etc.), are cancelled whatever the page or a server asks
/// for. Only public `http(s)`, `about:blank` and `chrome-error:` pass. It only
/// sees the URL, so a public name that resolves inside the network is left to
/// the DNS check before `open`/`goto`; rebinding between that check and the
/// connection, and subresource or `fetch` requests, are not covered.
pub fn allows_navigation(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else { return false };
    match parsed.scheme() {
        "http" | "https" => !is_blocked_url(url),
        "about" => parsed.as_str() == "about:blank",
        "chrome-error" => true,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavVerdict {
    Allow,
    Block,
}

/// Decides whether a main-frame navigation in an agent tab may proceed without
/// asking the user first: private/unsafe URLs are always blocked, `about:blank`
/// and `chrome-error:` pass, and public `http(s)` URLs pass only when their
/// registrable site is in `task_sites` or `approved`.
pub fn navigation_verdict(
    url: &str,
    task_sites: &crate::agent::guard::TaskSites,
    approved: &std::collections::HashSet<String>,
) -> NavVerdict {
    if !allows_navigation(url) {
        return NavVerdict::Block;
    }
    let Ok(parsed) = url::Url::parse(url) else {
        return NavVerdict::Block;
    };
    match parsed.scheme() {
        "about" | "chrome-error" => NavVerdict::Allow,
        "http" | "https" => {
            if !task_sites.needs_question(None, url) {
                return NavVerdict::Allow;
            }
            if let Some(host) = parsed.host_str() {
                let site = crate::agent::guard::registrable(host);
                if approved.contains(&site) {
                    return NavVerdict::Allow;
                }
            }
            NavVerdict::Block
        }
        _ => NavVerdict::Block,
    }
}

#[derive(Default)]
struct AgentNavPolicy {
    task_sites: crate::agent::guard::TaskSites,
    approved: std::collections::HashSet<String>,
    blocked_navigation: Option<String>,
}

static AGENT_NAV_POLICY: std::sync::OnceLock<std::sync::Mutex<AgentNavPolicy>> = std::sync::OnceLock::new();

fn nav_policy() -> &'static std::sync::Mutex<AgentNavPolicy> {
    AGENT_NAV_POLICY.get_or_init(|| std::sync::Mutex::new(AgentNavPolicy::default()))
}

pub fn sync_nav_policy(task_sites: crate::agent::guard::TaskSites, approved: std::collections::HashSet<String>) {
    if let Ok(mut p) = nav_policy().lock() {
        p.task_sites = task_sites;
        p.approved = approved;
    }
}

pub fn check_agent_navigation(url: &str) -> bool {
    let Ok(mut p) = nav_policy().lock() else {
        return allows_navigation(url);
    };
    if navigation_verdict(url, &p.task_sites, &p.approved) == NavVerdict::Allow {
        true
    } else {
        let host = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_else(|| url.to_string());
        p.blocked_navigation = Some(host);
        false
    }
}

pub fn take_blocked_navigation() -> Option<String> {
    nav_policy().lock().ok().and_then(|mut p| p.blocked_navigation.take())
}

// ---- sensitive fields ----

/// Names that mark a password or code field, however the input is typed.
pub const PASSWORD_HINTS: &[&str] = &["password", "passwd", "pwd", "senha", "contrasena", "passcode"];
/// Names that mark a card field (English, Portuguese and Spanish), accents and separators removed.
pub const CARD_HINTS: &[&str] = &[
    "cardnumber", "cardnum", "creditcard", "cardholder", "ccnum", "securitycode", "expirydate", "expirationdate",
    "expdate", "cvv", "cvc", "cartao", "validade", "tarjeta", "codigodeseguranca",
];
/// `autocomplete` tokens that mark a password or one-time code.
pub const PASSWORD_AUTOCOMPLETE: &[&str] = &["current-password", "new-password", "one-time-code"];

/// Lowercase, accents removed, only letters and digits kept: `Número do Cartão` becomes `numerodocartao`.
pub fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c.to_lowercase().next().unwrap_or(c) {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Sensitive {
    Password,
    Card,
}

/// Is this a password or card field? Decided from its type, `autocomplete`,
/// and its name, id, aria-label and placeholder.
pub fn sensitive_kind(f: &ElementFacts) -> Option<Sensitive> {
    if f.kind.trim().eq_ignore_ascii_case("password") {
        return Some(Sensitive::Password);
    }
    let autocomplete = f.autocomplete.to_ascii_lowercase();
    let tokens: Vec<&str> = autocomplete.split_whitespace().collect();
    if tokens.iter().any(|t| PASSWORD_AUTOCOMPLETE.contains(t)) {
        return Some(Sensitive::Password);
    }
    if tokens.iter().any(|t| t.starts_with("cc-")) {
        return Some(Sensitive::Card);
    }
    let names: Vec<String> = [&f.name, &f.id, &f.aria_label, &f.placeholder].iter().map(|v| fold(v)).collect();
    let hit = |hints: &[&str]| names.iter().any(|n| hints.iter().any(|h| n.contains(h)));
    if hit(PASSWORD_HINTS) {
        return Some(Sensitive::Password);
    }
    hit(CARD_HINTS).then_some(Sensitive::Card)
}

/// Why `type` must refuse this element, if it must.
pub fn refuse_type(f: &ElementFacts) -> Option<&'static str> {
    if !f.found {
        return Some(if f.error.is_empty() { "not_found" } else { "bad_selector" });
    }
    match sensitive_kind(f) {
        Some(Sensitive::Password) => return Some("refused_password_field"),
        Some(Sensitive::Card) => return Some("refused_card_field"),
        None => {}
    }
    (!f.editable).then_some("not_editable")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(kind: &str) -> ElementFacts {
        ElementFacts { found: true, tag: "input".into(), kind: kind.into(), editable: true, ..Default::default() }
    }

    #[test]
    fn only_tabs_made_for_agents_in_the_agent_workspace_are_addressable() {
        assert!(addressable("Agentes", true));
        assert!(!addressable("Geral", true));
        assert!(!addressable("Agentes", false), "a user tab moved into the workspace stays private");
        assert!(!addressable("agentes", true));
        assert!(!addressable("Geral", false));
    }

    #[test]
    fn payment_pages_are_recognized_by_path_or_host() {
        assert!(is_payment_page("https://shop.example.com/checkout/step-2"));
        assert!(is_payment_page("https://shop.example.com/Pagamento"));
        assert!(is_payment_page("https://pay.example.com/"));
        assert!(!is_payment_page("https://example.com/blog/how-to-pay-less"));
        assert!(!is_payment_page("https://example.com/products"));
        assert!(!is_payment_page("not a url"));
    }

    #[test]
    fn broader_payment_pages_are_recognized() {
        assert!(is_payment_page("https://loja.com.br/carrinho"));
        assert!(is_payment_page("https://loja.com.br/finalizar-compra"));
        assert!(is_payment_page("https://shop.example.com/account/billing"));
        assert!(is_payment_page("https://www.paypal.com/signin"));
        assert!(is_payment_page("https://checkout.stripe.com/c/pay/cs_1"));
        assert!(is_payment_page("https://mercadopago.com.br/"));
        assert!(!is_payment_page("https://example.com/carts-of-war"));
    }

    #[test]
    fn private_and_loopback_addresses_are_blocked_in_any_spelling() {
        for url in [
            "http://127.0.0.1/", "http://127.1/", "http://2130706433/", "http://0x7f.0.0.1/", "http://localhost:3000/",
            "http://app.localhost/", "http://192.168.0.1/", "http://10.0.0.5/admin", "http://172.16.3.4/",
            "http://172.31.255.255/", "http://169.254.169.254/latest", "http://0.0.0.0/", "http://100.64.0.1/",
            "http://[::1]/", "http://[fe80::1]/", "http://[fd12:3456::1]/", "http://[::ffff:192.168.1.1]/",
            "http://router/", "http://printer.local/", "http://nas.lan/", "https://LOCALHOST./",
        ] {
            assert!(is_blocked_url(url), "{url}");
        }
    }

    #[test]
    fn public_addresses_are_not_blocked() {
        for url in [
            "https://example.com/", "http://93.184.216.34/", "http://172.32.0.1/", "http://100.128.0.1/",
            "http://[2606:4700::1111]/", "https://sub.example.co.uk/x", "about:blank", "chrome-error://chromewebdata/",
        ] {
            assert!(!is_blocked_url(url), "{url}");
        }
    }

    #[test]
    fn detections_are_picked_by_urgency_and_skip_what_the_human_handled() {
        let codes = |l: &[&str]| l.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        assert_eq!(first_unresolved(&codes(&["captcha", "password"]), None), Some("password"));
        assert_eq!(first_unresolved(&codes(&["captcha", "password"]), Some("captcha")), Some("password"));
        assert_eq!(first_unresolved(&codes(&["captcha"]), Some("captcha")), None);
        assert_eq!(first_unresolved(&codes(&["password", "card"]), Some("password")), Some("card"));
        assert_eq!(first_unresolved(&codes(&["payment", "card"]), None), Some("payment"));
        assert_eq!(first_unresolved(&codes(&["bogus"]), None), None);
        assert_eq!(first_unresolved(&[], None), None);
    }

    #[test]
    fn iframes_from_captcha_and_payment_providers_are_recognized() {
        assert_eq!(frame_kind("https://www.google.com/recaptcha/api2/anchor"), Some("captcha"));
        assert_eq!(frame_kind("https://newassets.hcaptcha.com/captcha/v1"), Some("captcha"));
        assert_eq!(frame_kind("https://challenges.cloudflare.com/cdn-cgi/x"), Some("captcha"));
        assert_eq!(frame_kind("https://js.stripe.com/v3/elements-inner-card"), Some("frame_payment"));
        assert_eq!(frame_kind("https://www.paypal.com/smart/buttons"), Some("frame_payment"));
        assert_eq!(frame_kind("https://secure.mercadopago.com.br/f"), Some("frame_payment"));
        assert_eq!(frame_kind("https://notstripe.com/x"), None);
        assert_eq!(frame_kind("https://youtube.com/embed/x"), None);
        assert_eq!(frame_kind(""), None);
    }

    #[test]
    fn names_are_folded_for_matching() {
        assert_eq!(fold("Número do Cartão"), "numerodocartao");
        assert_eq!(fold("Contraseña"), "contrasena");
        assert_eq!(fold("card_number-2"), "cardnumber2");
    }

    #[test]
    fn detection_codes_map_to_ui_text() {
        assert_eq!(detection_reason("captcha"), Some("Captcha na página"));
        assert_eq!(detection_reason(""), None);
        assert_eq!(detection_reason("<script>"), None);
    }

    #[test]
    fn plain_inputs_are_allowed() {
        assert_eq!(refuse_type(&input("text")), None);
        assert_eq!(refuse_type(&input("")), None);
        assert_eq!(refuse_type(&input("search")), None);
    }

    #[test]
    fn password_fields_are_refused_in_any_spelling() {
        for kind in ["password", "PASSWORD", " Password "] {
            assert_eq!(refuse_type(&input(kind)), Some("refused_password_field"), "{kind}");
        }
    }

    #[test]
    fn card_fields_are_refused_by_autocomplete_name_or_id() {
        let mut f = input("text");
        f.autocomplete = "cc-number".into();
        assert_eq!(refuse_type(&f), Some("refused_card_field"));
        f.autocomplete = "section-pay billing CC-EXP".into();
        assert_eq!(refuse_type(&f), Some("refused_card_field"));
        let mut f = input("text");
        f.name = "cardNumber".into();
        assert_eq!(refuse_type(&f), Some("refused_card_field"));
        let mut f = input("tel");
        f.id = "payment-cvv".into();
        assert_eq!(refuse_type(&f), Some("refused_card_field"));
    }

    #[test]
    fn portuguese_and_spanish_card_fields_are_refused() {
        for (name, id, aria, placeholder) in [
            ("cartao", "", "", ""),
            ("", "numero_do_cartao", "", ""),
            ("", "", "Número do cartão", ""),
            ("", "", "", "Validade (MM/AA)"),
            ("cvv", "", "", ""),
            ("", "", "CVC", ""),
            ("tarjeta", "", "", ""),
            ("", "", "", "Número de tarjeta"),
            ("", "", "Código de segurança", ""),
        ] {
            let mut f = input("text");
            (f.name, f.id, f.aria_label, f.placeholder) = (name.into(), id.into(), aria.into(), placeholder.into());
            assert_eq!(refuse_type(&f), Some("refused_card_field"), "{name}|{id}|{aria}|{placeholder}");
        }
    }

    #[test]
    fn password_fields_typed_as_text_are_refused_by_autocomplete_or_name() {
        for autocomplete in ["current-password", "new-password", "one-time-code", "section-a  Current-Password"] {
            let mut f = input("text");
            f.autocomplete = autocomplete.into();
            assert_eq!(refuse_type(&f), Some("refused_password_field"), "{autocomplete}");
        }
        for (name, id, aria) in [("senha", "", ""), ("", "user_pwd", ""), ("", "", "Contraseña"), ("password", "", "")] {
            let mut f = input("text");
            (f.name, f.id, f.aria_label) = (name.into(), id.into(), aria.into());
            assert_eq!(refuse_type(&f), Some("refused_password_field"), "{name}|{id}|{aria}");
        }
    }

    #[test]
    fn unrelated_autocomplete_values_are_allowed() {
        let mut f = input("text");
        f.autocomplete = "email".into();
        f.name = "discard-note".into();
        assert_eq!(refuse_type(&f), None);
    }

    #[test]
    fn missing_or_unwritable_elements_are_refused() {
        assert_eq!(refuse_type(&ElementFacts::default()), Some("not_found"));
        let bad = ElementFacts { error: "bad_selector".into(), ..Default::default() };
        assert_eq!(refuse_type(&bad), Some("bad_selector"));
        let mut f = input("text");
        f.editable = false;
        assert_eq!(refuse_type(&f), Some("not_editable"));
    }

    #[test]
    fn facts_parse_from_the_page_json() {
        let f: ElementFacts =
            serde_json::from_str(r#"{"found":true,"tag":"input","type":"password","editable":true}"#).unwrap();
        assert_eq!(refuse_type(&f), Some("refused_password_field"));
    }

    #[test]
    fn agent_tabs_may_not_navigate_into_the_local_network() {
        for url in [
            "http://127.0.0.1/", "http://127.0.0.1./", "http://192.168.0.1/admin", "http://192.168.0.1./",
            "https://localhost:8080/", "http://[::1]/", "http://169.254.169.254/",
            "file:///C:/Windows/win.ini", "javascript:alert(1)", "data:text/html,hi",
            "blob:https://example.com/1", "godri://settings", "tandem://settings",
            "edge://settings", "chrome://settings", "ftp://example.com/", "about:srcdoc", "not a url",
        ] {
            assert!(!allows_navigation(url), "{url}");
        }
        for url in ["https://example.com/", "about:blank", "chrome-error://chromewebdata/"] {
            assert!(allows_navigation(url), "{url}");
        }
    }

    #[test]
    fn trailing_dot_ip_literals_are_blocked() {
        for url in ["http://127.0.0.1./", "http://10.0.0.1./", "http://192.168.1.1./", "http://169.254.169.254./"] {
            assert!(is_blocked_url(url), "{url}");
        }
    }

    #[cfg(not(feature = "agent-test-hooks"))]
    #[test]
    fn release_builds_ignore_the_test_loopback_environment_variable() {
        std::env::set_var("GODRI_AGENT_TEST_LOOPBACK", "1");
        let ip = is_blocked_url("http://127.0.0.1:8080/");
        let name = is_blocked_url("http://localhost:8080/");
        let v6 = is_blocked_url("http://[::1]:8080/");
        std::env::remove_var("GODRI_AGENT_TEST_LOOPBACK");
        assert!(ip && name && v6, "the env var must do nothing without the test feature");
    }

    #[cfg(feature = "agent-test-hooks")]
    #[test]
    fn test_loopback_hook_requires_the_env_and_opens_only_loopback() {
        std::env::remove_var("GODRI_AGENT_TEST_LOOPBACK");
        assert!(is_blocked_url("http://127.0.0.1:8080/"));
        assert!(is_blocked_url("http://localhost:8080/"));
        std::env::set_var("GODRI_AGENT_TEST_LOOPBACK", "1");
        let open = [
            !is_blocked_url("http://127.0.0.1:8080/"),
            !is_blocked_url("http://localhost:8080/"),
            !is_blocked_url("http://[::1]:8080/"),
            allows_navigation("http://127.0.0.1:8080/"),
            allows_navigation("http://localhost:8080/"),
            !is_blocked_ip("127.0.0.1".parse().unwrap()),
        ];
        let still_blocked = [
            is_blocked_url("http://192.168.1.1/"),
            is_blocked_url("http://10.0.0.1/"),
            is_blocked_url("http://169.254.169.254/"),
            is_blocked_url("http://example.local/"),
            is_blocked_url("http://intranet/"),
            allows_navigation("http://192.168.1.1/"),
        ];
        std::env::remove_var("GODRI_AGENT_TEST_LOOPBACK");
        assert!(open.iter().all(|v| *v), "loopback must open only with the env var: {open:?}");
        assert!(still_blocked.iter().all(|v| *v), "private and local names stay blocked: {still_blocked:?}");
    }

    #[test]
    fn navigation_verdict_enforces_task_and_approved_sites() {
        let mut task = crate::agent::guard::TaskSites::default();
        task.allow("https://app.example.com/start");
        let mut approved = std::collections::HashSet::new();
        approved.insert("example.org".to_string());

        assert_eq!(navigation_verdict("https://sub.example.com/next", &task, &approved), NavVerdict::Allow);
        assert_eq!(navigation_verdict("https://docs.example.org/guide", &task, &approved), NavVerdict::Allow);
        assert_eq!(navigation_verdict("about:blank", &task, &approved), NavVerdict::Allow);
        assert_eq!(navigation_verdict("https://other.net/leak", &task, &approved), NavVerdict::Block);
        assert_eq!(navigation_verdict("http://127.0.0.1:8080/", &task, &approved), NavVerdict::Block);
    }
}
