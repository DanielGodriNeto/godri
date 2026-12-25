//! Toolbar and address bar (omnibox): navigation, connection badge,
//! suggestions dropdown, blocker/site pills and engine badge.

pub mod v4;

use crate::state::{ChromeState, HitTarget};
use crate::surface::{Align, Color, Font, Rect, Surface};
use crate::theme::Theme;
use crate::icons::{self, Icon};

const PAD: f64 = 8.0;
const NAV_W: f64 = 32.0;
const BTN_H: f64 = 32.0;
const GAP: f64 = 6.0;
const OMNI_H: f64 = 30.0;
const OMNI_R: f64 = OMNI_H / 2.0;
const SHIELD_W: f64 = 32.0;
const SITE_W: f64 = 32.0;
const ENGINE_W: f64 = 72.0;
const ENGINE_H: f64 = 24.0;
const SUGG_GAP: f64 = 4.0;
const SUGG_PAD: f64 = 4.0;
const SUGG_ITEM_H: f64 = 30.0;
const BADGE_W: f64 = 46.0;

#[derive(Clone, Debug)]
pub struct Layout {
    pub back: Rect,
    pub forward: Rect,
    pub reload: Rect,
    pub omni: Rect,
    pub shield: Rect,
    pub site: Rect,
    pub engine: Rect,
    pub suggest: Option<Rect>,
}

pub fn layout(rect: Rect, state: &ChromeState, _theme: &Theme) -> Layout {
    let btn_h = BTN_H.min(rect.h);
    let btn_y = rect.y + (rect.h - btn_h) / 2.0;

    let back = Rect::new(rect.x + PAD, btn_y, NAV_W, btn_h);
    let forward = Rect::new(back.right(), btn_y, NAV_W, btn_h);
    let reload = Rect::new(forward.right(), btn_y, NAV_W, btn_h);

    let eng_h = ENGINE_H.min(rect.h);
    let eng_y = rect.y + (rect.h - eng_h) / 2.0;
    let right = rect.right() - PAD;
    let engine = Rect::new(right - ENGINE_W, eng_y, ENGINE_W, eng_h);
    let site = Rect::new(engine.x - SITE_W, btn_y, SITE_W, btn_h);
    let shield = Rect::new(site.x - SHIELD_W, btn_y, SHIELD_W, btn_h);

    let omni_h = OMNI_H.min((rect.h - 4.0).max(0.0));
    let omni_y = rect.y + (rect.h - omni_h) / 2.0;
    let omni_x = reload.right() + GAP;
    let omni_w = (shield.x - GAP - omni_x).max(0.0);
    let omni = Rect::new(omni_x, omni_y, omni_w, omni_h);

    let suggest = suggest_below(omni, rect.bottom(), state);

    Layout { back, forward, reload, omni, shield, site, engine, suggest }
}

/// Dropdown under an address bar whose strip ends at `bottom`.
pub fn suggest_below(omni: Rect, bottom: f64, state: &ChromeState) -> Option<Rect> {
    if !state.omnibox.focused || state.suggestions.is_empty() || omni.w <= 20.0 {
        return None;
    }
    let h = SUGG_PAD * 2.0 + state.suggestions.len() as f64 * SUGG_ITEM_H;
    Some(Rect::new(omni.x, bottom + SUGG_GAP, omni.w, h))
}

pub fn suggest_hit(dd: Rect, state: &ChromeState, x: f64, y: f64) -> HitTarget {
    suggest_index(dd, state.suggestions.len(), x, y).map_or(HitTarget::None, HitTarget::SuggestItem)
}

/// The row under a point of the dropdown, `dd` in the same frame as the point.
pub fn suggest_index(dd: Rect, count: usize, x: f64, y: f64) -> Option<usize> {
    (0..count).find(|&i| suggest_item_rect(dd, i).contains(x, y))
}

pub fn omnibox_rect(rect: Rect, state: &ChromeState, theme: &Theme) -> Rect {
    layout(rect, state, theme).omni
}

