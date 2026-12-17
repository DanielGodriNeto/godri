//! Native Settings panel (Issue #170): pure section/item model plus Win32 GDI drawing.

use super::canvas::{Align, Canvas, Rect};
use super::theme::{parse_hex, Theme};
use super::{ChromeState, HitTarget};

const TOP: f64 = 38.0;
const PAD: f64 = 10.0;
const SEC_H: f64 = 20.0;
const ROW_H: f64 = 26.0;
const CARD_PAD: f64 = 3.0;
const GAP: f64 = 4.0;
const TOGGLE_W: f64 = 30.0;
const TOGGLE_H: f64 = 16.0;
const CHOICE_W: f64 = 96.0;
const SWATCH: f64 = 11.5;
const SWATCH_GAP: f64 = 3.5;

pub const ACCENTS: &[&str] = &[
    "#e8743b", "#d9a441", "#8fb36a", "#4fa3a5", "#6f9fd8", "#c9788a", "#c27a5a", "#4d7cfe",
];

pub const MOD_NAMES: &[&str] = &[
    "Taskbar Flutuante",
    "Abas Zen (Pílula Lateral)",
    "Minimalista (estilo Brave)",
    "Barra Inferior (estilo Vivaldi)",
    "Tema Midnight Glass",
];

#[derive(Clone, Debug, PartialEq)]
pub enum SettingControl {
    Toggle(bool),
    Choice {
        options: &'static [&'static str],
        selected: usize,
    },
    Swatches {
        colors: &'static [&'static str],
        selected: Option<usize>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingItem {
    pub label: &'static str,
    pub control: SettingControl,
}

impl SettingItem {
    fn toggle(label: &'static str, on: bool) -> Self {
        Self { label, control: SettingControl::Toggle(on) }
    }

