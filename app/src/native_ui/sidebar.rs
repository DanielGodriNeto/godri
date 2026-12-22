//! Left icon rail and the side panel it opens (Favoritos, Histórico, etc.).

use super::canvas::{Align, Canvas, Rect, RectExt};
use super::theme::Theme;
use super::{ChromeState, HitTarget, PanelKind};

const PANEL_W: f64 = 300.0;
const RAIL_BTN: f64 = 32.0;
const RAIL_GAP: f64 = 4.0;
const RAIL_PAD: f64 = 4.0;
const HEADER_H: f64 = 38.0;
const LIST_PAD_TOP: f64 = 6.0;
const LIST_PAD_BOTTOM: f64 = 4.0;
pub const ROW_H: f64 = 42.0;
const ROW_PAD_X: f64 = 8.0;
const CLOSE_SIZE: f64 = 28.0;

pub fn panel_width(state: &ChromeState) -> f64 {
    if state.active_panel.is_some() { PANEL_W } else { 0.0 }
}

pub fn panel_item_url(state: &ChromeState, idx: usize) -> Option<String> {
    let list = match state.active_panel? {
        PanelKind::Bookmarks => &state.snap.bookmarks,
        PanelKind::History => &state.snap.history,
        PanelKind::Notes => &state.snap.notes,
        PanelKind::Reading => &state.snap.reading,
        _ => return None,
    };
    list.get(idx).map(|(_, url)| url.clone()).filter(|u| !u.is_empty())
}

fn top_kinds() -> impl Iterator<Item = PanelKind> {
    PanelKind::ALL.iter().copied().filter(|k| *k != PanelKind::Settings)
}

fn rail_button_rect(rect: Rect, theme: &Theme, slot: usize) -> Rect {
    let size = RAIL_BTN;
    let x = rect.x + (theme.rail_w() - size) / 2.0;
    let y = rect.y + RAIL_PAD + slot as f64 * (size + RAIL_GAP);
    Rect::new(x, y, size, size)
}

fn settings_button_rect(rect: Rect, theme: &Theme) -> Rect {
    let size = RAIL_BTN;
    let x = rect.x + (theme.rail_w() - size) / 2.0;
    let y = rect.y + rect.h - RAIL_PAD - size;
    Rect::new(x, y, size, size)
}

fn rail_buttons(rect: Rect, theme: &Theme) -> Vec<(Rect, PanelKind)> {
    let mut out = Vec::with_capacity(PanelKind::ALL.len());
    for (i, kind) in top_kinds().enumerate() {
        out.push((rail_button_rect(rect, theme, i), kind));
    }
    out.push((settings_button_rect(rect, theme), PanelKind::Settings));
    out
}

fn panel_rect(rect: Rect, state: &ChromeState, theme: &Theme) -> Option<Rect> {
    state.active_panel?;
    let x = rect.x + theme.rail_w();
    Some(Rect::new(x, rect.y, PANEL_W, rect.h))
}

fn close_rect(panel: Rect) -> Rect {
    let x = panel.right() - 10.0 - CLOSE_SIZE;
    let y = panel.y + (HEADER_H - CLOSE_SIZE) / 2.0;
    Rect::new(x, y, CLOSE_SIZE, CLOSE_SIZE)
}

fn list_top(panel: Rect) -> f64 {
    panel.y + HEADER_H + LIST_PAD_TOP
}

fn row_rect(panel: Rect, index: usize, scroll: f64) -> Rect {
    let y = list_top(panel) + index as f64 * ROW_H - scroll;
    Rect::new(panel.x + ROW_PAD_X, y, panel.w - ROW_PAD_X * 2.0, ROW_H - 2.0)
}

fn list_body(panel: Rect) -> Rect {
    let top = list_top(panel);
    let bottom = (panel.bottom() - LIST_PAD_BOTTOM).max(top);
    Rect::new(panel.x, top, panel.w, bottom - top)
}

/// Row rect is returned when any part intersects the list body (including
/// partially visible rows at the top/bottom edge); drawing is clipped by `list_body`.
fn visible_row_rect(panel: Rect, index: usize, scroll: f64) -> Option<Rect> {
    let body = list_body(panel);
    let r = row_rect(panel, index, scroll);
    r.intersect(body).map(|_| r)
}

