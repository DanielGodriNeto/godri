use super::canvas::{Align, Canvas, Rect};
use super::theme::{parse_hex, Theme};
use super::{ChromeState, HitTarget};

const PAD: f64 = 8.0;
const BTN_W: f64 = 24.0;
const RESET_W: f64 = 46.0;
const GAP: f64 = 2.0;
const CLUSTER_GAP: f64 = 10.0;
const ENGINE_W: f64 = 78.0;
const TABS_W: f64 = 64.0;
const MEM_W: f64 = 74.0;
const PROFILE_W: f64 = 104.0;

struct Layout {
    info: Rect,
    profile: Rect,
    mem: Rect,
    tabs: Rect,
    engine: Rect,
    tile: Rect,
    zoom_minus: Rect,
    zoom_reset: Rect,
    zoom_plus: Rect,
}

fn layout(rect: Rect, state: &ChromeState) -> Layout {
    let ch = (rect.h - 12.0).max(18.0);
    let cy = rect.y + (rect.h - ch) * 0.5;
    let mut x = rect.right() - PAD;

    let zoom_plus = Rect::new(x - BTN_W, cy, BTN_W, ch);
    x = zoom_plus.x - GAP;
    let zoom_reset = Rect::new(x - RESET_W, cy, RESET_W, ch);
    x = zoom_reset.x - GAP;
    let zoom_minus = Rect::new(x - BTN_W, cy, BTN_W, ch);
    x = zoom_minus.x - CLUSTER_GAP;
    let tile = Rect::new(x - BTN_W, cy, BTN_W, ch);
    x = tile.x - CLUSTER_GAP;
    let engine = Rect::new(x - ENGINE_W, cy, ENGINE_W, ch);
    x = engine.x - CLUSTER_GAP;
    let tabs = Rect::new(x - TABS_W, cy, TABS_W, ch);
    x = tabs.x - CLUSTER_GAP;
    let mem = Rect::new(x - MEM_W, cy, MEM_W, ch);
    // Keep the profile pill inside the bar even when the window is too narrow
    // for the full right cluster; it collapses to zero width before leaving.
    let left = (rect.x + PAD).min(rect.right());
    let anchor = (mem.x - CLUSTER_GAP).min(rect.right());
    let profile_x = (anchor - PROFILE_W).max(left);
    let profile_w = (anchor - profile_x).clamp(0.0, PROFILE_W);
    let profile = Rect::new(profile_x, cy, profile_w, ch);

    let info_w = (profile.x - CLUSTER_GAP - (rect.x + PAD)).max(0.0);
    let info = Rect::new(rect.x + PAD, cy, info_w, ch);
    let _ = state;
    Layout { info, profile, mem, tabs, engine, tile, zoom_minus, zoom_reset, zoom_plus }
}

/// What the profile chip shows: the profile name, or "Privada" with a lock when the active tab is private.
pub(super) fn pill_parts<'a>(private: bool, profile_name: &'a str) -> (&'a str, bool) {
    if private { ("Privada", true) } else { (profile_name, false) }
}

/// Where the memory number is drawn; `None` when the bar is hidden or too narrow to show it.
pub fn memory_rect(rect: Rect, state: &ChromeState) -> Option<Rect> {
    let mem = layout(rect, state).mem;
    (rect.h > 0.0 && mem.x >= rect.x).then_some(mem)
}