/// Drawable text area inside the omnibox, after the optional connection badge.
pub fn omnibox_text_rect(rect: Rect, state: &ChromeState, theme: &Theme) -> Rect {
    let omni = omnibox_rect(rect, state, theme);
    let text_x = if connection_badge(&state.snap.active_url).is_some() {
        omni.x + 8.0 + BADGE_W + 2.0
    } else {
        omni.x + 10.0
    };
    let text_right = (omni.right() - 8.0).max(text_x);
    Rect::new(text_x, omni.y, text_right - text_x, omni.h)
}

pub fn suggest_rect(rect: Rect, state: &ChromeState, theme: &Theme) -> Option<Rect> {
    layout(rect, state, theme).suggest
}

fn inflate(r: Rect, n: f64) -> Rect {
    Rect::new(r.x - n, r.y - n, r.w + n * 2.0, r.h + n * 2.0)
}

fn union(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    let right = a.right().max(b.right());
    let bottom = a.bottom().max(b.bottom());
    Rect::new(x, y, right - x, bottom - y)
}

/// Smallest rect covering the omnibox and open suggestion dropdown, each
/// inflated by 2px for anti-aliased edges/shadows.
pub fn dirty_rect(rect: Rect, state: &ChromeState, theme: &Theme) -> Rect {
    let l = layout(rect, state, theme);
    let omni = inflate(l.omni, 2.0);
    match l.suggest {
        Some(s) => union(omni, inflate(s, 2.0)),
        None => omni,
    }
}

/// The row `i` of the dropdown `dd`.
pub fn suggest_item_rect(dd: Rect, i: usize) -> Rect {
    Rect::new(
        dd.x + SUGG_PAD,
        dd.y + SUGG_PAD + i as f64 * SUGG_ITEM_H,
        (dd.w - SUGG_PAD * 2.0).max(0.0),
        SUGG_ITEM_H,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionBadge {
    Https,
    Local,
}

fn starts_ascii_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

pub fn connection_badge(url: &str) -> Option<ConnectionBadge> {
    let url = url.trim();
    if url.is_empty() || url.eq_ignore_ascii_case("about:blank") {
        return None;
    }
    if starts_ascii_ci(url, "godri://") || starts_ascii_ci(url, "about:") || starts_ascii_ci(url, "file://") {
        return Some(ConnectionBadge::Local);
    }
    let authority = url
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""))
        .unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.split(':').next().unwrap_or("")
    };
    if host.eq_ignore_ascii_case("localhost")
        || host == "127.0.0.1"
        || host == "::1"
    {
        return Some(ConnectionBadge::Local);
    }
    if starts_ascii_ci(url, "https://") {
        return Some(ConnectionBadge::Https);
    }
    None
}

fn engine_color(label: &str, theme: &Theme) -> Color {
    if label.eq_ignore_ascii_case("servo") {
        theme.servo
    } else if label.eq_ignore_ascii_case("chromium") {
        theme.chromium
    } else {
        theme.text2
    }
}

