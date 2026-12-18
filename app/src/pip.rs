//! Picture-in-Picture of a video in the active tab (PG-38). Chromium only: a page script
//! toggles `requestPictureInPicture`/`exitPictureInPicture`; this module decides whether the
//! active tab may use it and turns the page's answer into trusted JSON for the UI.

use serde::Serialize;

use crate::engine::EngineKind;

pub const UNAVAILABLE: &str = "Picture-in-Picture só funciona em abas Chromium abertas. Troque o motor da aba.";
pub const INTERNAL: &str = "Páginas internas não têm vídeo para o Picture-in-Picture.";
pub const AGENT: &str = "Picture-in-Picture não funciona em abas de agente; use uma aba Chromium normal.";
pub const HIBERNATED: &str = "A aba está hibernada; abra a página para usar o Picture-in-Picture.";
pub const NO_TAB: &str = "Abra uma página com vídeo em uma aba Chromium para usar o Picture-in-Picture.";
/// How many times the poll script is tried after the page started the PiP request (about 3 s).
pub const MAX_POLLS: u32 = 25;
/// Delay between poll scripts, in milliseconds.
pub const POLL_MS: u64 = 120;

/// The active tab as the gate sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabFacts {
    pub internal: bool,
    pub agent: bool,
    pub hibernated: bool,
    pub engine: Option<EngineKind>,
}

/// Why the tab cannot use Picture-in-Picture, or `None` when it can.
pub fn refusal(_tab: Option<TabFacts>) -> Option<&'static str> {
    todo!()
}

/// What the page answered (sanitized).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub status: &'static str,
    pub detail: Option<String>,
}

/// JSON sent to `window.godri.onPictureInPicture`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Reply {
    pub status: &'static str,
    pub message: String,
}

/// Script run in the page: toggles PiP and starts the promise; the answer is stored in
/// `window.__godriPip` and read by `POLL`.
pub const SCRIPT: &str = "";
/// Script that reads the settled answer of `SCRIPT`.
pub const POLL: &str = "";

/// Reads the page's answer, keeping only the known statuses and a short, plain reason.
pub fn parse(_json: &str) -> Outcome {
    todo!()
}

/// User-facing reply for a settled outcome.
pub fn reply(_outcome: &Outcome) -> Reply {
    todo!()
}

/// The reply used when the page never settled the request in time.
pub fn timeout_reply() -> Reply {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_toggles_picture_in_picture_and_polls_the_result() {
        assert!(SCRIPT.contains("pictureInPictureEnabled"), "{SCRIPT}");
        assert!(SCRIPT.contains("pictureInPictureElement"), "{SCRIPT}");
        assert!(SCRIPT.contains("exitPictureInPicture"), "{SCRIPT}");
        assert!(SCRIPT.contains("requestPictureInPicture"), "{SCRIPT}");
        assert!(SCRIPT.contains("querySelectorAll('video')"), "{SCRIPT}");
        assert!(SCRIPT.contains("__godriPip"), "{SCRIPT}");
        assert!(POLL.contains("__godriPip"), "{POLL}");
        assert!(!SCRIPT.contains("</script"), "script cannot break out of an embed");
    }

    #[test]
    fn refusal_matrix_covers_every_tab_kind() {
        assert!(refusal(None).is_some());
        let web = TabFacts { internal: false, agent: false, hibernated: false, engine: Some(EngineKind::Chromium) };
        assert_eq!(refusal(Some(web)), None);
        let servo = TabFacts { engine: Some(EngineKind::Servo), ..web };
        assert!(refusal(Some(servo)).unwrap().contains("Chromium"));
        let internal = TabFacts { internal: true, hibernated: true, engine: None, ..web };
        assert!(refusal(Some(internal)).unwrap().contains("internas"));
        let agent = TabFacts { agent: true, ..web };
        assert!(refusal(Some(agent)).unwrap().contains("agente"));
        let hibernated = TabFacts { hibernated: true, engine: None, ..web };
        assert!(refusal(Some(hibernated)).unwrap().contains("hibernada"));
        let gone = TabFacts { engine: None, ..web };
        assert!(refusal(Some(gone)).unwrap().contains("hibernada"));
    }

    #[test]
    fn parse_keeps_only_known_statuses_and_plain_short_errors() {
        assert_eq!(parse(r#"{"status":"entered"}"#), Outcome { status: "entered", detail: None });
        assert_eq!(parse(r#"{"status":"exited"}"#).status, "exited");
        assert_eq!(parse(r#"{"status":"no-video"}"#).status, "no-video");
        assert_eq!(parse(r#"{"status":"unsupported"}"#).status, "unsupported");
        assert_eq!(parse(r#"{"status":"pending"}"#).status, "pending");
        let bad = parse(r#"{"status":"error","message":"NotAllowedError"}""#);
        assert_eq!(bad.status, "error");
        assert_eq!(bad.detail.as_deref(), Some("NotAllowedError"));
        let long = parse(&format!(r#"{{"status":"error","message":"{}"}}"#, "x".repeat(500)));
        assert_eq!(long.status, "error");
        assert!(long.detail.unwrap().len() <= 200);
        let weird = parse(r#"{"status":"<script>","message":"a\nb"}"#);
        assert_eq!(weird.status, "error");
        assert_eq!(parse("").status, "error");
        assert_eq!(parse("not json").status, "error");
        assert_eq!(parse("[]").status, "error");
    }

    #[test]
    fn replies_are_clear_messages_per_outcome() {
        let entered = reply(&Outcome { status: "entered", detail: None });
        assert_eq!(entered.status, "entered");
        assert!(entered.message.contains("ativado"));
        let exited = reply(&Outcome { status: "exited", detail: None });
        assert!(exited.message.contains("encerrado"));
        let none = reply(&Outcome { status: "no-video", detail: None });
        assert!(none.message.contains("Nenhum vídeo"));
        let unsupported = reply(&Outcome { status: "unsupported", detail: None });
        assert!(unsupported.message.contains("não") || unsupported.message.contains("Picture-in-Picture"));
        let blocked = reply(&Outcome { status: "error", detail: Some("NotAllowedError".into()) });
        assert!(blocked.message.contains("permitiu") || blocked.message.contains("interaja"));
        let other = reply(&Outcome { status: "error", detail: Some("InvalidStateError".into()) });
        assert!(other.message.contains("InvalidStateError"));
        let timeout = timeout_reply();
        assert_eq!(timeout.status, "error");
        assert!(timeout.message.contains("tempo") || timeout.message.contains("respondeu"));
        let json = serde_json::to_value(&entered).unwrap();
        assert_eq!(json["status"], "entered");
        assert!(json["message"].as_str().unwrap().len() > 3);
    }
}