pub fn draw(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    c.fill_rect(rect, theme.chrome);
    c.fill_rect(Rect::new(rect.x, rect.y, rect.w, 1.0), theme.line_strong);

    let l = layout(rect, state);
    let small = c.fonts.small;

    // Left area: toast pill > hover URL > loading/ready status.
    if let Some(msg) = state.snap.toast.as_deref().filter(|m| !m.is_empty()) {
        let est = c.text_width(small, msg) + 24.0;
        let pill = Rect::new(l.info.x, l.info.y, est.min(l.info.w), l.info.h);
        c.round_rect(pill, 7.0, theme.bg3, Some(theme.accent));
        c.text(
            small,
            msg,
            Rect::new(pill.x + 10.0, pill.y, pill.w - 16.0, pill.h),
            theme.text,
            Align::Left,
        );
    } else if let Some(hover) = state.snap.hover.as_deref().filter(|h| !h.is_empty()) {
        c.text(small, hover, l.info, theme.text2, Align::Left);
    } else {
        let (label, color) = if state.snap.loading {
            ("Carregando...", theme.text2)
        } else {
            ("Pronto", theme.text3)
        };
        c.text(small, label, l.info, color, Align::Left);
    }

    // Active profile pill: avatar (initials + color) and name.
    if l.profile.w > 0.0 {
        c.round_rect(
            l.profile,
            (l.profile.h * 0.5).max(1.0),
            theme.bg2,
            Some(theme.line),
        );
        let avatar = Rect::new(
            l.profile.x + 4.0,
            l.profile.y + (l.profile.h - 16.0) * 0.5,
            16.0,
            16.0,
        );
        let (pill_name, pill_private) = pill_parts(state.snap.active_private, &state.profile.name);
        if pill_private {
            super::icons::draw(c, super::icons::Icon::Lock, avatar, theme.text2);
        } else {
            let color = parse_hex(&state.profile.color).unwrap_or(theme.accent);
            c.round_rect(avatar, 8.0, color, None);
            c.text(small, &state.profile.initials, avatar, theme.bg0, Align::Center);
        }
        c.text(
            small,
            pill_name,
            Rect::new(
                avatar.right() + 4.0,
                l.profile.y,
                (l.profile.right() - 4.0 - (avatar.right() + 4.0)).max(0.0),
                l.profile.h,
            ),
            theme.text2,
            Align::Left,
        );
    }

    // Right cluster: memory, tab count.
    let mem_label = format!("{} MB", state.snap.memory_mb);
    c.text(small, &mem_label, l.mem, theme.text3, Align::Right);
    let tabs_label = format!("{} abas", state.snap.tabs.len());
    c.text(small, &tabs_label, l.tabs, theme.text3, Align::Right);

    // Engine pill: colored dot + label.
    let (eng_color, dot_color) = match state.snap.engine_label {
        "Servo" => (theme.servo, theme.servo),
        "Chromium" => (theme.chromium, theme.chromium),
        _ => (theme.text2, theme.text3),
    };
    let _ = eng_color;
    c.round_rect(l.engine, 9.0, theme.bg2, Some(theme.line));
    let dot_r = 8.0;
    let dot = Rect::new(
        l.engine.x + 8.0,
        l.engine.y + (l.engine.h - dot_r) * 0.5,
        dot_r,
        dot_r,
    );
    c.round_rect(dot, 4.0, dot_color, None);
    c.text(
        small,
        state.snap.engine_label,
        Rect::new(l.engine.x + 20.0, l.engine.y, l.engine.w - 24.0, l.engine.h),
        dot_color,
        Align::Left,
    );

    // Tile toggle.
    if state.snap.tiled {
        c.round_rect(l.tile, 6.0, theme.bg3, Some(theme.accent));
    } else if state.hovered == HitTarget::TileToggle {
        c.round_rect(l.tile, 6.0, theme.bg3, None);
    }
    let tile_color = if state.snap.tiled { theme.accent } else { theme.text2 };
    super::icons::draw(c, super::icons::Icon::Tile, l.tile, tile_color);

    // Zoom controls.
    let draw_icon_btn = |r: Rect, icon: super::icons::Icon, target: HitTarget| {
        if state.hovered == target {
            c.round_rect(r, 6.0, theme.bg3, None);
        }
        let ir = Rect::new(r.x + (r.w - 16.0) * 0.5, r.y + (r.h - 16.0) * 0.5, 16.0, 16.0);
        super::icons::draw(c, icon, ir, theme.text2);
    };
    draw_icon_btn(l.zoom_minus, super::icons::Icon::Minus, HitTarget::ZoomMinus);
    if state.hovered == HitTarget::ZoomReset {
        c.round_rect(l.zoom_reset, 6.0, theme.bg3, None);
    }
    let pct = format!("{}%", state.snap.zoom_pct);
    c.text(small, &pct, l.zoom_reset, theme.text2, Align::Center);
    draw_icon_btn(l.zoom_plus, super::icons::Icon::Plus, HitTarget::ZoomPlus);
}

pub fn hit_test(rect: Rect, state: &ChromeState, theme: &Theme, x: f64, y: f64) -> HitTarget {
    let _ = theme;
    if !rect.contains(x, y) {
        return HitTarget::None;
    }
    let l = layout(rect, state);
    for (r, target) in [
        (l.zoom_plus, HitTarget::ZoomPlus),
        (l.zoom_reset, HitTarget::ZoomReset),
        (l.zoom_minus, HitTarget::ZoomMinus),
        (l.tile, HitTarget::TileToggle),
    ] {
        if r.contains(x, y) {
            return target;
        }
    }
    HitTarget::None
}

