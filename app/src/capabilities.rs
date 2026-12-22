//! Which engine supports each user-facing action (#106). Pure table, no I/O: the state
//! sends it to the UI, which disables unsupported items with a short reason and
//! "Abrir no Chromium" (same pattern as `site_actions::SCRIPTS_CHROMIUM_ONLY`).

use serde::Serialize;

use crate::engine::EngineKind;

/// One action whose support depends on the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Translate,
    Print,
    SavePdf,
    Mute,
    MobileLayout,
    Passwords,
    UnsentForm,
}

impl Capability {
    pub const ALL: [Capability; 7] = [
        Capability::Translate,
        Capability::Print,
        Capability::SavePdf,
        Capability::Mute,
        Capability::MobileLayout,
        Capability::Passwords,
        Capability::UnsentForm,
    ];

    /// The JSON key the UI reads in `state.capabilities.<engine>`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Translate => "translate",
            Self::Print => "print",
            Self::SavePdf => "savePdf",
            Self::Mute => "mute",
            Self::MobileLayout => "mobileLayout",
            Self::Passwords => "passwords",
            Self::UnsentForm => "unsentForm",
        }
    }

    /// Short explanation shown next to the disabled item.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Translate => "Traduzir só funciona em abas Chromium.",
            Self::Print => "Imprimir só funciona em abas Chromium.",
            Self::SavePdf => "Salvar PDF só funciona em abas Chromium.",
            Self::Mute => "Silenciar só funciona em abas Chromium.",
            Self::MobileLayout => "Layout de celular só funciona em abas Chromium.",
            Self::Passwords => "Salvar senhas só funciona em abas Chromium.",
            Self::UnsentForm => "O aviso de formulário não enviado só funciona em abas Chromium.",
        }
    }
}

/// The capability table: Chromium supports all of them; Servo supports none.
pub fn supports(engine: EngineKind, capability: Capability) -> bool {
    match (engine, capability) {
        (EngineKind::Chromium, _) => true,
        (EngineKind::Servo, Capability::Translate | Capability::Print | Capability::SavePdf) => false,
        (EngineKind::Servo, Capability::Mute | Capability::MobileLayout | Capability::Passwords) => false,
        (EngineKind::Servo, Capability::UnsentForm) => false,
    }
}

/// Flags for one engine, serialized to the UI (`state.capabilities.<engine>`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub translate: bool,
    pub print: bool,
    pub save_pdf: bool,
    pub mute: bool,
    pub mobile_layout: bool,
    pub passwords: bool,
    pub unsent_form: bool,
}

impl Capabilities {
    pub fn of(engine: EngineKind) -> Self {
        Self {
            translate: supports(engine, Capability::Translate),
            print: supports(engine, Capability::Print),
            save_pdf: supports(engine, Capability::SavePdf),
            mute: supports(engine, Capability::Mute),
            mobile_layout: supports(engine, Capability::MobileLayout),
            passwords: supports(engine, Capability::Passwords),
            unsent_form: supports(engine, Capability::UnsentForm),
        }
    }

    pub fn allows(&self, capability: Capability) -> bool {
        match capability {
            Capability::Translate => self.translate,
            Capability::Print => self.print,
            Capability::SavePdf => self.save_pdf,
            Capability::Mute => self.mute,
            Capability::MobileLayout => self.mobile_layout,
            Capability::Passwords => self.passwords,
            Capability::UnsentForm => self.unsent_form,
        }
    }
}

/// The table per engine sent in the state, so the UI can check any tab (the tab menu
/// opens for background tabs too).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CapabilityTable {
    pub chromium: Capabilities,
    pub servo: Capabilities,
}

/// Builds the table from `supports`.
pub fn table() -> CapabilityTable {
    CapabilityTable { chromium: Capabilities::of(EngineKind::Chromium), servo: Capabilities::of(EngineKind::Servo) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servo_disables_print_translate_and_mute_with_a_hint() {
        let servo = Capabilities::of(EngineKind::Servo);
        for cap in [Capability::Print, Capability::Translate, Capability::Mute] {
            assert!(!servo.allows(cap), "{cap:?}");
            assert!(!supports(EngineKind::Servo, cap), "{cap:?}");
            assert!(cap.hint().contains("Chromium"), "{cap:?}: {}", cap.hint());
        }
        for cap in Capability::ALL {
            assert!(!servo.allows(cap), "{cap:?}");
            assert!(cap.hint().contains("Chromium"), "{cap:?}: {}", cap.hint());
        }
    }

    #[test]
    fn chromium_keeps_every_capability() {
        let chromium = Capabilities::of(EngineKind::Chromium);
        for cap in Capability::ALL {
            assert!(chromium.allows(cap), "{cap:?}");
            assert!(supports(EngineKind::Chromium, cap), "{cap:?}");
        }
    }

    #[test]
    fn the_table_serializes_one_set_of_keys_per_engine() {
        let json = serde_json::to_value(table()).unwrap();
        assert_eq!(json["chromium"]["print"], true);
        assert_eq!(json["chromium"]["translate"], true);
        assert_eq!(json["chromium"]["savePdf"], true);
        assert_eq!(json["chromium"]["mute"], true);
        assert_eq!(json["chromium"]["mobileLayout"], true);
        assert_eq!(json["chromium"]["passwords"], true);
        assert_eq!(json["chromium"]["unsentForm"], true);
        for cap in Capability::ALL {
            assert_eq!(json["servo"][cap.key()], false, "{}", cap.key());
            assert!(json["chromium"].get(cap.key()).is_some(), "{}", cap.key());
            assert!(json["servo"].get(cap.key()).is_some(), "{}", cap.key());
        }
    }
}