pub fn draw<S: Surface + ?Sized>(c: &S, rect: Rect, state: &ChromeState, theme: &Theme) {
    let l = layout(rect, state, theme);
    c.fill_rect(rect, theme.chrome);
    // Bottom 1px hairline separator.
    c.fill_rect(Rect::new(rect.x, rect.bottom() - 1.0, rect.w, 1.0), theme.line_strong);

    // Left navigation buttons.
    let nav = [
        (l.back, Icon::Back, HitTarget::Back, if state.snap.can_back { theme.text } else { theme.text3 }),
        (l.forward, Icon::Forward, HitTarget::Forward, if state.snap.can_forward { theme.text } else { theme.text3 }),
        (
            l.reload,
            if state.snap.loading { Icon::Close } else { Icon::Reload },
            HitTarget::Reload,
            theme.text,
        ),
    ];
    for (r, icon, target, color) in nav {
        if state.hovered == target {
            c.round_rect(r, 6.0, theme.bg3, None);
        }
        icons::draw(c, icon, r, color);
    }

    // Center omnibox pill.
    if l.omni.w > 0.0 {
        let border = if state.omnibox.focused {
            theme.accent
        } else if state.hovered == HitTarget::Omnibox {
            theme.text3
        } else {
            theme.line_strong
        };
        c.round_rect(l.omni, OMNI_R, theme.bg2, Some(border));

        if let Some(badge) = connection_badge(&state.snap.active_url) {
            let (label, color) = match badge {
                ConnectionBadge::Https => ("HTTPS", theme.ok),
                ConnectionBadge::Local => ("LOCAL", theme.text3),
            };
            let br = Rect::new(l.omni.x + 8.0, l.omni.y, BADGE_W, l.omni.h);
            c.text(Font::Small, label, br, color, Align::Left);
        }

        let text_rect = omnibox_text_rect(rect, state, theme);
        if state.omnibox.focused {
            let measure = |s: &str| c.text_width(Font::Ui, s);
            let scroll = state.omnibox.effective_scroll_x(&measure, text_rect.w);
            let shown = state.omnibox.display_text();
            c.with_clip(text_rect, || {
                if let Some((a, b)) = state.omnibox.selection() {
                    let x1 = state.omnibox.prefix_width(a, &measure);
                    let x2 = state.omnibox.prefix_width(b, &measure);
                    let sel_h = (l.omni.h - 10.0).max(0.0);
                    let sel = Rect::new(
                        text_rect.x - scroll + x1 - 1.0,
                        l.omni.y + (l.omni.h - sel_h) / 2.0,
                        (x2 - x1 + 2.0).max(0.0),
                        sel_h,
                    );
                    c.fill_rect(sel, theme.select_bg);
                }
                if shown.is_empty() {
                    c.text(Font::Ui, "Pesquisar ou digitar endereço (Ctrl+L)", text_rect, theme.text3, Align::Left);
                } else {
                    let full_w = (measure(&shown) + 24.0).max(text_rect.w);
                    let r = Rect::new(text_rect.x - scroll, text_rect.y, full_w, text_rect.h);
                    c.text(Font::Ui, &shown, r, theme.text, Align::Left);
                }
                let caret_x = text_rect.x
                    + state.omnibox.prefix_width(state.omnibox.cursor, &measure)
                    + measure(&state.omnibox.preedit)
                    - scroll;
                let caret = Rect::new(caret_x, l.omni.y + 6.0, 1.5, (l.omni.h - 12.0).max(1.0));
                c.fill_rect(caret, theme.accent);
            });
        } else {
            let shown = ChromeState::display_url(&state.snap.active_url);
            if shown.is_empty() {
                c.text(
                    Font::Ui,
                    "Pesquisar ou digitar endereço (Ctrl+L)",
                    text_rect,
                    theme.text3,
                    Align::Left,
                );
            } else {
                c.text(Font::Ui, shown, text_rect, theme.text2, Align::Left);
            }
        }
    }

    // Right pills.
    let blocker_active = state.blocker_mode != "off" && state.snap.blocked > 0;
    if state.hovered == HitTarget::BlockerShield {
        c.round_rect(l.shield, 6.0, theme.bg3, None);
    }
    let shield_color = if blocker_active { theme.ok } else { theme.text2 };
    icons::draw(c, Icon::Shield, l.shield, shield_color);
    if state.snap.blocked > 0 && state.blocker_mode != "off" {
        let count = if state.snap.blocked > 99 {
            "99+".to_string()
        } else {
            state.snap.blocked.to_string()
        };
        let cr = Rect::new(l.shield.x, l.shield.y - 2.0, l.shield.w - 4.0, l.shield.h);
        c.text(Font::Small, &count, cr, theme.text, Align::Right);
    }

    if state.hovered == HitTarget::SiteActions {
        c.round_rect(l.site, 6.0, theme.bg3, None);
    }
    icons::draw(c, Icon::Settings, l.site, theme.text2);

    let engine_fill = if state.hovered == HitTarget::SwapEngine { theme.bg4 } else { theme.bg3 };
    c.round_rect(l.engine, 4.0, engine_fill, None);
    let eng_color = engine_color(state.snap.engine_label, theme);
    c.text(Font::Small, state.snap.engine_label, l.engine, eng_color, Align::Center);
}

