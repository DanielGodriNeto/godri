use windows::Win32::Foundation::COLORREF;

use super::canvas::{Align, Canvas, Rect};
use super::theme::Theme;
use super::{ChromeState, HitTarget};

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

#[derive(Clone, Copy)]
struct Layout {
    back: Rect,
    forward: Rect,
    reload: Rect,
    omni: Rect,
    shield: Rect,
    site: Rect,
    engine: Rect,
    suggest: Option<Rect>,
}

thread_local! {
    static LAYOUT_CACHE: std::cell::RefCell<Option<(u64, u64, bool, usize, Layout)>> =
        std::cell::RefCell::new(None);
}

fn layout_key(rect: Rect, state: &ChromeState) -> (u64, u64) {
    let rb = rect.x.to_bits() ^ rect.y.to_bits().rotate_left(13)
        ^ rect.w.to_bits().rotate_left(27) ^ rect.h.to_bits().rotate_left(41);
    (state.layout_gen, rb)
}

fn layout(rect: Rect, state: &ChromeState, theme: &Theme) -> Layout {
    let (gen, rb) = layout_key(rect, state);
    let focused = state.omnibox.focused;
    let n = state.suggestions.len();
    if let Some(l) = LAYOUT_CACHE.with(|c| {
        c.borrow()
            .as_ref()
            .filter(|(g, r, f, len, _)| *g == gen && *r == rb && *f == focused && *len == n)
            .map(|(_, _, _, _, l)| *l)
    }) {
        return l;
    }
    let l = layout_uncached(rect, state, theme);
    LAYOUT_CACHE.with(|c| *c.borrow_mut() = Some((gen, rb, focused, n, l)));
    l
}

fn layout_uncached(rect: Rect, state: &ChromeState, _theme: &Theme) -> Layout {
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

    let suggest = if state.omnibox.focused && !state.suggestions.is_empty() && omni.w > 20.0 {
        let h = SUGG_PAD * 2.0 + state.suggestions.len() as f64 * SUGG_ITEM_H;
        Some(Rect::new(omni.x, rect.bottom() + SUGG_GAP, omni.w, h))
    } else {
        None
    };

    Layout { back, forward, reload, omni, shield, site, engine, suggest }
}

fn suggest_item_rect(dd: Rect, i: usize) -> Rect {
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

pub fn connection_badge(url: &str) -> Option<ConnectionBadge> {
    let lower = url.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "about:blank" {
        return None;
    }
    if lower.starts_with("godri://") || lower.starts_with("about:") || lower.starts_with("file://") {
        return Some(ConnectionBadge::Local);
    }
    let authority = lower
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""))
        .unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("").trim_start_matches('[');
    let host = host.split([']', ':']).next().unwrap_or("");
    if matches!(host, "localhost" | "127.0.0.1" | "::1") {
        return Some(ConnectionBadge::Local);
    }
    if lower.starts_with("https://") {
        return Some(ConnectionBadge::Https);
    }
    None
}

fn engine_color(label: &str, theme: &Theme) -> COLORREF {
    if label.eq_ignore_ascii_case("servo") {
        theme.servo
    } else if label.eq_ignore_ascii_case("chromium") {
        theme.chromium
    } else {
        theme.text2
    }
}

