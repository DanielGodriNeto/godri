//! Profile rows of the settings panel: model, row hit mapping and row painting.

use super::settings::MOD_NAMES;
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
