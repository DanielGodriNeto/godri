//! UI v4 toolbar: the 40 px strip with navigation, address bar, engine badge
//! and shield. The window controls sit outside `rect`; the brand slot is only
//! reserved and hit-tested, because the koi is painted by the host.

use std::borrow::Cow;
use std::cell::RefCell;

use crate::contract::{self, Item, ItemFlags, Role, Security};
use crate::icons::Icon;
use crate::state::{ChromeState, HitTarget};
use crate::surface::{Align, Color, Font, Rect, Surface};
use crate::theme::Theme;

/// Width of the minimize, maximize and close buttons: window width = strip width + this.
pub const CONTROLS_W: f64 = 114.0;

const BTN: f64 = 30.0;
const RADIUS: f64 = 4.0;
const OMNI_MAX: f64 = 760.0;
const GAP: f64 = 6.0;
const INSECURE: &str = "Não seguro";
const CERT_ERROR: &str = "Certificado inválido";
/// Fallback widths of the security labels in `Font::Small` before the first measurement.
pub const INSECURE_LABEL_W: f64 = 70.0;
pub const CERT_ERROR_LABEL_W: f64 = 114.0;
/// Icon, its gap and a 2 px margin around the label.
const LABEL_PAD: f64 = 24.0;
const PROBE: &str = "0123456789 Aa";
const PLACEHOLDER: &str = "Buscar, digitar endereço ou ? para perguntar";

#[derive(Clone, Copy)]
struct LabelCache {
    probe: u64,
    insecure: f64,
    cert: f64,
}

thread_local! {
    static LABEL_CACHE: RefCell<Option<LabelCache>> = const { RefCell::new(None) };
}

/// Measures the security labels with the real font of `c`. Call it with the same
/// surface, before `layout`, so the frame's rectangles use the current widths.
/// The cache is one thread-local entry keyed by the probe width: a surface with another
/// scale changes the probe and the next call measures again. `layout` has no surface,
/// so two windows on one thread are only correct when each one calls this before its layout.
pub fn measure_labels<S: Surface + ?Sized>(c: &S) {
    let probe = c.text_width(Font::Small, PROBE).to_bits();
    LABEL_CACHE.with(|cache| {
        if cache.borrow().is_some_and(|e| e.probe == probe) {
            return;
        }
        let insecure = c.text_width(Font::Small, INSECURE);
        let cert = c.text_width(Font::Small, CERT_ERROR);
        *cache.borrow_mut() = Some(LabelCache { probe, insecure, cert });
    });
}

/// What the address bar shows on its left side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Site {
    Start,
    /// Loading page: an empty circle, never a lock.
    Pending,
    Neutral,
    Insecure,
    CertError,
}

#[derive(Clone, Debug)]
pub struct L {
    /// Width of the security label, as measured when the layout was built.
    label_w: f64,
    strip: Rect,
    omni: Rect,
    padlock: Rect,
    address: Rect,
    site: Site,
    domain: String,
    path: String,
    engine: String,
    blocked: String,
    zoom: String,
    items: Vec<Item>,
}

fn site_of(state: &ChromeState, url: &str) -> Site {
    if url.is_empty() {
        return Site::Start;
    }
    match state.snap.ui.security {
        Security::Insecure => Site::Insecure,
        Security::CertError => Site::CertError,
        Security::Unknown | Security::Secure if state.snap.loading => Site::Pending,
        Security::Unknown | Security::Secure => Site::Neutral,
    }
}

fn button(items: &mut Vec<Item>, target: HitTarget, rect: Rect, enabled: bool) {
    let flags = ItemFlags { enabled, focusable: enabled, ..ItemFlags::default() };
    items.push(Item { target, rect, role: Role::Button, flags });
}

