//! Native Settings panel (Issue #170): pure section/item model plus Win32 GDI drawing.

use super::canvas::{Align, Canvas, Rect};
use super::theme::{parse_hex, Theme, SUMI_ACCENTS, WASHI_ACCENTS};
use super::{ChromeState, HitTarget};
use crate::settings::AGENT_MODE_AVAILABLE;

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
    "#ef7d42", "#e8743b", "#d9a441", "#8fb36a", "#4fa3a5", "#6f9fd8", "#c9788a", "#c27a5a",
    "#4d7cfe",
];

/// Swatches for the active theme (`style` is the index in `THEME_STYLES`).
fn accent_swatches(style: usize) -> &'static [&'static str] {
    match style {
        3 => SUMI_ACCENTS,
        4 => WASHI_ACCENTS,
        _ => ACCENTS,
    }
}

const THEME_STYLES: &[&str] = &["koi", "vivaldi", "warm", "sumi", "washi"];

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
fn theme_style_index(theme: &Theme) -> usize {
    // `select_bg` identifies the theme: high contrast replaces the surfaces but keeps it.
    [
        Theme::koi_dark(),
        Theme::vivaldi_dark(),
        Theme::warm_dark(),
        Theme::sumi_dark(),
        Theme::washi_light(),
    ]
    .iter()
    .position(|t| t.select_bg == theme.select_bg)
    .unwrap_or(0)
}

pub fn sections(state: &ChromeState, theme: &Theme) -> Vec<SettingsSection> {
    let style = theme_style_index(theme);
    let blocker = match state.blocker_mode {
        "ads" => 0,
        "trackers" => 1,
        _ => 2,
    };
    let swatches = accent_swatches(style);
    let accent = swatches.iter().position(|h| parse_hex(h) == Some(theme.accent));
    let ai = state.ai_provider.min(4);

    vec![
        SettingsSection {
            title: "Aparência",
            items: vec![
                SettingItem::choice("Estilo do tema", &["Koi", "Vivaldi", "Quente", "Sumi", "Washi"], style),
                SettingItem::choice(
                    "Densidade",
                    &["Confortável", "Compacta"],
                    usize::from(theme.compact),
                ),
                SettingItem {
                    label: "Cor de destaque",
                    control: SettingControl::Swatches { colors: swatches, selected: accent },
                },
                SettingItem::choice("Contraste", &["Normal", "Alto"], usize::from(theme.contrast)),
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
                SettingItem::toggle("Limpar ao fechar", state.clear_on_close),
                SettingItem::toggle("Só HTTPS", state.https_only),
            ],
        },
        SettingsSection {
            title: "Rede",
            items: vec![
                SettingItem::choice("Proxy", &["Sistema", "Sem proxy"], state.proxy_mode.min(1)),
                SettingItem::toggle("Downloads paralelos", state.parallel_downloads),
            ],
        },
        SettingsSection {
            title: "IA",
            items: vec![
                SettingItem::choice(
                    "Provedor de IA",
                    &["Desligado", "OpenAI", "Anthropic", "Ollama", "Local"],
                    ai,
                ),
            ]
            .into_iter()
            .chain(AGENT_MODE_AVAILABLE.then(|| SettingItem::toggle("Modo agente", state.agent_mode)))
            .collect(),
        },
        SettingsSection {
            title: "Mods visuais",
            items: MOD_NAMES
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    SettingItem::toggle(name, state.mods.get(i).copied().unwrap_or(false))
                })
                .collect(),
        },
    ]
}

/// Flat index of the first mod row: the agent row only exists when available.
const FIRST_MOD_ROW: usize = 10 + AGENT_MODE_AVAILABLE as usize;

/// A settings.json update triggered by clicking the row at flat index `idx`.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingEdit {
    pub key: &'static str,
    pub value: serde_json::Value,
}

