//! The global stealth switch and the user's acceptance of the responsibility notice
//! (docs/OBSCURA-STEALTH.md). Stealth is off by default. It turns on only after the user ticked
//! the box for the notice text in force, and the date and the version of that text are saved
//! locally. When the text changes (`NOTICE_VERSION` goes up) the acceptance no longer counts:
//! stealth stays off until the user accepts the new text. The state lives in its own file, not in
//! `settings.json`, so only this module's checks can switch stealth on.

use serde::{Deserialize, Serialize};

const FILE: &str = "obscura-consent.json";

/// Raise this whenever `NOTICE_TEXT` changes. A test fails if the text changes without it.
pub const NOTICE_VERSION: u32 = 1;

pub const NOTICE_TEXT: &str = concat!(
    "Modo stealth do Obscura\n",
    "\n",
    "Ao ligar este modo, o agente de pesquisa passa a usar o recurso de stealth do Obscura em todos os sites.\n",
    "\n",
    "- O uso é de responsabilidade sua.\n",
    "- O uso pode violar os termos de uso de sites.\n",
    "- O projeto Godri não se responsabiliza pelo que acontecer.\n",
    "- O stealth não garante acesso: sites ainda podem bloquear o agente.\n",
    "\n",
    "Estes limites continuam valendo com o modo ligado: o agente só lê páginas e devolve texto. Ele não preenche formulários, não faz login, não baixa arquivos, não lê arquivos locais, cookies nem o seu perfil, e não muda configurações. Ele não resolve CAPTCHA (para e avisa você) e espaça as requisições por site. O log guarda só o host e a hora de cada acesso, e \"limpar histórico\" o apaga.",
);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StealthState {
    notice_version: Option<u32>,
    accepted_at: Option<String>,
    enabled: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConsentError {
    /// Stealth cannot turn on: the current notice was not accepted.
    NeedsNotice,
}

impl StealthState {
    /// True when the user has not accepted the notice text in force.
    pub fn needs_notice(&self) -> bool {
        self.notice_version != Some(NOTICE_VERSION)
    }

    /// Stealth is on for the next task: switched on and accepted for the current text.
    pub fn effective(&self) -> bool {
        self.enabled && !self.needs_notice()
    }

    /// The switch the UI shows.
    pub fn enabled(&self) -> bool {
        self.effective()
    }

    #[cfg(test)]
    pub fn accepted_at(&self) -> Option<&str> {
        self.accepted_at.as_deref()
    }

    /// Turns stealth on or off. Turning it on needs the current notice accepted: either saved
    /// already, or `accepted_version` (the version the user ticked the box for) is the current one.
    pub fn set(&mut self, on: bool, accepted_version: Option<u32>, now_unix: i64) -> Result<(), ConsentError> {
        if !on {
            self.enabled = false;
            return Ok(());
        }
        if self.needs_notice() {
            if accepted_version != Some(NOTICE_VERSION) {
                return Err(ConsentError::NeedsNotice);
            }
            self.notice_version = Some(NOTICE_VERSION);
            self.accepted_at = Some(crate::agent::log::iso_utc(now_unix));
        }
        self.enabled = true;
        Ok(())
    }
}

pub fn load() -> StealthState {
    crate::store::load(FILE).unwrap_or_default()
}

pub fn save(state: &StealthState) {
    crate::store::save(FILE, state);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SHA-256 of `NOTICE_TEXT`. If this fails, the text changed: raise `NOTICE_VERSION` and update this.
    const NOTICE_FINGERPRINT: &str = "54bdbb6fb88293af1d8a1b3202bfa0373d9078c657a5020b8e95413e95b10d03";

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn the_notice_text_cannot_change_without_a_new_version() {
        let got = hex(&crate::sha256::hash(NOTICE_TEXT.as_bytes()).unwrap());
        assert_eq!(got, NOTICE_FINGERPRINT, "the notice text changed: raise NOTICE_VERSION (new acceptance) and update the fingerprint");
    }

    #[test]
    fn the_notice_names_the_three_responsibilities() {
        for needle in ["responsabilidade sua", "termos de uso", "não se responsabiliza"] {
            assert!(NOTICE_TEXT.contains(needle), "{needle}");
        }
    }

    #[test]
    fn off_by_default() {
        let state = StealthState::default();
        assert!(!state.effective());
        assert!(state.needs_notice());
    }

    #[test]
    fn it_does_not_turn_on_without_the_accepted_notice() {
        let mut state = StealthState::default();
        assert_eq!(state.set(true, None, 0), Err(ConsentError::NeedsNotice));
        assert_eq!(state.set(true, Some(NOTICE_VERSION + 1), 0), Err(ConsentError::NeedsNotice));
        assert_eq!(state.set(true, Some(0), 0), Err(ConsentError::NeedsNotice));
        assert!(!state.effective());
        assert_eq!(state, StealthState::default());
    }

    #[test]
    fn accepting_records_the_date_and_the_text_version() {
        let mut state = StealthState::default();
        state.set(true, Some(NOTICE_VERSION), 1_765_195_200).unwrap();
        assert!(state.effective());
        assert_eq!(state.accepted_at(), Some("2025-12-08T12:00:00Z"));
        let saved = serde_json::to_value(&state).unwrap();
        assert_eq!(saved["noticeVersion"], NOTICE_VERSION);
        assert_eq!(saved["acceptedAt"], "2025-12-08T12:00:00Z");
    }

    #[test]
    fn once_accepted_it_toggles_without_asking_again() {
        let mut state = StealthState::default();
        state.set(true, Some(NOTICE_VERSION), 100).unwrap();
        state.set(false, None, 200).unwrap();
        assert!(!state.effective());
        state.set(true, None, 300).unwrap();
        assert!(state.effective());
        assert_eq!(state.accepted_at(), Some("1970-01-01T00:01:40Z"), "the first acceptance date is kept");
    }

    #[test]
    fn a_changed_notice_switches_stealth_off_until_it_is_accepted_again() {
        let old: StealthState = serde_json::from_str(r#"{"noticeVersion":0,"acceptedAt":"2020-01-01T00:00:00Z","enabled":true}"#).unwrap();
        assert!(old.needs_notice());
        assert!(!old.effective(), "an old acceptance does not count");
        assert!(!old.enabled());
        let mut state = old;
        assert_eq!(state.set(true, None, 0), Err(ConsentError::NeedsNotice));
        state.set(true, Some(NOTICE_VERSION), 5).unwrap();
        assert!(state.effective());
    }

    #[test]
    fn a_damaged_or_hand_edited_file_never_turns_stealth_on() {
        assert!(!serde_json::from_str::<StealthState>(r#"{"enabled":true}"#).unwrap().effective());
        assert!(serde_json::from_str::<StealthState>("garbage").is_err());
    }

    #[test]
    fn prop_stealth_state_requires_current_notice_version() {
        crate::proptest::check("obscura_consent_invariants", 0x119_0013, 300, |rng| {
            let mut state = StealthState::default();
            for _ in 0..8 {
                let on = rng.gen_bool();
                let ver = match rng.gen_range(4) {
                    0 => None,
                    1 => Some(0),
                    2 => Some(NOTICE_VERSION),
                    _ => Some(NOTICE_VERSION + 1 + rng.next_u32() % 10),
                };
                let prev_accepted = !state.needs_notice();
                let res = state.set(on, ver, rng.next_u32() as i64);
                if on && !prev_accepted && ver != Some(NOTICE_VERSION) {
                    if res != Err(ConsentError::NeedsNotice) || state.effective() {
                        return Err("stealth turned on without current notice acceptance".into());
                    }
                }
            }
            let forged_ver = NOTICE_VERSION.wrapping_add(1 + (rng.next_u32() % 100));
            let forged = serde_json::json!({"noticeVersion": forged_ver, "enabled": true}).to_string();
            let parsed: StealthState = serde_json::from_str(&forged).unwrap();
            if parsed.effective() {
                return Err("forged noticeVersion became effective".into());
            }
            Ok(())
        });
    }
}
