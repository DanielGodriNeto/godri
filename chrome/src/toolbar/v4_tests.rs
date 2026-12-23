use std::cell::RefCell;

use super::*;
use crate::contract::Security;
use crate::icons::Icon;
use crate::state::ChromeState;
use crate::surface::{Align, Color, Font, Rect, Surface};
use crate::theme::Theme;

/// Window width minus the window controls, which are outside the toolbar rect.
fn bar(window: f64) -> Rect {
    Rect::new(0.0, 0.0, window - CONTROLS_W, 40.0)
}

fn state(url: &str, security: Security) -> ChromeState {
    let mut s = ChromeState::default();
    s.snap.active_url = url.to_string();
    s.snap.engine_label = "Servo";
    s.snap.zoom_pct = 100;
    s.snap.can_back = true;
    s.snap.ui.security = security;
    s
}

fn item(l: &L, target: HitTarget) -> Option<&Item> {
    items(l).iter().find(|i| i.target == target)
}

struct Rec {
    char_w: f64,
    texts: RefCell<Vec<String>>,
    icons: RefCell<Vec<Icon>>,
    fills: RefCell<Vec<(Rect, Color)>>,
    boxes: RefCell<Vec<(String, Rect)>>,
    circles: RefCell<Vec<(f64, f64, f64)>>,
}

impl Rec {
    fn new(char_w: f64) -> Self {
        Self {
            char_w,
            texts: RefCell::new(Vec::new()),
            icons: RefCell::new(Vec::new()),
            fills: RefCell::new(Vec::new()),
            boxes: RefCell::new(Vec::new()),
            circles: RefCell::new(Vec::new()),
        }
    }
}

impl Surface for Rec {
    fn fill_rect(&self, r: Rect, color: Color) {
        self.fills.borrow_mut().push((r, color));
    }
    fn round_rect(&self, _: Rect, _: f64, _: Color, _: Option<Color>) {}
    fn text(&self, _: Font, text: &str, r: Rect, _: Color, _: Align) {
        self.boxes.borrow_mut().push((text.to_string(), r));
        self.texts.borrow_mut().push(text.to_string());
    }
    fn text_width(&self, _: Font, text: &str) -> f64 {
        text.chars().count() as f64 * self.char_w
    }
    fn line(&self, _: f64, _: f64, _: f64, _: f64, _: Color, _: f64) {}
    fn polyline(&self, _: &[(f64, f64)], _: Color, _: f64) {}
    fn polygon(&self, _: &[(f64, f64)], _: Option<Color>, _: Option<(Color, f64)>) {}
    fn circle(&self, cx: f64, cy: f64, r: f64, _: Option<Color>, _: Option<(Color, f64)>) {
        self.circles.borrow_mut().push((cx, cy, r));
    }
    fn arc(&self, _: Rect, _: f64, _: f64, _: f64, _: f64, _: Color, _: f64) {}
    fn draw_icon(&self, icon: Icon, _: Rect, _: Color) {
        self.icons.borrow_mut().push(icon);
    }
}

fn paint_with(s: &ChromeState, window: f64, char_w: f64) -> Rec {
    let theme = Theme::sumi_dark();
    let rec = Rec::new(char_w);
    // Same order the shell uses: measure with this surface, then layout, then draw.
    remember_labels(&rec, s);
    let l = layout(bar(window), s, &theme);
    draw(&rec, &l, s, &theme);
    rec
}

fn paint(s: &ChromeState, window: f64) -> Rec {
    paint_with(s, window, 7.4)
}