pub fn draw(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    let l = layout(rect, state, theme);
    c.fill_rect(rect, theme.bg0);
    // Bottom 1px hairline separator.
    c.fill_rect(Rect::new(rect.x, rect.bottom() - 1.0, rect.w, 1.0), theme.line_strong);

    // Left navigation buttons.
    let nav = [
        (l.back, super::icons::Icon::Back, HitTarget::Back, if state.snap.can_back { theme.text } else { theme.text3 }),
        (l.forward, super::icons::Icon::Forward, HitTarget::Forward, if state.snap.can_forward { theme.text } else { theme.text3 }),
        (
            l.reload,
            if state.snap.loading { super::icons::Icon::Close } else { super::icons::Icon::Reload },
            HitTarget::Reload,
            theme.text,
        ),
    ];
    for (r, icon, target, color) in nav {
        if state.hovered == target {
            c.round_rect(r, 6.0, theme.bg3, None);
        }
        super::icons::draw(c, icon, r, color);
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

        let mut text_x = l.omni.x + 10.0;
        if let Some(badge) = connection_badge(&state.snap.active_url) {
            let (label, color) = match badge {
                ConnectionBadge::Https => ("HTTPS", theme.ok),
                ConnectionBadge::Local => ("LOCAL", theme.text3),
            };
            let br = Rect::new(l.omni.x + 8.0, l.omni.y, BADGE_W, l.omni.h);
            c.text(c.fonts.small, label, br, color, Align::Left);
            text_x = br.right() + 2.0;
        }

        let focused = state.omnibox.focused;
        let shown = if focused {
            state.omnibox.text.as_str()
        } else {
            ChromeState::display_url(&state.snap.active_url)
        };
        let text_right = (l.omni.right() - 8.0).max(text_x);
        let avail = (text_right - text_x).max(0.0);
        let text_rect = Rect::new(text_x, l.omni.y, avail, l.omni.h);
        let font = c.fonts.ui;
        if focused {
            let total_w = c.text_width(font, shown);
            let cursor = state.omnibox.cursor.min(shown.len());
            let cursor_px = c.text_width(font, &shown[..cursor]);
            let mut scroll_x = state.omnibox.scroll_x.max(0.0);
            if cursor_px - scroll_x > avail - 4.0 {
                scroll_x = cursor_px - avail + 4.0;
            }
            if cursor_px - scroll_x < 0.0 {
                scroll_x = cursor_px;
            }
            scroll_x = scroll_x.clamp(0.0, (total_w - avail).max(0.0));
            c.with_clip(text_rect, || {
                if let Some((a, b)) = state.omnibox.selection() {
                    let x0 = text_x + c.text_width(font, &shown[..a]) - scroll_x;
                    let x1 = text_x + c.text_width(font, &shown[..b]) - scroll_x;
                    let sel_h = (l.omni.h - 10.0).max(0.0);
                    let sel = Rect::new(
                        x0 - 2.0,
                        l.omni.y + (l.omni.h - sel_h) / 2.0,
                        ((x1 - x0) + 4.0).max(1.0),
                        sel_h,
                    );
                    c.fill_rect(sel, theme.select_bg);
                }
                if !shown.is_empty() {
                    c.text(
                        font,
                        shown,
                        Rect::new(text_x - scroll_x, l.omni.y, total_w.max(avail) + 4.0, l.omni.h),
                        theme.text,
                        Align::Left,
                    );
                }
                if !state.omnibox.preedit.is_empty() {
                    let px = text_x + cursor_px - scroll_x;
                    c.text(
                        font,
                        &state.omnibox.preedit,
                        Rect::new(px, l.omni.y, (text_right - px).max(0.0), l.omni.h),
                        theme.text2,
                        Align::Left,
                    );
                }
                if shown.is_empty() && state.omnibox.preedit.is_empty() {
                    c.text(
                        font,
                        "Pesquisar ou digitar endereço (Ctrl+L)",
                        text_rect,
                        theme.text3,
                        Align::Left,
                    );
                }
                let caret_x = text_x + cursor_px - scroll_x;
                if caret_x >= text_x - 1.0 && caret_x <= text_right + 1.0 {
                    let ch = (l.omni.h - 14.0).max(8.0);
                    c.fill_rect(
                        Rect::new(caret_x, l.omni.y + (l.omni.h - ch) / 2.0, 1.5, ch),
                        theme.text,
                    );
                }
            });
        } else if shown.is_empty() {
            c.text(
                font,
                "Pesquisar ou digitar endereço (Ctrl+L)",
                text_rect,
                theme.text3,
                Align::Left,
            );
        } else {
            c.text(font, shown, text_rect, theme.text2, Align::Left);
        }
    }

    // Right pills.
    let blocker_active = state.blocker_mode != "off" && state.snap.blocked > 0;
    if state.hovered == HitTarget::BlockerShield {
        c.round_rect(l.shield, 6.0, theme.bg3, None);
    }
    let shield_color = if blocker_active { theme.ok } else { theme.text2 };
    super::icons::draw(c, super::icons::Icon::Shield, l.shield, shield_color);
    if state.snap.blocked > 0 && state.blocker_mode != "off" {
        let count = if state.snap.blocked > 99 {
            "99+".to_string()
        } else {
            state.snap.blocked.to_string()
        };
        let cr = Rect::new(l.shield.x, l.shield.y - 2.0, l.shield.w - 4.0, l.shield.h);
        c.text(c.fonts.small, &count, cr, theme.ok, Align::Right);
    }

    if state.hovered == HitTarget::SiteActions {
        c.round_rect(l.site, 6.0, theme.bg3, None);
    }
    super::icons::draw(c, super::icons::Icon::Settings, l.site, theme.text2);

    let engine_fill = if state.hovered == HitTarget::SwapEngine { theme.bg4 } else { theme.bg3 };
    c.round_rect(l.engine, 4.0, engine_fill, None);
    let eng_color = engine_color(state.snap.engine_label, theme);
    c.text(c.fonts.small, state.snap.engine_label, l.engine, eng_color, Align::Center);

}

