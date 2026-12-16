//! Left icon rail and the side panel it opens (Favoritos, Histórico, etc.).

use super::canvas::{Align, Canvas, Rect};
use super::theme::Theme;
use super::{ChromeState, HitTarget, PanelKind};

const PANEL_W: f64 = 300.0;
const RAIL_BTN: f64 = 32.0;
const RAIL_GAP: f64 = 4.0;
const RAIL_PAD: f64 = 4.0;
const HEADER_H: f64 = 38.0;
const LIST_PAD_TOP: f64 = 6.0;
const LIST_PAD_BOTTOM: f64 = 4.0;
const ROW_H: f64 = 42.0;
const ROW_PAD_X: f64 = 8.0;
const CLOSE_SIZE: f64 = 28.0;

pub fn panel_width(state: &ChromeState) -> f64 {
    if state.active_panel.is_some() { PANEL_W } else { 0.0 }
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

fn visible_row_rect(panel: Rect, index: usize, scroll: f64) -> Option<Rect> {
    let top = list_top(panel);
    let bottom = panel.bottom() - LIST_PAD_BOTTOM;
    let r = row_rect(panel, index, scroll);
    if r.y >= top - 0.001 && r.bottom() <= bottom + 0.001 {
        Some(r)
    } else {
        None
    }
}

fn scroll_offset(state: &ChromeState) -> f64 {
    state.panel_scroll.offset.max(0.0)
}

fn panel_rows(kind: PanelKind) -> &'static [(&'static str, &'static str)] {
    match kind {
        PanelKind::Bookmarks => &[
            ("Documentação do projeto", "godri.dev/docs"),
            ("Notícias de tecnologia", "noticias.exemplo.com"),
            ("Guia de referência", "manual.exemplo.com"),
        ],
        PanelKind::History => &[
            ("Página inicial", "godri://start · Hoje"),
            ("Resultados da pesquisa", "busca.exemplo.com · Hoje"),
            ("Artigo sobre Rust", "blog.exemplo.com · Ontem"),
        ],
        PanelKind::Downloads => &[
            ("relatorio.pdf", "Concluído"),
            ("arquivo.zip", "Concluído"),
            ("foto.png", "Em andamento"),
        ],
        PanelKind::Notes => &[
            ("Ideia rápida", "Sem página"),
            ("Revisar depois", "exemplo.com"),
            ("Referência de API", "godri.dev/docs"),
        ],
        PanelKind::Reading => &[
            ("Artigo salvo para depois", "exemplo.com"),
            ("Guia completo de GDI", "docs.exemplo.com"),
            ("Anotações de leitura", "blog.exemplo.com"),
        ],
        PanelKind::Feeds => &[
            ("Novidades da semana", "blog.exemplo.com · não lido"),
            ("Atualizações do projeto", "godri.dev · não lido"),
            ("Boletim técnico", "noticias.exemplo.com"),
        ],
        PanelKind::Ai => &[
            ("Resumir a página atual", "Pergunta rápida"),
            ("Explicar seleção", "Sem seleção"),
            ("Sugerir próximos passos", "Com base no histórico"),
        ],
        PanelKind::Settings => &[
            ("Aparência", "Tema, densidade e cor de destaque"),
            ("Privacidade", "Bloqueador, cookies e dados"),
            ("Idioma e região", "Português (Brasil)"),
        ],
    }
}

pub fn draw(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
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
        super::settings::draw_panel(c, body, state, theme);
        return;
    }

    let scroll = scroll_offset(state);
    for (i, (title, sub)) in panel_rows(kind).iter().enumerate() {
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
    for i in 0..panel_rows(kind).len() {
        if let Some(r) = visible_row_rect(panel, i, scroll) {
            if r.contains(x, y) {
                return HitTarget::PanelItem(i);
            }
        }
    }
    HitTarget::None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(kind: Option<PanelKind>) -> (Theme, ChromeState, Rect) {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        state.active_panel = kind;
        let w = theme.rail_w() + panel_width(&state);
        let rect = Rect::new(0.0, 82.0, w, 600.0);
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
        let (theme2, state2, rect2) = fixture(Some(PanelKind::Notes));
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
            let (theme, state, rect) = fixture(Some(*kind));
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
    fn panel_items_hit_and_respect_scroll() {
        for kind in PanelKind::ALL {
            if *kind == PanelKind::Settings {
                let (theme, state, rect) = fixture(Some(PanelKind::Settings));
                assert_eq!(hit_test(rect, &state, &theme, theme.rail_w() + 60.0, rect.y + HEADER_H + 66.0), HitTarget::PanelItem(0));
                continue;
            }
            let (theme, mut state, rect) = fixture(Some(*kind));
            let panel = panel_rect(rect, &state, &theme).unwrap();
            let rows = panel_rows(*kind);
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
}