#[test]
fn controls_stay_inside_and_never_cross() {
    for window in [390.0, 640.0, 1000.0, 1440.0] {
        for security in [Security::Secure, Security::Insecure, Security::CertError] {
            let mut s = state("https://example.com/a", security);
            s.snap.loading = true;
            s.snap.zoom_pct = 125;
            let l = layout(bar(window), &s, &Theme::sumi_dark());
            // The omnibox contains the padlock and zoom pill, so it is checked apart.
            let outer: Vec<&Item> = items(&l)
                .iter()
                .filter(|i| !matches!(i.target, HitTarget::SiteActions | HitTarget::ZoomReset))
                .collect();
            for (n, a) in outer.iter().enumerate() {
                assert!(a.rect.x >= 0.0 && a.rect.right() <= bar(window).right(), "{window} {a:?}");
                assert!(a.rect.y >= 0.0 && a.rect.bottom() <= 40.0, "{window} {a:?}");
                for b in &outer[n + 1..] {
                    assert!(a.rect.right() <= b.rect.x || b.rect.right() <= a.rect.x, "{window} {a:?} {b:?}");
                }
            }
        }
    }
}

#[test]
fn every_control_answers_its_own_hit_test() {
    let mut s = state("http://example.com", Security::Insecure);
    s.snap.can_forward = true;
    s.snap.zoom_pct = 150;
    let l = layout(bar(1000.0), &s, &Theme::sumi_dark());
    for target in [
        HitTarget::LogoMenu,
        HitTarget::Back,
        HitTarget::Forward,
        HitTarget::Reload,
        HitTarget::SiteActions,
        HitTarget::ZoomReset,
        HitTarget::SwapEngine,
        HitTarget::BlockerShield,
    ] {
        let r = item(&l, target.clone()).unwrap_or_else(|| panic!("missing {target:?}")).rect;
        assert_eq!(hit_test(&l, r.x + r.w / 2.0, r.y + r.h / 2.0), target);
    }
}

#[test]
fn stop_is_visible_at_390_only_while_loading() {
    let mut s = state("https://example.com", Security::Secure);
    assert!(item(&layout(bar(390.0), &s, &Theme::sumi_dark()), HitTarget::Reload).is_none());
    s.snap.loading = true;
    let l = layout(bar(390.0), &s, &Theme::sumi_dark());
    let stop = item(&l, HitTarget::Reload).expect("stop button").rect;
    assert!(stop.x >= 0.0 && stop.right() <= bar(390.0).right());
    assert_eq!(item_name(&l, &s, HitTarget::Reload), "Parar");
    assert!(paint(&s, 390.0).icons.borrow().contains(&Icon::Close));
}

#[test]
fn shield_shows_the_snapshot_count() {
    for n in [0u32, 7] {
        let mut s = state("https://example.com", Security::Secure);
        s.snap.blocked = n;
        assert!(paint(&s, 1000.0).texts.borrow().contains(&n.to_string()), "{n}");
        let l = layout(bar(1000.0), &s, &Theme::sumi_dark());
        assert!(item_name(&l, &s, HitTarget::BlockerShield).contains(&n.to_string()));
    }
}

#[test]
fn loading_and_unconfirmed_pages_never_draw_a_lock() {
    let mut loading = state("https://example.com", Security::Secure);
    loading.snap.loading = true;
    let unknown = state("https://example.com", Security::Unknown);
    let secure = state("https://example.com", Security::Secure);
    for s in [loading, unknown, secure] {
        assert!(!paint(&s, 1000.0).icons.borrow().contains(&Icon::Lock));
    }
}

#[test]
fn page_security_paint_matches_policy() {
    let paint_url = |url: &str, loading: bool| {
        let sec = crate::contract::page_security(url);
        let mut s = state(url, sec);
        s.snap.loading = loading;
        paint(&s, 1000.0)
    };

    let http = paint_url("http://example.com", false);
    assert!(http.texts.borrow().iter().any(|t| t == "Não seguro"));

    let http_loading = paint_url("http://example.com", true);
    assert!(http_loading.texts.borrow().iter().any(|t| t == "Não seguro"));

    let https = paint_url("https://example.com", false);
    assert!(!https.icons.borrow().contains(&Icon::Lock));
    assert!(!https.texts.borrow().iter().any(|t| t == "Não seguro"));
    assert!(https.circles.borrow().is_empty());

    let local = paint_url("http://localhost:3000", false);
    assert!(!local.texts.borrow().iter().any(|t| t == "Não seguro"));

    let fake_local = paint_url("http://localhost.example.com", false);
    assert!(fake_local.texts.borrow().iter().any(|t| t == "Não seguro"));

    let loopback = paint_url("http://127.0.0.1:8080", false);
    assert!(!loopback.texts.borrow().iter().any(|t| t == "Não seguro"));

    let start = paint_url("godri://start", false);
    assert!(!start.texts.borrow().iter().any(|t| t == "Não seguro"));

    let loading_https = paint_url("https://example.com", true);
    assert!(!loading_https.circles.borrow().is_empty());
    assert!(!loading_https.icons.borrow().contains(&Icon::Lock));
    assert!(!loading_https.texts.borrow().iter().any(|t| t == "Não seguro"));
}