/// Autocomplete dropdown, drawn after page content so it floats above it.
pub fn draw_suggestions<S: Surface + ?Sized>(c: &S, rect: Rect, state: &ChromeState, theme: &Theme) {
    if let Some(dd) = layout(rect, state, theme).suggest {
        draw_suggestions_at(c, dd, state, theme);
    }
}

pub fn draw_suggestions_at<S: Surface + ?Sized>(c: &S, dd: Rect, state: &ChromeState, theme: &Theme) {
    let hot = match state.hovered {
        HitTarget::SuggestItem(i) => Some(i),
        _ => None,
    };
    paint_suggestion_list(c, dd, &state.suggestions, hot, theme);
}

/// The dropdown alone: a layer paints it from its own copy of the rows.
pub fn paint_suggestion_list<S: Surface + ?Sized>(c: &S, dd: Rect, rows: &[String], hot: Option<usize>, theme: &Theme) {
    c.round_rect(dd, 6.0, theme.bg2, Some(theme.line_strong));
    for (i, s) in rows.iter().enumerate() {
        let item = suggest_item_rect(dd, i);
        if hot == Some(i) {
            c.round_rect(item, 4.0, theme.bg3, None);
        }
        let tr = Rect::new(item.x + 8.0, item.y, (item.w - 16.0).max(0.0), item.h);
        c.text(Font::Small, s, tr, theme.text2, Align::Left);
    }
}