/// Real host (never the userinfo before `@`) and what follows it.
fn split_url(url: &str) -> (&str, &str) {
    let scheme = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    let split = url.split_once("://").filter(|(s, _)| scheme(s));
    let bare = split.map_or(url, |(_, rest)| rest);
    let (authority, path) = bare.split_at(bare.find(['/', '?', '#']).unwrap_or(bare.len()));
    (authority.rsplit_once('@').map_or(authority, |(_, host)| host), path)
}

pub fn layout(rect: Rect, state: &ChromeState, _theme: &Theme) -> L {
    let window = rect.w + CONTROLS_W;
    let (xs, narrow) = (window < 640.0, window < 900.0);
    let snap = &state.snap;
    let y = rect.y + (rect.h - BTN) / 2.0;
    let mut items = Vec::with_capacity(9);

    let brand = Rect::new(rect.x + 8.0, rect.y + (rect.h - 32.0) / 2.0, 32.0, 32.0);
    button(&mut items, HitTarget::LogoMenu, brand, true);

    let mut x = brand.right() + GAP;
    let mut nav = |items: &mut Vec<Item>, target, enabled| {
        button(items, target, Rect::new(x, y, BTN, BTN), enabled);
        x += BTN + 2.0;
    };
    nav(&mut items, HitTarget::Back, snap.can_back);
    if !narrow {
        nav(&mut items, HitTarget::Forward, snap.can_forward);
    }
    if !xs || snap.loading {
        nav(&mut items, HitTarget::Reload, true);
    }

    let mut right = rect.right() - GAP;
    let mut shield = None;
    if !narrow {
        right -= BTN;
        shield = Some(Rect::new(right, y, BTN, BTN));
        right -= GAP;
    }
    let engine = snap.engine_label.to_uppercase();
    let mut badge = None;
    if !xs && !engine.is_empty() {
        let w = engine.chars().count() as f64 * 7.0 + 14.0;
        right -= w;
        badge = Some(Rect::new(right, rect.y + (rect.h - 22.0) / 2.0, w, 22.0));
        right -= GAP;
    }

    // `x` already holds the 2 px nav gap; the mockup adds 6 px gap and 4 px margin.
    let omni_x = x - 2.0 + GAP + 4.0;
    let omni = Rect::new(omni_x, y, (right - omni_x).clamp(0.0, OMNI_MAX), BTN);
    button(&mut items, HitTarget::Omnibox, omni, true);
    if let Some(item) = items.last_mut() {
        item.role = Role::TextInput;
    }

    let url = ChromeState::display_url(&snap.active_url);
    let site = site_of(state, url);
    let (insecure_w, cert_w) = LABEL_CACHE.with(|cache| {
        cache
            .borrow()
            .map_or((INSECURE_LABEL_W, CERT_ERROR_LABEL_W), |e| (e.insecure, e.cert))
    });
    let mut block = match site {
        Site::Insecure => insecure_w + LABEL_PAD,
        Site::CertError => cert_w + LABEL_PAD,
        _ => 28.0,
    };
    // The label gives way before the domain does: icon and line still warn.
    if omni.w - block - 13.0 < 40.0 {
        block = 28.0;
    }
    let pad_h = if block > 28.0 { 22.0 } else { 28.0 };
    let padlock = Rect::new(
        omni.x + 1.0,
        omni.y + (omni.h - pad_h) / 2.0,
        f64::min(block, (omni.w - 2.0).max(0.0)),
        pad_h,
    );
    if site != Site::Start {
        button(&mut items, HitTarget::SiteActions, padlock, true);
    }

    let mut text_right = omni.right() - 8.0;
    let mut zoom = String::new();
    if snap.zoom_pct != 0 && snap.zoom_pct != 100 && omni.right() - padlock.right() >= 50.0 {
        let pill = Rect::new(omni.right() - 46.0, omni.y + 5.0, 44.0, 20.0);
        button(&mut items, HitTarget::ZoomReset, pill, true);
        zoom = format!("{}%", snap.zoom_pct);
        text_right = pill.x - 4.0;
    }
    let text_x = padlock.right() + 4.0;
    let address = Rect::new(text_x, omni.y, (text_right - text_x).max(0.0), omni.h);

    if let Some(r) = badge {
        button(&mut items, HitTarget::SwapEngine, r, true);
    }
    if let Some(r) = shield {
        button(&mut items, HitTarget::BlockerShield, r, true);
    }

    let (domain, path) = split_url(url);
    let path = if narrow || path == "/" { "" } else { path };

    L {
        label_w: match site {
            Site::Insecure => insecure_w,
            Site::CertError => cert_w,
            _ => 0.0,
        },
        strip: rect,
        omni,
        padlock,
        address,
        site,
        domain: domain.to_string(),
        path: path.to_string(),
        engine,
        blocked: snap.blocked.to_string(),
        zoom,
        items,
    }
}