/// Autocomplete dropdown is an overlay: painted after every panel and panel,
/// and hit-tested before underlying chrome.
pub fn draw_overlay(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    let l = layout(rect, state, theme);
    let Some(dd) = l.suggest else { return };
    c.round_rect(dd, 6.0, theme.bg2, Some(theme.line_strong));
    for (i, s) in state.suggestions.iter().enumerate() {
        let item = suggest_item_rect(dd, i);
        if state.hovered == HitTarget::SuggestItem(i) {
            c.round_rect(item, 4.0, theme.bg3, None);
        }
        let tr = Rect::new(item.x + 8.0, item.y, (item.w - 16.0).max(0.0), item.h);
        c.text(c.fonts.small, s, tr, theme.text2, Align::Left);
    }
}

pub fn suggest_rect(rect: Rect, state: &ChromeState, theme: &Theme) -> Option<Rect> {
    layout(rect, state, theme).suggest
}

pub fn hit_overlay(rect: Rect, state: &ChromeState, theme: &Theme, x: f64, y: f64) -> HitTarget {
    let l = layout(rect, state, theme);
    if let Some(dd) = l.suggest {
        for i in 0..state.suggestions.len() {
            if suggest_item_rect(dd, i).contains(x, y) {
                return HitTarget::SuggestItem(i);
            }
        }
    }
    HitTarget::None
}

/// Bounding rectangle dirtied by omnibox edits/hover and the suggestion overlay.
pub fn dirty_rect(rect: Rect, state: &ChromeState, theme: &Theme) -> Rect {
    let l = layout(rect, state, theme);
    let mut r = Rect::new(l.omni.x - 2.0, l.omni.y - 2.0, l.omni.w + 4.0, l.omni.h + 4.0);
    if let Some(dd) = l.suggest {
        let x0 = r.x.min(dd.x - 2.0);
        let y0 = r.y.min(dd.y - 2.0);
        let x1 = r.right().max(dd.right() + 2.0);
        let y1 = r.bottom().max(dd.bottom() + 2.0);
        r = Rect::new(x0, y0, x1 - x0, y1 - y0);
    }
    r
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
    use crate::native_ui::canvas::Rect;
    use crate::native_ui::theme::Theme;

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
        assert_eq!(connection_badge("godri://start"), Some(ConnectionBadge::Local));
        assert_eq!(connection_badge("about:blank"), None);
        assert_eq!(connection_badge("http://localhost:3000/x"), Some(ConnectionBadge::Local));
        assert_eq!(connection_badge("http://127.0.0.1:8080"), Some(ConnectionBadge::Local));
        assert_eq!(connection_badge("http://example.com"), None);
        assert_eq!(connection_badge(""), None);
    }

    #[test]
    fn engine_colors_follow_label() {
        let theme = Theme::vivaldi_dark();
        assert_eq!(engine_color("Servo", &theme), theme.servo);
        assert_eq!(engine_color("Chromium", &theme), theme.chromium);
        assert_eq!(engine_color("Nativo", &theme), theme.text2);
    }
}