/// Clicks on the parts this file draws.
pub(super) fn on_click(state: &mut super::ChromeState, target: &super::HitTarget) -> Option<super::NativeAction> {
    use super::{NativeAction, HitTarget};
    Some(match target.clone() {
        HitTarget::ZoomMinus => NativeAction::Zoom((state.snap.zoom_pct.saturating_sub(10).max(25)) as f64 / 100.0),
        HitTarget::ZoomPlus => NativeAction::Zoom((state.snap.zoom_pct.saturating_add(10).min(500)) as f64 / 100.0),
        HitTarget::ZoomReset => NativeAction::ZoomReset,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_ui::theme::Theme;

    fn center(r: Rect) -> (f64, f64) {
        (r.x + r.w * 0.5, r.y + r.h * 0.5)
    }

    #[test]
    fn hit_test_zoom_controls() {
        let state = ChromeState::default();
        let theme = Theme::vivaldi_dark();
        let rect = Rect::new(0.0, 0.0, 800.0, theme.statusbar_h());
        let l = layout(rect, &state);

        let (x, y) = center(l.zoom_minus);
        assert_eq!(hit_test(rect, &state, &theme, x, y), HitTarget::ZoomMinus);
        let (x, y) = center(l.zoom_reset);
        assert_eq!(hit_test(rect, &state, &theme, x, y), HitTarget::ZoomReset);
        let (x, y) = center(l.zoom_plus);
        assert_eq!(hit_test(rect, &state, &theme, x, y), HitTarget::ZoomPlus);
    }

    #[test]
    fn hit_test_tile_toggle() {
        let state = ChromeState::default();
        let theme = Theme::vivaldi_dark();
        let rect = Rect::new(0.0, 0.0, 800.0, theme.statusbar_h());
        let l = layout(rect, &state);

        let (x, y) = center(l.tile);
        assert_eq!(hit_test(rect, &state, &theme, x, y), HitTarget::TileToggle);
        assert_eq!(hit_test(rect, &state, &theme, 10.0, 10.0), HitTarget::None);
        assert_eq!(hit_test(rect, &state, &theme, x, rect.bottom() + 20.0), HitTarget::None);
        // The profile pill is informational and does not steal clicks.
        let (px, py) = center(l.profile);
        assert_eq!(hit_test(rect, &state, &theme, px, py), HitTarget::None);
    }

    #[test]
    fn profile_pill_shows_named_profile_without_overlap() {
        let mut state = ChromeState::default();
        state.profile = crate::profiles::default_view(false);
        state.profile.name = "Trabalho".into();
        state.profile.initials = "T".into();
        state.profile.color = "#ef7d42".into();
        state.profile.is_default = false;
        state.profile.active = true;
        let theme = Theme::vivaldi_dark();
        let rect = Rect::new(0.0, 0.0, 800.0, theme.statusbar_h());
        let l = layout(rect, &state);
        assert_eq!(l.profile.w, PROFILE_W);
        assert!(l.profile.right() <= l.mem.x);
        assert!(l.info.w > 200.0);
    }

    #[test]
    fn profile_pill_stays_inside_very_narrow_statusbars() {
        let state = ChromeState::default();
        for width in [320.0, 240.0, 160.0, 100.0, 40.0] {
            let rect = Rect::new(0.0, 0.0, width, 32.0);
            let l = layout(rect, &state);
            assert!(l.profile.x >= rect.x, "width {width}");
            assert!(l.profile.right() <= rect.right(), "width {width}");
            assert!(l.profile.w <= PROFILE_W, "width {width}");
        }
    }

    #[test]
    fn controls_do_not_overlap() {
        let state = ChromeState::default();
        let rect = Rect::new(0.0, 0.0, 800.0, 32.0);
        let l = layout(rect, &state);
        assert!(l.mem.right() <= l.tabs.x);
        assert!(l.profile.right() <= l.mem.x);
        assert!(l.profile.x > 0.0);
        assert!(l.info.w > 0.0);
        assert!(l.tabs.right() <= l.engine.x);
        assert!(l.engine.right() <= l.tile.x);
        assert!(l.tile.right() <= l.zoom_minus.x);
        assert!(l.zoom_minus.right() <= l.zoom_reset.x);
        assert!(l.zoom_reset.right() <= l.zoom_plus.x);
        assert!(l.zoom_plus.right() <= rect.right());
    }

    #[test]
    fn pill_parts_switches_between_private_and_profile_name() {
        assert_eq!(pill_parts(true, "Trabalho"), ("Privada", true));
        assert_eq!(pill_parts(false, "Trabalho"), ("Trabalho", false));
        assert_eq!(pill_parts(false, "Padrão"), ("Padrão", false));
    }

    #[test]
    fn zoom_reset_chip_goes_to_the_default_zoom_like_ctrl_0() {
        let mut state = crate::native_ui::ChromeState::default();
        assert_eq!(on_click(&mut state, &crate::native_ui::HitTarget::ZoomReset), Some(crate::native_ui::NativeAction::ZoomReset));
    }
}