#[test]
fn insecure_and_cert_error_say_so_and_draw_the_line() {
    let theme = Theme::sumi_dark();
    for (security, label, color) in [
        (Security::Insecure, "Não seguro", theme.warn),
        (Security::CertError, "Certificado inválido", theme.danger),
    ] {
        let rec = paint(&state("http://example.com", security), 1000.0);
        assert!(rec.texts.borrow().iter().any(|t| t == label), "{label}");
        assert!(rec.fills.borrow().iter().any(|(r, c)| r.h == 2.0 && *c == color), "{label}");
        assert!(!rec.icons.borrow().contains(&Icon::Lock));
    }
}

#[test]
fn address_is_split_into_domain_and_path() {
    let s = state("https://example.com/docs/a", Security::Secure);
    let wide = paint(&s, 1000.0);
    assert!(wide.texts.borrow().iter().any(|t| t == "example.com"));
    assert!(wide.texts.borrow().iter().any(|t| t == "/docs/a"));
    assert!(!paint(&s, 640.0).texts.borrow().iter().any(|t| t == "/docs/a"));
}

#[test]
fn disabled_navigation_takes_no_click() {
    let mut s = state("https://example.com", Security::Secure);
    s.snap.can_back = false;
    let l = layout(bar(1000.0), &s, &Theme::sumi_dark());
    let back = item(&l, HitTarget::Back).expect("back").rect;
    assert_eq!(hit_test(&l, back.x + 5.0, back.y + 5.0), HitTarget::None);
}

#[test]
fn the_bold_domain_is_always_the_real_host() {
    for (url, host) in [
        ("https://banco.com@evil.example/login", "evil.example"),
        ("https://banco.com:443@a@evil.example", "evil.example"),
        ("https://evil.example?next=@banco.com", "evil.example"),
        ("https://evil.example#@banco.com", "evil.example"),
        ("data:text/html,https://banco.com", "data:text"),
    ] {
        let l = layout(bar(1000.0), &state(url, Security::Secure), &Theme::sumi_dark());
        assert_eq!(l.domain, host, "{url}");
    }
    // A long host keeps its end in sight, even with the widest security label.
    let host = "banco.com.br.conta.segura.atendimento.cliente.evil.example";
    let s = state(&format!("https://{host}/a"), Security::CertError);
    for window in [390.0, 640.0, 1000.0] {
        let l = layout(bar(window), &s, &Theme::sumi_dark());
        assert!(l.address.w >= 40.0, "{window}");
        let rec = paint(&s, window);
        let boxes = rec.boxes.borrow();
        let drawn = boxes.iter().find(|(t, _)| t == host).expect("host").1;
        let fits = drawn.w <= l.address.w + 0.01;
        assert!(fits || (drawn.right() - l.address.right()).abs() < 0.01, "{window} {drawn:?}");
        assert!(drawn.right() <= l.address.right() + 0.01, "{window} {drawn:?}");
    }
}

