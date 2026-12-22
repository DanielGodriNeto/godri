//! Profile rows of the settings panel: model, row hit mapping and row painting.

use super::canvas::{Align, Canvas, Rect};
use super::settings::MOD_NAMES;
use super::theme::{parse_hex, Theme};
use super::{ChromeState, HitTarget};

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

pub(super) fn draw_profile_row(c: &Canvas<'_>, row: Rect, state: &ChromeState, kind: &ProfileRow, theme: &Theme) {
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