/// Recomputes the active panel's scrollable range from its rows and viewport.
pub fn update_scroll_bounds(state: &mut ChromeState, side: Rect, theme: &Theme) {
    let Some(kind) = state.active_panel else {
        state.panel_scroll.set_bounds(0.0, 1.0);
        return;
    };
    let Some(panel) = panel_rect(side, state, theme) else { return };
    if kind == PanelKind::Settings {
        let body = Rect::new(panel.x, panel.y + HEADER_H + 1.0, panel.w, (panel.h - HEADER_H - 1.0).max(0.0));
        let content = super::settings::content_height(state, theme, body);
        state.panel_scroll.set_bounds(content, body.h);
        return;
    }
    let rows = panel_rows(state, kind).len() as f64;
    let content = rows * ROW_H + LIST_PAD_TOP + LIST_PAD_BOTTOM;
    let viewport = (panel.h - HEADER_H).max(0.0);
    state.panel_scroll.set_bounds(content, viewport);
}

fn scroll_offset(state: &ChromeState) -> f64 {
    state.panel_scroll.offset.max(0.0)
}

fn empty_message(kind: PanelKind) -> Option<&'static str> {
    match kind {
        PanelKind::Bookmarks => Some("Nenhum favorito ainda"),
        PanelKind::History => Some("Nenhum histórico ainda"),
        PanelKind::Downloads => Some("Nenhum download nesta sessão"),
        PanelKind::Notes => Some("Nenhuma nota ainda"),
        PanelKind::Reading => Some("Nenhum item de leitura ainda"),
        PanelKind::Feeds => Some("Nenhum feed assinado ainda"),
        PanelKind::Ai => Some("Nenhuma conversa ainda"),
        _ => None,
    }
}

fn live_list<'a>(state: &'a ChromeState, kind: PanelKind) -> Option<&'a [(String, String)]> {
    match kind {
        PanelKind::Bookmarks => Some(&state.snap.bookmarks),
        PanelKind::History => Some(&state.snap.history),
        PanelKind::Downloads => Some(&state.snap.downloads),
        PanelKind::Notes => Some(&state.snap.notes),
        PanelKind::Reading => Some(&state.snap.reading),
        PanelKind::Feeds => Some(&state.snap.feeds),
        PanelKind::Ai => Some(&state.snap.ai),
        _ => None,
    }
}

fn static_rows(kind: PanelKind) -> &'static [(&'static str, &'static str)] {
    match kind {
        PanelKind::Settings => &[
            ("Aparência", "Tema, densidade e cor de destaque"),
            ("Privacidade", "Bloqueador, cookies e dados"),
            ("Idioma e região", "Português (Brasil)"),
        ],
        _ => &[],
    }
}

fn panel_rows(state: &ChromeState, kind: PanelKind) -> Vec<(&str, &str)> {
    if let Some(list) = live_list(state, kind) {
        return list.iter().map(|(t, s)| (t.as_str(), s.as_str())).collect();
    }
    static_rows(kind).iter().map(|&(t, s)| (t, s)).collect()
}

pub fn draw(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    draw_rail(c, rect, state, theme);
    draw_panel(c, rect, state, theme);
}

/// Icon rail at the left edge of `rect`.
pub fn draw_rail(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    let rail = Rect::new(rect.x, rect.y, theme.rail_w(), rect.h);
    c.fill_rect(rail, theme.bg2);

    for (r, kind) in rail_buttons(rect, theme) {
        let active = state.active_panel == Some(kind);
        if active {
            c.round_rect(r, 6.0, theme.bg3, None);
            c.fill_rect(Rect::new(rect.x, r.y + 6.0, 3.0, r.h - 12.0), theme.accent);
        }
        let color = if active { theme.text } else { theme.text2 };
        super::icons::draw(c, super::icons::Icon::from_panel(kind), r, color);
    }
    c.fill_rect(Rect::new(rect.x + theme.rail_w() - 1.0, rect.y, 1.0, rect.h), theme.line_strong);
}