/// Cycles the control at flat index `idx` and returns the settings key to persist.
pub fn edit_at(state: &ChromeState, theme: &Theme, idx: usize) -> Option<SettingEdit> {
    use serde_json::json;
    let style = theme_style_index(theme);
    let swatches = accent_swatches(style);
    let accent = swatches
        .iter()
        .position(|h| parse_hex(h) == Some(theme.accent))
        .unwrap_or(swatches.len() - 1);
    let edit = match idx {
        0 => SettingEdit {
            key: "themeStyle",
            value: json!(THEME_STYLES[(style + 1) % THEME_STYLES.len()]),
        },
        1 => SettingEdit {
            key: "density",
            value: json!(if theme.compact { "comfortable" } else { "compact" }),
        },
        2 => SettingEdit {
            key: "accent",
            value: json!(swatches[(accent + 1) % swatches.len()]),
        },
        3 => SettingEdit {
            key: "contrast",
            value: json!(if theme.contrast { "normal" } else { "high" }),
        },
        4 => SettingEdit {
            key: "adblock",
            value: json!(match state.blocker_mode {
                "ads" => "trackers",
                "trackers" => "off",
                _ => "ads",
            }),
        },
        5 => SettingEdit {
            key: "clearOnClose",
            value: json!({
                "enabled": !state.clear_on_close,
                "cookies": true,
                "cache": true,
                "history": true,
                "siteData": true,
                "permissions": true,
                "extensions": true
            }),
        },
        6 => SettingEdit { key: "httpsOnly", value: json!(!state.https_only) },
        7 => SettingEdit {
            key: "proxyMode",
            value: json!(if state.proxy_mode == 0 { "none" } else { "system" }),
        },
        8 => SettingEdit {
            key: "parallelDownloads",
            value: json!(!state.parallel_downloads),
        },
        9 => {
            let next = (state.ai_provider.min(4) + 1) % 5;
            let provider = match next {
                1 => json!({"kind": "openai", "baseUrl": "", "model": "gpt-4o-mini"}),
                2 => json!({"kind": "anthropic", "baseUrl": "", "model": "claude-sonnet-4-5"}),
                3 => json!({"kind": "ollama", "baseUrl": "", "model": "llama3.2"}),
                4 => json!({"kind": "lmstudio", "baseUrl": "", "model": "local-model"}),
                _ => serde_json::Value::Null,
            };
            SettingEdit { key: "aiProvider", value: provider }
        }
        10 if AGENT_MODE_AVAILABLE => SettingEdit { key: "agentMode", value: json!(!state.agent_mode) },
        i if i >= FIRST_MOD_ROW && i < FIRST_MOD_ROW + MOD_NAMES.len() => {
            let slot = i - FIRST_MOD_ROW;
            let mut map = serde_json::Map::new();
            for (j, name) in MOD_NAMES.iter().enumerate() {
                let on = if j == slot {
                    !state.mods.get(j).copied().unwrap_or(false)
                } else {
                    state.mods.get(j).copied().unwrap_or(false)
                };
                map.insert((*name).to_string(), serde_json::Value::Bool(on));
            }
            SettingEdit { key: "visualMods", value: serde_json::Value::Object(map) }
        }
        _ => return None,
    };
    Some(edit)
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

pub fn profile_row_base() -> usize {
    4 + 3 + 2 + 2 + MOD_NAMES.len()
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProfileRow {
    Open(String),
    Rename(String),
    Remove(String),
    CycleColor,
    CopyDefault,
    Create,
}

pub fn profile_rows(state: &ChromeState) -> Vec<ProfileRow> {
    let mut out: Vec<ProfileRow> = state
        .profiles
        .iter()
        .map(|p| ProfileRow::Open(p.slug.clone()))
        .collect();
    if out.is_empty() {
        out.push(ProfileRow::Open(crate::profiles::DEFAULT_SLUG.to_string()));
    }
    for p in &state.profiles {
        if p.is_default {
            continue;
        }
        out.push(ProfileRow::Rename(p.slug.clone()));
        if !p.active {
            out.push(ProfileRow::Remove(p.slug.clone()));
        }
    }
    if !state.profile.is_default {
        out.push(ProfileRow::CycleColor);
    }
    out.push(ProfileRow::CopyDefault);
    out.push(ProfileRow::Create);
    out
}

pub fn profile_action_at(state: &ChromeState, idx: usize) -> Option<ProfileRow> {
    let offset = idx.checked_sub(profile_row_base())?;
    profile_rows(state).get(offset).cloned()
}

pub fn is_profile_create_row(state: &ChromeState, target: &HitTarget) -> bool {
    matches!(target, HitTarget::PanelItem(idx) if profile_action_at(state, *idx) == Some(ProfileRow::Create))
}

/// True when the panel row keeps the profile name input focused (creating or
/// renaming the profile currently being edited).
pub fn is_profile_input_row(state: &ChromeState, target: &HitTarget) -> bool {
    let HitTarget::PanelItem(idx) = target else { return false };
    match profile_action_at(state, *idx) {
        Some(ProfileRow::Create) => true,
        Some(ProfileRow::Rename(slug)) => state.profile_editing.as_deref() == Some(slug.as_str()),
        _ => false,
    }
}

fn layout_profiles(rect: Rect, state: &ChromeState, theme: &Theme, scroll: f64) -> (Vec<SectionLayout>, SectionLayout) {
    let secs = sections(state, theme);
    let lay = layout_scrolled(rect, &secs, scroll);
    let x = rect.x + PAD;
    let w = (rect.w - PAD * 2.0).max(0.0);
    let y = lay
        .last()
        .map(|sl| sl.card.bottom() + GAP)
        .unwrap_or(rect.y + TOP - scroll);
    let header = Rect::new(x, y, w, SEC_H);
    let card_y = y + SEC_H;
    let count = profile_rows(state).len();
    let card = Rect::new(x, card_y, w, count as f64 * ROW_H + CARD_PAD * 2.0);
    let base = profile_row_base();
    let mut rows = Vec::with_capacity(count);
    let mut ry = card_y + CARD_PAD;
    for i in 0..count {
        rows.push((base + i, Rect::new(x + CARD_PAD, ry, (w - 2.0 * CARD_PAD).max(0.0), ROW_H)));
        ry += ROW_H;
    }
    (lay, SectionLayout { header, card, rows })
}

pub fn content_height(state: &ChromeState, theme: &Theme, rect: Rect) -> f64 {
    let (_, pl) = layout_profiles(rect, state, theme, 0.0);
    let bottom = pl
        .rows
        .last()
        .map(|(_, r)| r.bottom())
        .unwrap_or(pl.card.bottom());
    (bottom + GAP - rect.y).max(0.0)
}

pub fn draw_panel(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    let (lay, pl) = layout_profiles(rect, state, theme, state.panel_scroll.offset.max(0.0));
    let secs = sections(state, theme);
    for (sec, sl) in secs.iter().zip(lay.iter()) {
        draw_section(c, sec.title, sl, sec.items.iter().enumerate(), state, theme);
    }
    let kinds = profile_rows(state);
    c.text(
        c.fonts.small,
        "Perfis",
        Rect::new(pl.header.x + 4.0, pl.header.y, pl.header.w - 8.0, pl.header.h),
        theme.text2,
        Align::Left,
    );
    c.round_rect(pl.card, 6.0, theme.bg2, Some(theme.line));
    for ((idx, row), kind) in pl.rows.iter().zip(kinds.iter()) {
        if state.hovered == HitTarget::PanelItem(*idx) {
            c.round_rect(Rect::new(row.x - 1.0, row.y, row.w + 2.0, row.h - 1.0), 4.0, theme.bg3, None);
        }
        draw_profile_row(c, *row, state, kind, theme);
    }
}

fn draw_section<'a>(
    c: &Canvas<'_>,
    title: &str,
    sl: &SectionLayout,
    items: impl Iterator<Item = (usize, &'a SettingItem)>,
    state: &ChromeState,
    theme: &Theme,
) {
    c.text(
        c.fonts.small,
        title,
        Rect::new(sl.header.x + 4.0, sl.header.y, sl.header.w - 8.0, sl.header.h),
        theme.text2,
        Align::Left,
    );
    c.round_rect(sl.card, 6.0, theme.bg2, Some(theme.line));
    for (i, item) in items {
        let Some((idx, row)) = sl.rows.get(i) else { continue };
        if state.hovered == HitTarget::PanelItem(*idx) {
            c.round_rect(Rect::new(row.x - 1.0, row.y, row.w + 2.0, row.h - 1.0), 4.0, theme.bg3, None);
        }
        draw_item(c, *row, item, theme);
    }
}

fn draw_profile_row(c: &Canvas<'_>, row: Rect, state: &ChromeState, kind: &ProfileRow, theme: &Theme) {
    match kind {
        ProfileRow::Open(slug) => {
            let view = state
                .profiles
                .iter()
                .find(|p| p.slug == *slug)
                .cloned()
                .unwrap_or_else(|| {
                    let mut v = crate::profiles::default_view(!state.profile.is_default);
                    v.slug = slug.clone();
                    if *slug != crate::profiles::DEFAULT_SLUG {
                        v.name = slug.clone();
                        v.initials = crate::profiles::initials(slug);
                        v.is_default = false;
                    }
                    v
                });
            let label = if view.active {
                format!("{} (atual)", view.name)
            } else {
                view.name.clone()
            };
            let label_w = (row.w - 16.0 - 24.0 - 8.0).max(0.0);
            c.text(
                c.fonts.ui,
                &label,
                Rect::new(row.x + 8.0, row.y, label_w, row.h),
                if view.active { theme.accent } else { theme.text },
                Align::Left,
            );
            let avatar = Rect::new(row.right() - 8.0 - 18.0, row.y + (row.h - 18.0) / 2.0, 18.0, 18.0);
            let color = parse_hex(&view.color).unwrap_or(theme.accent);
            c.round_rect(avatar, 9.0, color, Some(theme.line_strong));
            c.text(c.fonts.small, &view.initials, avatar, theme.bg0, Align::Center);
        }
        ProfileRow::Rename(slug) => {
            let name = state
                .profiles
                .iter()
                .find(|p| p.slug == *slug)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| slug.clone());
            c.text(
                c.fonts.small,
                &format!("Renomear: {name}"),
                Rect::new(row.x + 8.0, row.y, (row.w - 16.0).max(0.0), row.h),
                theme.text2,
                Align::Left,
            );
        }
        ProfileRow::Remove(slug) => {
            let name = state
                .profiles
                .iter()
                .find(|p| p.slug == *slug)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| slug.clone());
            let pending = state.profile_remove.as_deref() == Some(slug.as_str());
            let label = if pending {
                format!("Clique de novo para remover {name}")
            } else {
                format!("Remover: {name}")
            };
            c.text(
                c.fonts.small,
                &label,
                Rect::new(row.x + 8.0, row.y, (row.w - 16.0).max(0.0), row.h),
                if pending { theme.accent } else { theme.text2 },
                Align::Left,
            );
        }
        ProfileRow::CopyDefault => {
            let box_r = Rect::new(row.x + 8.0, row.y + (row.h - 14.0) * 0.5, 14.0, 14.0);
            c.round_rect(
                box_r,
                3.0,
                if state.profile_copy { theme.accent } else { theme.bg3 },
                Some(theme.line_strong),
            );
            if state.profile_copy {
                c.text(c.fonts.small, "✓", box_r, theme.bg0, Align::Center);
            }
            c.text(
                c.fonts.small,
                "Copiar dados do perfil padrao (favoritos, historico e configuracoes)",
                Rect::new(box_r.right() + 8.0, row.y, (row.right() - 8.0 - (box_r.right() + 8.0)).max(0.0), row.h),
                theme.text2,
                Align::Left,
            );
        }
        ProfileRow::CycleColor => {
            c.text(
                c.fonts.ui,
                "Cor do perfil",
                Rect::new(row.x + 8.0, row.y, (row.w - 16.0 - 24.0 - 8.0).max(0.0), row.h),
                theme.text,
                Align::Left,
            );
            let swatch = Rect::new(row.right() - 8.0 - 12.0, row.y + (row.h - 12.0) / 2.0, 12.0, 12.0);
            let color = parse_hex(&state.profile.color).unwrap_or(theme.accent);
            c.round_rect(swatch, 6.0, color, Some(theme.line_strong));
        }
        ProfileRow::Create => {
            let field = Rect::new(row.x + 8.0, row.y + 3.0, (row.w - 16.0).max(0.0), (row.h - 6.0).max(0.0));
            let border = if state.profile_name.focused { theme.accent } else { theme.line_strong };
            c.round_rect(field, 5.0, theme.bg3, Some(border));
            let typed = state.profile_name.text.trim();
            let editing = state
                .profile_editing
                .as_ref()
                .and_then(|slug| state.profiles.iter().find(|p| p.slug == *slug))
                .map(|p| format!("Novo nome de {}: Enter salva, Esc cancela", p.name));
            let (shown, color) = if !typed.is_empty() {
                (state.profile_name.text.as_str(), theme.text)
            } else if let Some(hint) = editing.as_deref() {
                (hint, theme.text3)
            } else {
                ("Novo perfil: digite o nome e Enter", theme.text3)
            };
            c.text(
                c.fonts.small,
                shown,
                Rect::new(field.x + 8.0, field.y, (field.w - 16.0).max(0.0), field.h),
                color,
                Align::Left,
            );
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
    if rect.h <= 0.0 {
        return HitTarget::None;
    }
    let (lay, pl) = layout_profiles(rect, state, theme, state.panel_scroll.offset.max(0.0));
    for sl in lay.into_iter().chain(std::iter::once(pl)) {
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
            SettingControl::Choice { options: &["Koi", "Vivaldi", "Quente", "Sumi", "Washi"], selected: 1 }
        );
        assert_eq!(
            item(&secs, "Aparência", "Densidade").control,
            SettingControl::Choice { options: &["Confortável", "Compacta"], selected: 0 }
        );
        assert!(matches!(
            item(&secs, "Aparência", "Cor de destaque").control,
            SettingControl::Swatches { colors, selected: Some(8) } if colors == ACCENTS
        ));
        assert_eq!(
            item(&secs, "Privacidade", "Bloqueador").control,
            SettingControl::Choice { options: &["Anúncios", "Rastreadores", "Desligado"], selected: 0 }
        );
        assert_eq!(item(&secs, "Privacidade", "Limpar ao fechar").control, SettingControl::Toggle(false));
        assert_eq!(item(&secs, "Privacidade", "Só HTTPS").control, SettingControl::Toggle(false));
        assert_eq!(
            item(&secs, "Aparência", "Contraste").control,
            SettingControl::Choice { options: &["Normal", "Alto"], selected: 0 }
        );
        assert_eq!(
            item(&secs, "Rede", "Proxy").control,
            SettingControl::Choice { options: &["Sistema", "Sem proxy"], selected: 0 }
        );
        assert_eq!(item(&secs, "Rede", "Downloads paralelos").control, SettingControl::Toggle(true));
        assert_eq!(item(&secs, "IA", "Provedor de IA").control, SettingControl::Choice {
            options: &["Desligado", "OpenAI", "Anthropic", "Ollama", "Local"],
            selected: 0,
        });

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
            SettingControl::Choice { options: &["Koi", "Vivaldi", "Quente", "Sumi", "Washi"], selected: 2 }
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
            SettingControl::Swatches { colors: ACCENTS, selected: Some(4) }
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

    #[test]
    fn profile_rows_follow_settings_rows_and_map_to_profile_actions() {
        let (mut state, theme, rect) = fixture("ads", Theme::vivaldi_dark());
        let base = profile_row_base();
        assert_eq!(base, 16);
        assert_eq!(
            profile_rows(&state),
            vec![ProfileRow::Open("default".into()), ProfileRow::CopyDefault, ProfileRow::Create]
        );
        let (_, pl) = layout_profiles(rect, &state, &theme, 0.0);
        assert_eq!(pl.rows.len(), 3);
        assert_eq!(pl.rows[0].0, base);
        let (x, y) = (pl.rows[0].1.x + 20.0, pl.rows[0].1.y + 10.0);
        assert_eq!(hit_test(rect, &state, &theme, x, y), HitTarget::PanelItem(base));
        assert_eq!(profile_action_at(&state, base), Some(ProfileRow::Open("default".into())));
        assert_eq!(profile_action_at(&state, base + 1), Some(ProfileRow::CopyDefault));
        assert_eq!(profile_action_at(&state, base + 2), Some(ProfileRow::Create));
        assert!(is_profile_create_row(&state, &HitTarget::PanelItem(base + 2)));
        assert_eq!(profile_action_at(&state, base + 3), None);
        assert!(content_height(&state, &theme, rect) > pl.card.bottom() - rect.y);

        state.profile = crate::profiles::default_view(false);
        state.profile.slug = "trabalho".into();
        state.profile.name = "Trabalho".into();
        state.profile.initials = "T".into();
        state.profile.color = "#ef7d42".into();
        state.profile.is_default = false;
        state.profile.active = true;
        state.profiles.push(state.profile.clone());
        assert_eq!(
            profile_rows(&state),
            vec![
                ProfileRow::Open("default".into()),
                ProfileRow::Open("trabalho".into()),
                ProfileRow::Rename("trabalho".into()),
                ProfileRow::CycleColor,
                ProfileRow::CopyDefault,
                ProfileRow::Create
            ]
        );
        assert_eq!(profile_action_at(&state, base + 3), Some(ProfileRow::CycleColor));
        let tall = Rect::new(rect.x, rect.y, rect.w, 900.0);
        let (_, pl) = layout_profiles(tall, &state, &theme, 0.0);
        let (x, y) = (pl.rows[3].1.x + 20.0, pl.rows[3].1.y + 10.0);
        assert_eq!(hit_test(tall, &state, &theme, x, y), HitTarget::PanelItem(base + 3));

        // Another (non-active) named profile gets rename and remove rows; the active one cannot be removed.
        let mut other = state.profiles[1].clone();
        other.slug = "estudos".into();
        other.name = "Estudos".into();
        other.initials = "E".into();
        other.active = false;
        state.profiles.push(other);
        assert!(profile_rows(&state).contains(&ProfileRow::Remove("estudos".into())));
        assert!(!profile_rows(&state).contains(&ProfileRow::Remove("trabalho".into())));
        assert_eq!(profile_action_at(&state, base + 3), Some(ProfileRow::Rename("trabalho".into())));
        assert_eq!(profile_action_at(&state, base + 4), Some(ProfileRow::Rename("estudos".into())));
        assert_eq!(profile_action_at(&state, base + 5), Some(ProfileRow::Remove("estudos".into())));
    }

    #[test]
    fn every_row_cycles_to_a_persisted_setting() {
        let theme = Theme::vivaldi_dark();
        let state = ChromeState::default();
        let keys = [
            "themeStyle",
            "density",
            "accent",
            "contrast",
            "adblock",
            "clearOnClose",
            "httpsOnly",
            "proxyMode",
            "parallelDownloads",
            "aiProvider",
            "visualMods",
            "visualMods",
            "visualMods",
            "visualMods",
            "visualMods",
        ];
        for (idx, expected) in keys.iter().enumerate() {
            let edit = edit_at(&state, &theme, idx).expect("edit for row");
            assert_eq!(edit.key, *expected, "row {idx}");
            assert!(!edit.value.is_string() || !edit.value.as_str().unwrap_or("").is_empty());
            assert_ne!(edit.value, serde_json::Value::Null, "row {idx}");
        }
        assert_eq!(edit_at(&state, &theme, keys.len()), None);

        let e = edit_at(&state, &theme, 0).unwrap();
        assert_eq!(e.value, serde_json::json!("warm"));
        let e = edit_at(&state, &theme, 2).unwrap();
        assert_eq!(e.value, serde_json::json!(ACCENTS[0]));
        let e = edit_at(&state, &theme, 3).unwrap();
        assert_eq!(e.value, serde_json::json!("high"));
        let e = edit_at(&state, &theme, 5).unwrap();
        assert_eq!(e.value["enabled"], serde_json::json!(true));
        let e = edit_at(&state, &theme, 7).unwrap();
        assert_eq!(e.value, serde_json::json!("none"));
        let e = edit_at(&state, &theme, 9).unwrap();
        assert_eq!(e.value["kind"], serde_json::json!("openai"));
        let e = edit_at(&state, &theme, 10).unwrap();
        assert_eq!(e.value[MOD_NAMES[0]], serde_json::json!(true));
        assert_eq!(e.value[MOD_NAMES[1]], serde_json::json!(false));
    }

    #[test]
    fn sections_reflect_persisted_state() {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        state.https_only = true;
        state.clear_on_close = true;
        state.proxy_mode = 1;
        state.parallel_downloads = false;
        state.ai_provider = 2;
        state.agent_mode = true;
        state.mods[1] = true;
        state.mods[3] = true;
        let secs = sections(&state, &theme);
        assert_eq!(item(&secs, "Privacidade", "Limpar ao fechar").control, SettingControl::Toggle(true));
        assert_eq!(item(&secs, "Privacidade", "Só HTTPS").control, SettingControl::Toggle(true));
        assert_eq!(
            item(&secs, "Rede", "Proxy").control,
            SettingControl::Choice { options: &["Sistema", "Sem proxy"], selected: 1 }
        );
        assert_eq!(item(&secs, "Rede", "Downloads paralelos").control, SettingControl::Toggle(false));
        assert_eq!(
            item(&secs, "IA", "Provedor de IA").control,
            SettingControl::Choice {
                options: &["Desligado", "OpenAI", "Anthropic", "Ollama", "Local"],
                selected: 2,
            }
        );
        assert!(secs.iter().all(|s| s.items.iter().all(|i| i.label != "Modo agente")), "hidden in v1");
        let mods = secs.iter().find(|s| s.title == "Mods visuais").unwrap();
        assert_eq!(mods.items[1].control, SettingControl::Toggle(true));
        assert_eq!(mods.items[3].control, SettingControl::Toggle(true));
        assert_eq!(mods.items[0].control, SettingControl::Toggle(false));
    }

    #[test]
    fn sumi_and_washi_show_their_own_swatches_with_hanko_first() {
        let state = ChromeState::default();
        for (theme, list) in [(Theme::sumi_dark(), SUMI_ACCENTS), (Theme::washi_light(), WASHI_ACCENTS)] {
            let secs = sections(&state, &theme);
            assert_eq!(
                item(&secs, "Aparência", "Cor de destaque").control,
                SettingControl::Swatches { colors: list, selected: Some(0) }
            );
        }
    }

    #[test]
    fn theme_row_cycles_through_sumi_and_washi() {
        let state = ChromeState::default();
        let next = |theme: &Theme| edit_at(&state, theme, 0).unwrap().value;
        assert_eq!(next(&Theme::warm_dark()), serde_json::json!("sumi"));
        assert_eq!(next(&Theme::sumi_dark()), serde_json::json!("washi"));
        assert_eq!(next(&Theme::washi_light()), serde_json::json!("koi"));
        assert_eq!(next(&Theme::washi_light().high_contrast()), serde_json::json!("koi"));
        // The accent row must not get stuck on the value Sumi/Washi ignore.
        let accent = edit_at(&state, &Theme::sumi_dark(), 2).unwrap().value;
        assert_eq!(accent, serde_json::json!(SUMI_ACCENTS[1]));
    }

    #[test]
    fn koi_is_the_default_theme_choice_and_cycles_to_vivaldi() {
        let theme = Theme::koi_dark();
        let state = ChromeState::default();
        let secs = sections(&state, &theme);
        assert_eq!(
            item(&secs, "Aparência", "Estilo do tema").control,
            SettingControl::Choice { options: &["Koi", "Vivaldi", "Quente", "Sumi", "Washi"], selected: 0 }
        );
        assert_eq!(
            item(&secs, "Aparência", "Cor de destaque").control,
            SettingControl::Swatches { colors: ACCENTS, selected: Some(0) }
        );
        let edit = edit_at(&state, &theme, 0).unwrap();
        assert_eq!(edit.key, "themeStyle");
        assert_eq!(edit.value, serde_json::json!("vivaldi"));
    }

    #[test]
    fn settings_scroll_shifts_hit_test_and_clips_outside_rows() {
        let (mut state, theme, rect) = fixture("ads", Theme::vivaldi_dark());
        let secs = sections(&state, &theme);
        let lay = layout_scrolled(rect, &secs, 0.0);
        let first_row = lay[0].rows[0].1;
        let (cx, cy) = (first_row.x + first_row.w / 2.0, first_row.y + first_row.h / 2.0);
        assert_eq!(hit_test(rect, &state, &theme, cx, cy), HitTarget::PanelItem(0));

        // Scroll the first row partly above the top edge: it stays hit-testable
        // only inside the visible clipped part.
        let scroll = first_row.y - rect.y + 4.0;
        state.panel_scroll.offset = scroll;
        let scrolled = layout_scrolled(rect, &secs, scroll);
        let row = scrolled[0].rows[0].1;
        assert!(row.y < rect.y && row.bottom() > rect.y);
        assert_eq!(hit_test(rect, &state, &theme, cx, rect.y + 2.0), HitTarget::PanelItem(0));
        assert_eq!(hit_test(rect, &state, &theme, cx, row.y + 2.0), HitTarget::None);

        let content = content_height(&state, &theme, rect);
        assert!(content > 0.0);
    }
}