pub fn hit_test(rect: Rect, state: &ChromeState, theme: &Theme, x: f64, y: f64) -> HitTarget {
    let l = layout(rect, state, theme);
    if let Some(dd) = l.suggest {
        for i in 0..state.suggestions.len() {
            if suggest_item_rect(dd, i).contains(x, y) {
                return HitTarget::SuggestItem(i);
            }
        }
    }
    if !rect.contains(x, y) {
        return HitTarget::None;
    }
    if l.back.contains(x, y) {
        return HitTarget::Back;
    }
    if l.forward.contains(x, y) {
        return HitTarget::Forward;
    }
    if l.reload.contains(x, y) {
        return HitTarget::Reload;
    }
    if l.omni.w > 0.0 && l.omni.contains(x, y) {
        return HitTarget::Omnibox;
    }
    if l.shield.contains(x, y) {
        return HitTarget::BlockerShield;
    }
    if l.site.contains(x, y) {
        return HitTarget::SiteActions;
    }
    if l.engine.contains(x, y) {
        return HitTarget::SwapEngine;
    }
    HitTarget::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    fn rect() -> Rect {
        Rect::new(0.0, 42.0, 1200.0, 40.0)
    }

    #[test]
    fn nav_buttons_are_32px_and_hit() {
        let theme = Theme::vivaldi_dark();
        let state = ChromeState::default();
        let r = rect();
        let l = layout(r, &state, &theme);
        assert_eq!(l.forward.x - l.back.x, 32.0);
        assert_eq!(l.reload.x - l.forward.x, 32.0);
        let cy = l.back.y + l.back.h / 2.0;
        assert_eq!(hit_test(r, &state, &theme, l.back.x + 16.0, cy), HitTarget::Back);
        assert_eq!(hit_test(r, &state, &theme, l.forward.x + 16.0, cy), HitTarget::Forward);
        assert_eq!(hit_test(r, &state, &theme, l.reload.x + 16.0, cy), HitTarget::Reload);
    }

    #[test]
    fn disabled_back_still_hits_back() {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        state.snap.can_back = false;
        let r = rect();
        let l = layout(r, &state, &theme);
        assert_eq!(
            hit_test(r, &state, &theme, l.back.x + 5.0, l.back.y + 5.0),
            HitTarget::Back
        );
    }

    #[test]
    fn omnibox_is_centered_and_hit() {
        let theme = Theme::vivaldi_dark();
        let state = ChromeState::default();
        let r = rect();
        let l = layout(r, &state, &theme);
        assert!(l.omni.w > 300.0);
        assert!(l.omni.x > l.reload.right());
        assert!(l.omni.right() < l.shield.x);
        let cx = l.omni.x + l.omni.w / 2.0;
        let cy = l.omni.y + l.omni.h / 2.0;
        assert_eq!(hit_test(r, &state, &theme, cx, cy), HitTarget::Omnibox);
    }

    #[test]
    fn right_pills_hit() {
        let theme = Theme::vivaldi_dark();
        let state = ChromeState::default();
        let r = rect();
        let l = layout(r, &state, &theme);
        let hit = |b: Rect| hit_test(r, &state, &theme, b.x + b.w / 2.0, b.y + b.h / 2.0);
        assert_eq!(hit(l.shield), HitTarget::BlockerShield);
        assert_eq!(hit(l.site), HitTarget::SiteActions);
        assert_eq!(hit(l.engine), HitTarget::SwapEngine);
        assert_eq!(l.engine.right(), r.right() - PAD);
    }

    #[test]
    fn padding_misses() {
        let theme = Theme::vivaldi_dark();
        let state = ChromeState::default();
        let r = rect();
        assert_eq!(hit_test(r, &state, &theme, 2.0, r.y + r.h / 2.0), HitTarget::None);
        assert_eq!(hit_test(r, &state, &theme, 600.0, r.bottom() + 10.0), HitTarget::None);
    }

    #[test]
    fn suggestions_hit_items_below_rect() {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        state.omnibox.focused = true;
        state.suggestions = vec!["one".into(), "two".into(), "three".into()];
        let r = rect();
        let l = layout(r, &state, &theme);
        let dd = l.suggest.expect("dropdown visible");
        for i in 0..3 {
            let item = suggest_item_rect(dd, i);
            let x = item.x + 10.0;
            let y = item.y + item.h / 2.0;
            assert_eq!(hit_test(r, &state, &theme, x, y), HitTarget::SuggestItem(i));
        }
        // Not focused hides the dropdown.
        state.omnibox.focused = false;
        assert!(layout(r, &state, &theme).suggest.is_none());
    }

    #[test]
    fn connection_badge_classifies_urls() {
        assert_eq!(connection_badge("https://example.com"), Some(ConnectionBadge::Https));
        assert_eq!(connection_badge("HTTPS://EXAMPLE.COM"), Some(ConnectionBadge::Https));
        assert_eq!(connection_badge("godri://start"), Some(ConnectionBadge::Local));
        assert_eq!(connection_badge("about:blank"), None);
        assert_eq!(connection_badge("ABOUT:BLANK"), None);
        assert_eq!(connection_badge("http://localhost:3000/x"), Some(ConnectionBadge::Local));
        assert_eq!(connection_badge("http://127.0.0.1:8080"), Some(ConnectionBadge::Local));
        assert_eq!(connection_badge("http://[::1]:8080"), Some(ConnectionBadge::Local));
        assert_eq!(connection_badge("http://example.com"), None);
        assert_eq!(connection_badge(""), None);
    }

    #[test]
    fn exposed_rects_match_layout_and_dirty_unions() {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        let r = rect();
        let l = layout(r, &state, &theme);
        assert_eq!(omnibox_rect(r, &state, &theme), l.omni);
        assert_eq!(suggest_rect(r, &state, &theme), None);
        let d = dirty_rect(r, &state, &theme);
        assert_eq!(d, Rect::new(l.omni.x - 2.0, l.omni.y - 2.0, l.omni.w + 4.0, l.omni.h + 4.0));

        state.omnibox.focused = true;
        state.suggestions = vec!["one".into(), "two".into()];
        let dd = suggest_rect(r, &state, &theme).expect("suggest visible");
        let d = dirty_rect(r, &state, &theme);
        assert!(d.x <= l.omni.x - 2.0 && d.y <= l.omni.y - 2.0);
        assert!(d.right() >= dd.right() + 2.0);
        assert!(d.bottom() >= dd.bottom() + 2.0);
        assert_eq!(d.y, l.omni.y - 2.0);
    }

    #[test]
    fn engine_colors_follow_label() {
        let theme = Theme::vivaldi_dark();
        assert_eq!(engine_color("Servo", &theme), theme.servo);
        assert_eq!(engine_color("Chromium", &theme), theme.chromium);
        assert_eq!(engine_color("Nativo", &theme), theme.text2);
    }

    #[derive(Default)]
    struct Rec {
        fills: std::cell::RefCell<Vec<(Rect, Color)>>,
    }

    impl Surface for Rec {
        fn fill_rect(&self, r: Rect, color: Color) {
            self.fills.borrow_mut().push((r, color));
        }
        fn round_rect(&self, _r: Rect, _radius: f64, _fill: Color, _stroke: Option<Color>) {}
        fn text(&self, _font: Font, _text: &str, _r: Rect, _color: Color, _align: Align) {}
        fn line(&self, _x0: f64, _y0: f64, _x1: f64, _y1: f64, _color: Color, _width: f64) {}
        fn polyline(&self, _pts: &[(f64, f64)], _color: Color, _width: f64) {}
        fn polygon(&self, _pts: &[(f64, f64)], _fill: Option<Color>, _stroke: Option<(Color, f64)>) {}
        fn circle(&self, _cx: f64, _cy: f64, _r: f64, _fill: Option<Color>, _stroke: Option<(Color, f64)>) {}
        fn arc(&self, _rect: Rect, _sx: f64, _sy: f64, _ex: f64, _ey: f64, _color: Color, _width: f64) {}
        fn text_width(&self, _font: Font, text: &str) -> f64 {
            text.chars().count() as f64 * 10.0
        }
    }

    #[test]
    fn focused_draw_paints_real_selection_and_caret() {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        state.omnibox.focus_with("hello");
        state.omnibox.home(false);
        state.omnibox.move_right(true);
        state.omnibox.move_right(true);
        let r = rect();
        let l = layout(r, &state, &theme);
        let tr = omnibox_text_rect(r, &state, &theme);
        let rec = Rec::default();
        draw(&rec, r, &state, &theme);
        let fills = rec.fills.borrow();
        let sel = fills.iter().find(|(_, c)| *c == theme.select_bg).expect("selection rect");
        assert_eq!(sel.0.x, tr.x - 1.0);
        assert_eq!(sel.0.w, 22.0);
        let caret = fills.iter().find(|(_, c)| *c == theme.accent).expect("caret rect");
        assert_eq!(caret.0.x, tr.x + 20.0);
        assert!(caret.0.h > 0.0 && caret.0.y >= l.omni.y);
    }

    #[test]
    fn focused_draw_scrolls_long_text_to_keep_caret_visible() {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        state.omnibox.focus_with(&"abcdefghij".repeat(12));
        let r = rect();
        let tr = omnibox_text_rect(r, &state, &theme);
        let rec = Rec::default();
        draw(&rec, r, &state, &theme);
        let fills = rec.fills.borrow();
        let caret = fills.iter().find(|(_, c)| *c == theme.accent).expect("caret rect");
        assert!(caret.0.x >= tr.x - 0.01);
        assert!(caret.0.x + caret.0.w <= tr.right() + 0.01);
        assert!(state.omnibox.effective_scroll_x(&|s| s.chars().count() as f64 * 10.0, tr.w) > 0.0);
    }
}