/// Open panel, one rail width right of `rect.x`.
pub fn draw_panel(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    let Some(panel) = panel_rect(rect, state, theme) else {
        return;
    };
    let Some(kind) = state.active_panel else {
        return;
    };
    c.fill_rect(panel, theme.bg1);
    c.fill_rect(Rect::new(panel.right() - 1.0, panel.y, 1.0, panel.h), theme.line_strong);

    let title_r = Rect::new(panel.x + 12.0, panel.y, panel.w - 12.0 - CLOSE_SIZE - 20.0, HEADER_H);
    c.text(c.fonts.bold, kind.label(), title_r, theme.text, Align::Left);

    let close = close_rect(panel);
    if state.hovered == HitTarget::PanelClose {
        c.round_rect(close, 5.0, theme.bg3, None);
    }
    super::icons::draw(c, super::icons::Icon::Close, close, theme.text2);
    c.fill_rect(Rect::new(panel.x, panel.y + HEADER_H, panel.w, 1.0), theme.line);

    if kind == PanelKind::Settings {
        let body = Rect::new(panel.x, panel.y + HEADER_H + 1.0, panel.w, (panel.h - HEADER_H - 1.0).max(0.0));
        c.with_clip(body, || super::settings::draw_panel(c, body, state, theme));
        return;
    }

    let scroll = scroll_offset(state);
    let rows = panel_rows(state, kind);
    if rows.is_empty() {
        if let Some(msg) = empty_message(kind) {
            let body = Rect::new(panel.x, list_top(panel), panel.w, (panel.bottom() - list_top(panel)).max(0.0));
            let msg_r = Rect::new(body.x + 16.0, body.y, body.w - 32.0, 60.0);
            c.text(c.fonts.small, msg, msg_r, theme.text3, Align::Center);
        }
        return;
    }
    let body = list_body(panel);
    c.with_clip(body, || {
        for (i, (title, sub)) in rows.iter().enumerate() {
            let Some(r) = visible_row_rect(panel, i, scroll) else {
                continue;
            };
            if state.hovered == HitTarget::PanelItem(i) {
                c.round_rect(r, 6.0, theme.bg3, None);
            }
            let title_r = Rect::new(r.x + 12.0, r.y + 4.0, r.w - 24.0, 18.0);
            let sub_r = Rect::new(r.x + 12.0, r.y + 21.0, r.w - 24.0, 16.0);
            c.text(c.fonts.ui, title, title_r, theme.text, Align::Left);
            c.text(c.fonts.small, sub, sub_r, theme.text3, Align::Left);
        }
    });
}

pub fn hit_test(rect: Rect, state: &ChromeState, theme: &Theme, x: f64, y: f64) -> HitTarget {
    if !rect.contains(x, y) {
        return HitTarget::None;
    }
    if x < rect.x + theme.rail_w() {
        for (r, kind) in rail_buttons(rect, theme) {
            if r.contains(x, y) {
                return HitTarget::RailToggle(kind);
            }
        }
        return HitTarget::None;
    }
    let Some(panel) = panel_rect(rect, state, theme) else {
        return HitTarget::None;
    };
    if !panel.contains(x, y) {
        return HitTarget::None;
    }
    let Some(kind) = state.active_panel else {
        return HitTarget::None;
    };
    if close_rect(panel).contains(x, y) {
        return HitTarget::PanelClose;
    }
    if kind == PanelKind::Settings {
        let body = Rect::new(panel.x, panel.y + HEADER_H + 1.0, panel.w, (panel.h - HEADER_H - 1.0).max(0.0));
        return super::settings::hit_test(body, state, theme, x, y);
    }
    let scroll = scroll_offset(state);
    let rows = panel_rows(state, kind);
    let body = list_body(panel);
    if !body.contains(x, y) {
        return HitTarget::None;
    }
    for i in 0..rows.len() {
        if let Some(r) = visible_row_rect(panel, i, scroll) {
            if r.contains(x, y) {
                return HitTarget::PanelItem(i);
            }
        }
    }
    HitTarget::None
}

/// Clicks on the parts this file draws.
pub(super) fn on_click(state: &mut super::ChromeState, target: &super::HitTarget) -> Option<super::NativeAction> {
    use super::{NativeAction, HitTarget};
    Some(match target.clone() {
        HitTarget::RailToggle(kind) => {
            state.active_panel = if state.active_panel == Some(kind) { None } else { Some(kind) };
            state.panel_scroll = super::ScrollState::default();
            state.open_menu = None;
            NativeAction::LayoutChanged
        }
        HitTarget::PanelClose => {
            state.active_panel = None;
            state.panel_scroll = super::ScrollState::default();
            NativeAction::LayoutChanged
        }
        HitTarget::PanelItem(idx) if state.active_panel != Some(super::PanelKind::Settings) => {
            match panel_item_url(state, idx) {
                Some(url) => NativeAction::OpenPanelUrl(url),
                None => NativeAction::Redraw,
            }
        }
        _ => return None,
    })
}