/// The address field and the text area inside it.
pub fn omni_rects(l: &L) -> (Rect, Rect) {
    (l.omni, l.address)
}

pub fn items(l: &L) -> &[Item] {
    &l.items
}

pub fn hit_test(l: &L, x: f64, y: f64) -> HitTarget {
    contract::hit(&l.items, x, y)
}

pub fn item_name<'a>(l: &'a L, state: &'a ChromeState, target: HitTarget) -> Cow<'a, str> {
    Cow::Borrowed(match target {
        HitTarget::LogoMenu => "Menu do Godri",
        HitTarget::Back => "Voltar",
        HitTarget::Forward => "Avançar",
        HitTarget::Reload if state.snap.loading => "Parar",
        HitTarget::Reload => "Recarregar",
        HitTarget::Omnibox => "Endereço",
        HitTarget::SiteActions => match l.site {
            Site::Insecure => INSECURE,
            Site::CertError => CERT_ERROR,
            Site::Neutral | Site::Pending | Site::Start => "Informações do site",
        },
        HitTarget::ZoomReset => return Cow::Owned(format!("Zoom {}, redefinir", l.zoom)),
        HitTarget::SwapEngine => return Cow::Owned(format!("Motor {}, trocar", state.snap.engine_label)),
        HitTarget::BlockerShield => {
            return Cow::Owned(format!("Bloqueador: {} bloqueados", l.blocked))
        }
        _ => "",
    })
}

fn icon_in<S: Surface + ?Sized>(c: &S, icon: Icon, r: Rect, size: f64, color: Color) {
    let inner = Rect::new(r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0, size, size);
    c.draw_icon(icon, inner, color);
}

pub fn draw<S: Surface + ?Sized>(c: &S, l: &L, state: &ChromeState, theme: &Theme) {
    measure_labels(c);
    c.fill_rect(l.strip, theme.chrome);
    c.fill_rect(Rect::new(l.strip.x, l.strip.bottom() - 1.0, l.strip.w, 1.0), theme.line);

    let border = if state.omnibox.focused { theme.accent } else { theme.line };
    c.round_rect(l.omni, 6.0, theme.bg3, Some(border));

    for item in &l.items {
        let r = item.rect;
        let enabled = item.flags.enabled;
        let hovered = enabled && state.hovered == item.target;
        if hovered && item.target != HitTarget::Omnibox {
            c.round_rect(r, RADIUS, theme.bg4, None);
        }
        let ink = if !enabled {
            theme.text3
        } else if hovered {
            theme.text
        } else {
            theme.text2
        };
        match item.target {
            HitTarget::Back => icon_in(c, Icon::Back, r, 16.0, ink),
            HitTarget::Forward => icon_in(c, Icon::Forward, r, 16.0, ink),
            HitTarget::Reload => {
                let icon = if state.snap.loading { Icon::Close } else { Icon::Reload };
                icon_in(c, icon, r, 16.0, ink);
            }
            HitTarget::ZoomReset => {
                c.round_rect(r, 10.0, theme.bg0, Some(theme.line));
                c.text(Font::Small, &l.zoom, r, ink, Align::Center);
            }
            HitTarget::SwapEngine => {
                let color = if l.engine == "SERVO" { theme.accent } else { theme.line };
                c.round_rect(r, 3.0, if hovered { theme.bg4 } else { theme.chrome }, Some(color));
                c.text(Font::Small, &l.engine, r, theme.text, Align::Center);
            }
            HitTarget::BlockerShield => {
                icon_in(c, Icon::Shield, r, 16.0, ink);
                let count = Rect::new(r.x + 8.0, r.bottom() - 12.0, r.w - 8.0, 12.0);
                c.text(Font::Small, &l.blocked, count, theme.text2, Align::Right);
            }
            _ => {}
        }
    }

    draw_site(c, l, theme);
    draw_address(c, l, state, theme);
}