    fn choice(label: &'static str, options: &'static [&'static str], selected: usize) -> Self {
        Self { label, control: SettingControl::Choice { options, selected } }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsSection {
    pub title: &'static str,
    pub items: Vec<SettingItem>,
}

/// Builds the pure settings model from the current chrome/theme state.
pub fn sections(state: &ChromeState, theme: &Theme) -> Vec<SettingsSection> {
    let warm = theme.bg0 == Theme::warm_dark().bg0;
    let blocker = match state.blocker_mode {
        "ads" => 0,
        "trackers" => 1,
        _ => 2,
    };
    let accent = ACCENTS.iter().position(|h| parse_hex(h) == Some(theme.accent));

    vec![
        SettingsSection {
            title: "Aparência",
            items: vec![
                SettingItem::choice("Estilo do tema", &["Vivaldi", "Quente"], usize::from(warm)),
                SettingItem::choice(
                    "Densidade",
                    &["Confortável", "Compacta"],
                    usize::from(theme.compact),
                ),
                SettingItem {
                    label: "Cor de destaque",
                    control: SettingControl::Swatches { colors: ACCENTS, selected: accent },
                },
            ],
        },
        SettingsSection {
            title: "Privacidade",
            items: vec![
                SettingItem::choice(
                    "Bloqueador",
                    &["Anúncios", "Rastreadores", "Desligado"],
                    blocker,
                ),
                SettingItem::toggle("Limpar ao fechar", false),
                SettingItem::toggle("Só HTTPS", false),
            ],
        },
        SettingsSection {
            title: "Rede",
            items: vec![
                SettingItem::choice("Proxy", &["Sistema", "Sem proxy", "Manual"], 0),
                SettingItem::toggle("Downloads paralelos", true),
            ],
        },
        SettingsSection {
            title: "IA",
            items: vec![
                SettingItem::choice(
                    "Provedor de IA",
                    &["Desligado", "OpenAI", "Anthropic", "Ollama", "Local"],
                    0,
                ),
                SettingItem::toggle("Modo agente", false),
            ],
        },
        SettingsSection {
            title: "Mods visuais",
            items: MOD_NAMES.iter().map(|name| SettingItem::toggle(name, false)).collect(),
        },
    ]
}

struct SectionLayout {
    header: Rect,
    card: Rect,
    rows: Vec<(usize, Rect)>,
}

fn layout(rect: Rect, sections: &[SettingsSection]) -> Vec<SectionLayout> {
    layout_scrolled(rect, sections, 0.0)
}

fn layout_scrolled(rect: Rect, sections: &[SettingsSection], scroll: f64) -> Vec<SectionLayout> {
    let x = rect.x + PAD;
    let w = (rect.w - PAD * 2.0).max(0.0);
    let mut y = rect.y + TOP - scroll;
    let mut idx = 0;
    let mut out = Vec::with_capacity(sections.len());
    for sec in sections {
        let header = Rect::new(x, y, w, SEC_H);
        y += SEC_H;
        let card_y = y;
        let card_h = sec.items.len() as f64 * ROW_H + CARD_PAD * 2.0;
        let card = Rect::new(x, card_y, w, card_h);
        let mut rows = Vec::with_capacity(sec.items.len());
        let mut ry = card_y + CARD_PAD;
        for _ in &sec.items {
            let row = Rect::new(x + CARD_PAD, ry, (w - 2.0 * CARD_PAD).max(0.0), ROW_H);
            rows.push((idx, row));
            idx += 1;
            ry += ROW_H;
        }
        y = card_y + card_h + GAP;
        out.push(SectionLayout { header, card, rows });
    }
    out
}

pub fn content_height(state: &ChromeState, theme: &Theme, rect: Rect) -> f64 {
    let secs = sections(state, theme);
    let lay = layout(rect, &secs);
    let bottom = lay
        .last()
        .map(|sl| sl.rows.last().map(|(_, r)| r.bottom()).unwrap_or(sl.card.bottom()))
        .unwrap_or(rect.y + TOP);
    (bottom + GAP - rect.y).max(0.0)
}

pub fn draw_panel(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    let secs = sections(state, theme);
    let lay = layout_scrolled(rect, &secs, state.panel_scroll.offset.max(0.0));
    for (sec, sl) in secs.iter().zip(lay.iter()) {
        c.text(
            c.fonts.small,
            sec.title,
            Rect::new(sl.header.x + 4.0, sl.header.y, sl.header.w - 8.0, sl.header.h),
            theme.text2,
            Align::Left,
        );
        c.round_rect(sl.card, 6.0, theme.bg2, Some(theme.line));
        for ((idx, row), item) in sl.rows.iter().zip(sec.items.iter()) {
            if state.hovered == HitTarget::PanelItem(*idx) {
                c.round_rect(
                    Rect::new(row.x - 1.0, row.y, row.w + 2.0, row.h - 1.0),
                    4.0,
                    theme.bg3,
                    None,
                );
            }
            draw_item(c, *row, item, theme);
        }
    }
}

fn draw_item(c: &Canvas<'_>, row: Rect, item: &SettingItem, theme: &Theme) {
    let ctrl_w = match &item.control {
        SettingControl::Toggle(_) => TOGGLE_W,
        SettingControl::Choice { .. } => CHOICE_W,
        SettingControl::Swatches { colors, .. } => {
            colors.len() as f64 * SWATCH + colors.len().saturating_sub(1) as f64 * SWATCH_GAP
        }
    };
    let label_w = (row.w - 16.0 - ctrl_w - 8.0).max(0.0);
    c.text(
        c.fonts.ui,
        item.label,
        Rect::new(row.x + 8.0, row.y, label_w, row.h),
        theme.text,
        Align::Left,
    );

    match &item.control {
        SettingControl::Toggle(on) => {
            let pill = Rect::new(
                row.right() - 8.0 - TOGGLE_W,
                row.y + (row.h - TOGGLE_H) / 2.0,
                TOGGLE_W,
                TOGGLE_H,
            );
            c.round_rect(pill, TOGGLE_H / 2.0, if *on { theme.accent } else { theme.bg3 }, None);
            let knob_x = if *on { pill.x + TOGGLE_W - 14.0 } else { pill.x + 2.0 };
            let knob = Rect::new(knob_x, pill.y + 2.0, 12.0, 12.0);
            c.round_rect(knob, 6.0, if *on { theme.bg0 } else { theme.text3 }, None);
        }
        SettingControl::Choice { options, selected } => {
            let text = options.get(*selected).copied().unwrap_or("—");
            let pill = Rect::new(
                row.right() - 8.0 - CHOICE_W,
                row.y + (row.h - 18.0) / 2.0,
                CHOICE_W,
                18.0,
            );
            c.round_rect(pill, 9.0, theme.bg3, None);
            c.text(c.fonts.small, text, pill, theme.text2, Align::Center);
        }
        SettingControl::Swatches { colors, selected } => {
            let total = colors.len() as f64 * SWATCH
                + (colors.len().saturating_sub(1)) as f64 * SWATCH_GAP;
            let mut sx = row.right() - 8.0 - total;
            let sy = row.y + (row.h - SWATCH) / 2.0;
            for (i, hex) in colors.iter().enumerate() {
                let fill = parse_hex(hex).unwrap_or(theme.bg3);
                let stroke = if *selected == Some(i) { theme.text } else { theme.line_strong };
                c.round_rect(Rect::new(sx, sy, SWATCH, SWATCH), 3.0, fill, Some(stroke));
                sx += SWATCH + SWATCH_GAP;
            }
        }
    }
}

pub fn hit_test(rect: Rect, state: &ChromeState, theme: &Theme, x: f64, y: f64) -> HitTarget {
    if !rect.contains(x, y) {
        return HitTarget::None;
    }
    let secs = sections(state, theme);
    if rect.h <= 0.0 {
        return HitTarget::None;
    }
    for sl in layout_scrolled(rect, &secs, state.panel_scroll.offset.max(0.0)) {
        for (idx, row) in sl.rows {
            if row.y < rect.bottom() && row.bottom() > rect.y && row.contains(x, y) {
                return HitTarget::PanelItem(idx);
            }
        }
    }
    HitTarget::None
}

/// Kept for compatibility with existing call sites; draws with default state.
pub fn draw(c: &Canvas<'_>, rect: Rect, theme: &Theme) {
    let state = ChromeState::default();
    draw_panel(c, rect, &state, theme);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(blocker: &'static str, theme: Theme) -> (ChromeState, Theme, Rect) {
        let mut state = ChromeState::default();
        state.blocker_mode = blocker;
        let rect = Rect::new(0.0, 82.0, 300.0, 700.0);
        (state, theme, rect)
    }

    fn item<'a>(secs: &'a [SettingsSection], title: &str, label: &str) -> &'a SettingItem {
        secs.iter()
            .find(|s| s.title == title)
            .and_then(|s| s.items.iter().find(|i| i.label == label))
            .expect("settings item present")
    }

    #[test]
    fn sections_cover_required_areas_and_controls() {
        let (state, theme, _) = fixture("ads", Theme::vivaldi_dark());
        let secs = sections(&state, &theme);
        let titles: Vec<&str> = secs.iter().map(|s| s.title).collect();
        assert_eq!(titles, vec!["Aparência", "Privacidade", "Rede", "IA", "Mods visuais"]);

        assert_eq!(
            item(&secs, "Aparência", "Estilo do tema").control,
            SettingControl::Choice { options: &["Vivaldi", "Quente"], selected: 0 }
        );
        assert_eq!(
            item(&secs, "Aparência", "Densidade").control,
            SettingControl::Choice { options: &["Confortável", "Compacta"], selected: 0 }
        );
        assert!(matches!(
            item(&secs, "Aparência", "Cor de destaque").control,
            SettingControl::Swatches { colors, selected: Some(7) } if colors == ACCENTS
        ));
        assert_eq!(
            item(&secs, "Privacidade", "Bloqueador").control,
            SettingControl::Choice { options: &["Anúncios", "Rastreadores", "Desligado"], selected: 0 }
        );
        assert_eq!(item(&secs, "Privacidade", "Limpar ao fechar").control, SettingControl::Toggle(false));
        assert_eq!(item(&secs, "Privacidade", "Só HTTPS").control, SettingControl::Toggle(false));
        assert_eq!(
            item(&secs, "Rede", "Proxy").control,
            SettingControl::Choice { options: &["Sistema", "Sem proxy", "Manual"], selected: 0 }
        );
        assert_eq!(item(&secs, "Rede", "Downloads paralelos").control, SettingControl::Toggle(true));
        assert_eq!(item(&secs, "IA", "Provedor de IA").control, SettingControl::Choice {
            options: &["Desligado", "OpenAI", "Anthropic", "Ollama", "Local"],
            selected: 0,
        });
        assert_eq!(item(&secs, "IA", "Modo agente").control, SettingControl::Toggle(false));

        let mods = secs.iter().find(|s| s.title == "Mods visuais").unwrap();
        assert_eq!(mods.items.len(), MOD_NAMES.len());
        for (row, name) in mods.items.iter().zip(MOD_NAMES) {
            assert_eq!(row.label, *name);
            assert_eq!(row.control, SettingControl::Toggle(false));
        }
    }

    #[test]
    fn blocker_mode_and_theme_state_map_to_selection() {
        let warm = Theme::warm_dark();
        let (mut state, theme, _) = fixture("trackers", warm);
        let secs = sections(&state, &theme);
        assert_eq!(
            item(&secs, "Privacidade", "Bloqueador").control,
            SettingControl::Choice { options: &["Anúncios", "Rastreadores", "Desligado"], selected: 1 }
        );
        assert_eq!(
            item(&secs, "Aparência", "Estilo do tema").control,
            SettingControl::Choice { options: &["Vivaldi", "Quente"], selected: 1 }
        );

        state.blocker_mode = "off";
        let secs = sections(&state, &theme);
        assert_eq!(
            item(&secs, "Privacidade", "Bloqueador").control,
            SettingControl::Choice { options: &["Anúncios", "Rastreadores", "Desligado"], selected: 2 }
        );

        let mut compact = Theme::vivaldi_dark();
        compact.compact = true;
        compact.accent = parse_hex("#4fa3a5").unwrap();
        let secs = sections(&state, &compact);
        assert_eq!(
            item(&secs, "Aparência", "Densidade").control,
            SettingControl::Choice { options: &["Confortável", "Compacta"], selected: 1 }
        );
        assert_eq!(
            item(&secs, "Aparência", "Cor de destaque").control,
            SettingControl::Swatches { colors: ACCENTS, selected: Some(3) }
        );
    }

    #[test]
    fn hit_test_returns_flat_panel_item_indices() {
        let (state, theme, rect) = fixture("ads", Theme::vivaldi_dark());
        let secs = sections(&state, &theme);
        let total: usize = secs.iter().map(|s| s.items.len()).sum();
        let mut seen = Vec::new();
        for sl in layout(rect, &secs) {
            for (idx, row) in sl.rows {
                let (cx, cy) = (row.x + row.w / 2.0, row.y + row.h / 2.0);
                assert_eq!(hit_test(rect, &state, &theme, cx, cy), HitTarget::PanelItem(idx));
                seen.push(idx);
            }
        }
        seen.sort_unstable();
        assert_eq!(seen, (0..total).collect::<Vec<_>>());
        assert_eq!(total, 15);
    }

    #[test]
    fn hit_test_ignores_headers_padding_and_outside() {
        let (state, theme, rect) = fixture("ads", Theme::vivaldi_dark());
        let secs = sections(&state, &theme);
        let lay = layout(rect, &secs);
        let header = lay[0].header;
        assert_eq!(
            hit_test(rect, &state, &theme, header.x + header.w / 2.0, header.y + header.h / 2.0),
            HitTarget::None
        );
        let card = lay[0].card;
        assert_eq!(
            hit_test(rect, &state, &theme, card.x + 0.5, card.y + 0.5),
            HitTarget::None
        );
        assert_eq!(hit_test(rect, &state, &theme, rect.x - 5.0, rect.y + 100.0), HitTarget::None);
        assert_eq!(hit_test(rect, &state, &theme, rect.right() + 5.0, rect.y + 100.0), HitTarget::None);
        assert_eq!(hit_test(rect, &state, &theme, rect.x + 50.0, rect.y + 5.0), HitTarget::None);
    }

    #[test]
    fn layout_stays_inside_narrow_panel_width() {
        let (state, theme, rect) = fixture("ads", Theme::vivaldi_dark());
        let secs = sections(&state, &theme);
        let lay = layout(rect, &secs);
        for sl in &lay {
            assert!(sl.card.x >= rect.x);
            assert!(sl.card.right() <= rect.right());
            for (_, row) in &sl.rows {
                assert!(row.x >= sl.card.x);
                assert!(row.right() <= sl.card.right());
            }
        }
        let last = lay.last().unwrap();
        let last_row = last.rows.last().unwrap().1;
        assert!(last_row.bottom() <= rect.bottom(), "all rows fit in 700px panel");
    }
}