/// Scrolls the open panel with the keyboard. `None` when nothing moved.
pub(super) fn on_key(state: &mut super::ChromeState, key: &winit::keyboard::Key) -> Option<super::NativeAction> {
    use winit::keyboard::{Key, NamedKey};
    state.active_panel?;
    let before = state.panel_scroll.offset;
    let delta = match key {
        Key::Named(NamedKey::ArrowUp) => -ROW_H,
        Key::Named(NamedKey::ArrowDown) => ROW_H,
        Key::Named(NamedKey::PageUp) => -ROW_H * 6.0,
        Key::Named(NamedKey::PageDown) => ROW_H * 6.0,
        Key::Named(NamedKey::Home) => -before,
        Key::Named(NamedKey::End) => state.panel_scroll.max_scroll,
        _ => return None,
    };
    state.panel_scroll.scroll_by(delta);
    ((state.panel_scroll.offset - before).abs() > 0.001).then_some(super::NativeAction::Redraw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn populate(state: &mut ChromeState) {
        state.snap.bookmarks = vec![
            ("Favorito A".into(), "https://a.example".into()),
            ("Favorito B".into(), "https://b.example".into()),
        ];
        state.snap.history = vec![
            ("Histórico A".into(), "https://h1.example".into()),
            ("Histórico B".into(), "https://h2.example".into()),
        ];
        state.snap.downloads = vec![
            ("arquivo-a.pdf".into(), "Completed".into()),
            ("arquivo-b.zip".into(), "InProgress".into()),
        ];
        state.snap.notes = vec![
            ("Nota A".into(), "https://n1.example".into()),
            ("Nota B".into(), String::new()),
        ];
        state.snap.reading = vec![
            ("Leitura A".into(), "https://r1.example".into()),
            ("Leitura B".into(), "https://r2.example".into()),
        ];
        state.snap.feeds = vec![
            ("Feed A".into(), "https://f1.example/feed".into()),
            ("Feed B".into(), "https://f2.example/feed".into()),
        ];
        state.snap.ai = vec![
            ("Conversa A".into(), "Pergunta rápida".into()),
            ("Conversa B".into(), "Explicar seleção".into()),
        ];
    }

    fn fixture(kind: Option<PanelKind>) -> (Theme, ChromeState, Rect) {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        state.active_panel = kind;
        let w = theme.rail_w() + panel_width(&state);
        let rect = Rect::new(0.0, 82.0, w, 600.0);
        (theme, state, rect)
    }

    fn live_fixture(kind: PanelKind) -> (Theme, ChromeState, Rect) {
        let (theme, mut state, rect) = fixture(Some(kind));
        populate(&mut state);
        (theme, state, rect)
    }

    #[test]
    fn panel_width_matches_active_panel() {
        let (_, none, _) = fixture(None);
        assert_eq!(panel_width(&none), 0.0);
        let (_, some, _) = fixture(Some(PanelKind::Bookmarks));
        assert_eq!(panel_width(&some), 300.0);
    }

    #[test]
    fn rail_buttons_hit_every_kind_and_settings_is_bottom() {
        let (theme, state, rect) = fixture(None);
        let buttons = rail_buttons(rect, &theme);
        assert_eq!(buttons.len(), PanelKind::ALL.len());
        for kind in PanelKind::ALL {
            let (r, k) = buttons.iter().find(|(_, k)| k == kind).expect("kind in rail");
            assert_eq!(*k, *kind);
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            assert_eq!(hit_test(rect, &state, &theme, cx, cy), HitTarget::RailToggle(*kind));
        }
        let (settings_r, settings_k) = buttons.iter().find(|(_, k)| *k == PanelKind::Settings).unwrap();
        assert_eq!(*settings_k, PanelKind::Settings);
        assert!(settings_r.bottom() <= rect.bottom());
        assert!(settings_r.y > rect.y + rect.h / 2.0, "settings pinned near bottom");
        assert!(settings_r.y > buttons[0].0.y);
    }

    #[test]
    fn rail_gap_and_panel_header_are_none() {
        let (theme, state, rect) = fixture(None);
        assert_eq!(hit_test(rect, &state, &theme, rect.x + 1.0, rect.y + 1.0), HitTarget::None);
        let (theme2, state2, rect2) = live_fixture(PanelKind::Notes);
        let panel = panel_rect(rect2, &state2, &theme2).unwrap();
        let header_mid = panel.y + HEADER_H / 2.0;
        assert_eq!(
            hit_test(rect2, &state2, &theme2, panel.x + 60.0, header_mid),
            HitTarget::None
        );
    }

    #[test]
    fn panel_close_button_hits() {
        for kind in PanelKind::ALL {
            let (theme, state, rect) = live_fixture(*kind);
            let panel = panel_rect(rect, &state, &theme).unwrap();
            let close = close_rect(panel);
            assert_eq!(
                hit_test(rect, &state, &theme, close.x + close.w / 2.0, close.y + close.h / 2.0),
                HitTarget::PanelClose
            );
            assert!(close.y >= panel.y && close.bottom() <= panel.y + HEADER_H);
        }
    }

    #[test]
    fn live_panels_show_real_snapshot_rows() {
        assert_eq!(panel_rows(&live_fixture(PanelKind::Bookmarks).1, PanelKind::Bookmarks)[0], ("Favorito A", "https://a.example"));
        assert_eq!(panel_rows(&live_fixture(PanelKind::History).1, PanelKind::History)[1], ("Histórico B", "https://h2.example"));
        assert_eq!(panel_rows(&live_fixture(PanelKind::Downloads).1, PanelKind::Downloads)[0], ("arquivo-a.pdf", "Completed"));
        assert_eq!(panel_rows(&live_fixture(PanelKind::Notes).1, PanelKind::Notes)[0], ("Nota A", "https://n1.example"));
        assert_eq!(panel_rows(&live_fixture(PanelKind::Reading).1, PanelKind::Reading)[1], ("Leitura B", "https://r2.example"));
    }

    #[test]
    fn feeds_and_ai_show_real_rows_when_present() {
        let (_, state, _) = live_fixture(PanelKind::Feeds);
        assert_eq!(panel_rows(&state, PanelKind::Feeds)[0], ("Feed A", "https://f1.example/feed"));
        let (_, state, _) = live_fixture(PanelKind::Ai);
        assert_eq!(panel_rows(&state, PanelKind::Ai)[0], ("Conversa A", "Pergunta rápida"));
    }

    #[test]
    fn feeds_and_ai_empty_panels_have_honest_messages_without_demo_rows() {
        const DEMO: &[&str] = &[
            "Novidades da semana",
            "Atualizações do projeto",
            "Boletim técnico",
            "Resumir a página atual",
            "Explicar seleção",
            "Sugerir próximos passos",
            "blog.exemplo.com",
            "noticias.exemplo.com",
        ];
        for kind in [PanelKind::Feeds, PanelKind::Ai] {
            let (theme, state, rect) = fixture(Some(kind));
            let rows = panel_rows(&state, kind);
            assert!(rows.is_empty(), "{kind:?} has no demo rows");
            assert!(empty_message(kind).is_some(), "{kind:?} has an honest empty message");
            for text in DEMO {
                assert!(!rows.iter().any(|(t, s)| t.contains(text) || s.contains(text)), "unexpected demo row {text}");
            }
            let panel = panel_rect(rect, &state, &theme).unwrap();
            let body_y = list_top(panel) + 20.0;
            assert_eq!(
                hit_test(rect, &state, &theme, panel.x + panel.w / 2.0, body_y),
                HitTarget::None
            );
            assert_eq!(panel_item_url(&state, 0), None);
        }
    }

    #[test]
    fn empty_lists_render_helpful_message_and_click_none() {
        for kind in [PanelKind::Bookmarks, PanelKind::History, PanelKind::Downloads, PanelKind::Notes, PanelKind::Reading, PanelKind::Feeds, PanelKind::Ai] {
            let (theme, state, rect) = fixture(Some(kind));
            assert!(panel_rows(&state, kind).is_empty());
            assert!(empty_message(kind).is_some());
            let panel = panel_rect(rect, &state, &theme).unwrap();
            let body_y = list_top(panel) + 20.0;
            assert_eq!(
                hit_test(rect, &state, &theme, panel.x + panel.w / 2.0, body_y),
                HitTarget::None
            );
            assert_eq!(panel_item_url(&state, 0), None);
        }
    }

    #[test]
    fn panel_item_url_reads_snapshot_urls() {
        let (_, mut state, _) = fixture(Some(PanelKind::Bookmarks));
        populate(&mut state);
        assert_eq!(panel_item_url(&state, 0).as_deref(), Some("https://a.example"));
        assert_eq!(panel_item_url(&state, 2), None);

        state.active_panel = Some(PanelKind::History);
        assert_eq!(panel_item_url(&state, 1).as_deref(), Some("https://h2.example"));

        state.active_panel = Some(PanelKind::Notes);
        assert_eq!(panel_item_url(&state, 0).as_deref(), Some("https://n1.example"));
        assert_eq!(panel_item_url(&state, 1), None, "note without url does not open");

        state.active_panel = Some(PanelKind::Reading);
        assert_eq!(panel_item_url(&state, 1).as_deref(), Some("https://r2.example"));

        state.active_panel = Some(PanelKind::Downloads);
        assert_eq!(panel_item_url(&state, 0), None);
    }

    #[test]
    fn panel_items_hit_and_respect_scroll() {
        for kind in PanelKind::ALL {
            if *kind == PanelKind::Settings {
                let (theme, state, rect) = fixture(Some(PanelKind::Settings));
                assert_eq!(hit_test(rect, &state, &theme, theme.rail_w() + 60.0, rect.y + HEADER_H + 66.0), HitTarget::PanelItem(0));
                continue;
            }
            let (theme, mut state, rect) = live_fixture(*kind);
            state.panel_scroll.offset = 0.0;
            let panel = panel_rect(rect, &state, &theme).unwrap();
            let rows = panel_rows(&state, *kind);
            assert!(!rows.is_empty());
            let first = visible_row_rect(panel, 0, 0.0).unwrap();
            let (cx, cy) = (first.x + first.w / 2.0, first.y + first.h / 2.0);
            assert_eq!(hit_test(rect, &state, &theme, cx, cy), HitTarget::PanelItem(0));

            state.panel_scroll.offset = ROW_H;
            assert!(visible_row_rect(panel, 0, ROW_H).is_none());
            let second = visible_row_rect(panel, 1, ROW_H).unwrap();
            assert!((second.y - first.y).abs() < 0.01);
            let (sx, sy) = (second.x + second.w / 2.0, second.y + second.h / 2.0);
            assert_eq!(hit_test(rect, &state, &theme, sx, sy), HitTarget::PanelItem(1));
        }
    }

    #[test]
    fn long_lists_scroll_to_later_rows() {
        let (theme, mut state, rect) = fixture(Some(PanelKind::Bookmarks));
        state.snap.bookmarks = (0..20).map(|i| (format!("Fav {i}"), format!("https://e{i}.example"))).collect();
        let panel = panel_rect(rect, &state, &theme).unwrap();
        let scroll = ROW_H * 5.0;
        state.panel_scroll.offset = scroll;
        let r = visible_row_rect(panel, 5, scroll).unwrap();
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        assert_eq!(hit_test(rect, &state, &theme, cx, cy), HitTarget::PanelItem(5));
        assert_eq!(panel_item_url(&state, 5).as_deref(), Some("https://e5.example"));
        assert!(visible_row_rect(panel, 0, scroll).is_none());
    }

    #[test]
    fn partial_rows_are_visible_and_hit_clipped_to_list_body() {
        let (theme, mut state, rect) = live_fixture(PanelKind::Bookmarks);
        let panel = panel_rect(rect, &state, &theme).unwrap();
        let body = list_body(panel);
        let scroll = 12.0;
        state.panel_scroll.offset = scroll;
        let row0 = visible_row_rect(panel, 0, scroll).expect("partially visible row");
        assert!(row0.y < body.y && row0.bottom() > body.y);
        // Inside the list body (and the partially clipped row) hits row 0.
        assert_eq!(
            hit_test(rect, &state, &theme, row0.x + row0.w / 2.0, body.y + 4.0),
            HitTarget::PanelItem(0)
        );
        // Above the list body is header/padding and must not hit the row.
        assert_eq!(
            hit_test(rect, &state, &theme, row0.x + row0.w / 2.0, row0.y + 2.0),
            HitTarget::None
        );
    }

    #[test]
    fn scroll_bounds_depend_on_panel_viewport_and_rows() {
        let (theme, mut state, rect) = fixture(Some(PanelKind::Bookmarks));
        state.snap.bookmarks = (0..30).map(|i| (format!("Fav {i}"), format!("https://e{i}.example"))).collect();
        update_scroll_bounds(&mut state, rect, &theme);
        let panel = panel_rect(rect, &state, &theme).unwrap();
        let content = 30.0 * ROW_H + LIST_PAD_TOP + LIST_PAD_BOTTOM;
        let viewport = (panel.h - HEADER_H).max(0.0);
        assert!((state.panel_scroll.max_scroll - (content - viewport).max(0.0)).abs() < 0.001);

        state.active_panel = None;
        update_scroll_bounds(&mut state, rect, &theme);
        assert_eq!(state.panel_scroll.max_scroll, 0.0);
    }
}