fn draw_site<S: Surface + ?Sized>(c: &S, l: &L, theme: &Theme) {
    let r = l.padlock;
    let (label, color) = match l.site {
        Site::Start => return icon_in(c, Icon::Search, r, 14.0, theme.text3),
        Site::Neutral => return,
        Site::Pending => {
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            return c.circle(cx, cy, 5.0, None, Some((theme.text3, 1.5)));
        }
        Site::Insecure => (INSECURE, theme.warn),
        Site::CertError => (CERT_ERROR, theme.danger),
    };
    icon_in(c, Icon::Warn, Rect::new(r.x + 4.0, r.y, 12.0, r.h), 12.0, color);
    let line = Rect::new(l.omni.x + 4.0, l.omni.bottom() - 2.0, (l.omni.w - 8.0).max(0.0), 2.0);
    c.fill_rect(line, color);
    if r.w - 22.0 < l.label_w {
        return;
    }
    let text = Rect::new(r.x + 20.0, r.y, (r.w - 22.0).max(0.0), r.h);
    c.text(Font::Small, label, text, color, Align::Left);
}

fn draw_address<S: Surface + ?Sized>(c: &S, l: &L, state: &ChromeState, theme: &Theme) {
    let area = l.address;
    let input = &state.omnibox;
    c.with_clip(area, || {
        if !input.focused {
            if l.domain.is_empty() {
                c.text(Font::Ui, PLACEHOLDER, area, theme.text3, Align::Left);
                return;
            }
            let skip = c.text_width(Font::Bold, &l.domain);
            // A long host loses its start, never its end: that is the real site.
            let host = if skip > area.w { Rect::new(area.right() - skip, area.y, skip, area.h) } else { area };
            c.text(Font::Bold, &l.domain, host, theme.text, Align::Left);
            if !l.path.is_empty() && skip < area.w {
                let rest = Rect::new(area.x + skip, area.y, (area.w - skip).max(0.0), area.h);
                c.text(Font::Ui, &l.path, rest, theme.text2, Align::Left);
            }
            return;
        }
        let measure = |s: &str| c.text_width(Font::Ui, s);
        let scroll = input.effective_scroll_x(&measure, area.w);
        let origin = area.x - scroll;
        if let Some((a, b)) = input.selection() {
            let from = input.prefix_width(a, &measure);
            let to = input.prefix_width(b, &measure);
            c.fill_rect(Rect::new(origin + from, area.y + 5.0, to - from, area.h - 10.0), theme.select_bg);
        }
        let composed;
        let shown = if input.preedit.is_empty() {
            input.text.as_str()
        } else {
            composed = input.display_text();
            composed.as_str()
        };
        if shown.is_empty() {
            c.text(Font::Ui, PLACEHOLDER, area, theme.text3, Align::Left);
        } else {
            let full = (measure(shown) + 24.0).max(area.w);
            c.text(Font::Ui, shown, Rect::new(origin, area.y, full, area.h), theme.text, Align::Left);
        }
        let caret = origin + input.prefix_width(input.cursor, &measure) + measure(&input.preedit);
        c.fill_rect(Rect::new(caret, area.y + 6.0, 1.5, area.h - 12.0), theme.accent);
    });
}

#[cfg(test)]
#[path = "v4_tests.rs"]
mod tests;