#[test]
fn security_label_is_whole_or_gives_way_to_the_icon() {
    let theme = Theme::sumi_dark();
    for (security, label, color) in [
        (Security::Insecure, "Não seguro", theme.warn),
        (Security::CertError, "Certificado inválido", theme.danger),
    ] {
        let s = state("http://example.com", security);

        let _ = paint_with(&s, 1000.0, 7.4);
        let narrow = layout(bar(1000.0), &s, &theme);
        let _ = paint_with(&s, 1000.0, 10.0);
        let wide = layout(bar(1000.0), &s, &theme);
        assert!(wide.padlock.w > narrow.padlock.w, "{label}: {} <= {}", wide.padlock.w, narrow.padlock.w);

        let mut saw_hidden = false;
        for char_w in [7.4, 10.0] {
            let measured = label.chars().count() as f64 * char_w;
            for window in (390..=1280).step_by(10).map(f64::from) {
                let rec = paint_with(&s, window, char_w);
                let l = layout(bar(window), &s, &theme);
                let boxes = rec.boxes.borrow();
                if let Some((_, r)) = boxes.iter().find(|(t, _)| t == label) {
                    assert!(r.w >= measured - 0.01, "{label} at {window} char_w={char_w}: {r:?}");
                    assert!(l.padlock.w >= measured + 22.0 - 0.01, "{label} at {window} char_w={char_w}");
                } else {
                    saw_hidden = true;
                    assert!(!rec.texts.borrow().iter().any(|t| t == label), "{label} at {window} char_w={char_w}");
                }
                assert!(rec.icons.borrow().contains(&Icon::Warn), "{label} at {window} char_w={char_w}");
                assert!(rec.fills.borrow().iter().any(|(r, c)| r.h == 2.0 && *c == color), "{label} at {window} char_w={char_w}");
                assert!(rec.texts.borrow().iter().any(|t| t == "example.com"), "{label} at {window} char_w={char_w}");
            }
        }
        assert!(saw_hidden, "{label}: expected at least one window where the label hides");
    }
}

#[test]
fn the_first_draw_already_shows_the_whole_label_with_a_wider_font() {
    let s = state("http://example.com", Security::Insecure);
    let rec = paint_with(&s, 1000.0, 10.0);
    assert!(rec.texts.borrow().iter().any(|t| t == "Não seguro"), "label missing on first draw: {:?}", rec.texts.borrow());
}

#[test]
fn alternating_windows_keep_their_own_measure() {
    let s = state("http://example.com", Security::Insecure);
    let theme = Theme::sumi_dark();
    for char_w in [7.4, 10.0, 7.4, 10.0] {
        let rec = Rec::new(char_w);
        remember_labels(&rec, &s);
        let l = layout(bar(1000.0), &s, &theme);
        let before = l.padlock.w;
        draw(&rec, &l, &s, &theme);
        assert!(rec.texts.borrow().iter().any(|t| t == "Não seguro"));
        let again = layout(bar(1000.0), &s, &theme);
        assert_eq!(before, again.padlock.w, "layout changed for char_w {char_w}");
    }
}

#[test]
fn touch_and_draw_share_the_padlock_of_each_window_scale() {
    let theme = Theme::sumi_dark();
    let sa = state("http://example.com", Security::Insecure);
    let sb = state("http://example.com", Security::Insecure);
    let (ra, rb) = (Rec::new(7.4), Rec::new(10.0));
    let mut widths = Vec::new();
    for (s, rec) in [(&sa, &ra), (&sb, &rb), (&sa, &ra), (&sb, &rb)] {
        remember_labels(rec, s);
        let drawn = layout(bar(1000.0), s, &theme);
        draw(rec, &drawn, s, &theme);
        let touched = layout(bar(1000.0), s, &theme);
        assert_eq!((drawn.padlock.x, drawn.padlock.w), (touched.padlock.x, touched.padlock.w));
        widths.push(drawn.padlock.w);
    }
    assert_ne!(widths[0], widths[1], "windows with other scales must not share a measure");
    assert_eq!(widths[0], widths[2]);
    assert_eq!(widths[1], widths[3]);
    assert!(ra.texts.borrow().iter().any(|t| t == "Não seguro"));
}
