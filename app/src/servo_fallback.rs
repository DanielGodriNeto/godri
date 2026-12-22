//! When a page loaded in Servo shows signs that it will not work there, the tab moves to
//! Chromium. The page is probed once after it loads; this module holds the probe script and
//! the pure decision, so both are tested without an engine.
//!
//! Definite failures move the tab at once (`verdict`). Soft signals (a script error on a page
//! with almost no readable text, or a load that never finishes) only offer "Abrir no Chromium"
//! (`suggestion` / `stalled`); they never switch the tab on their own.

use std::time::Duration;

use serde::Deserialize;

/// Returns the JSON of a `Probe` for the loaded page. `visible` counts what a person could see
/// (text, images, canvas, video, frames, svg, inputs). `mse_videos` counts video elements with
/// no source, which a page fills through Media Source Extensions. For non-HTML documents only,
/// a synchronous same-origin HEAD reads `Content-Disposition` (Servo has no download handler
/// and its delegate exposes no response headers).
pub const PROBE_SCRIPT: &str = "(function(){var t=document.body?document.body.innerText:'',e=window.__godriErrors||0;\
var v=document.querySelectorAll('video'),m=0;\
for(var i=0;i<v.length;i++){if(!v[i].getAttribute('src')&&!v[i].querySelector('source'))m++;}\
var ct=document.contentType||'',cd='';\
if(ct.toLowerCase().indexOf('html')<0){try{var x=new XMLHttpRequest();\
x.open('HEAD',location.href,false);x.send();\
cd=x.getResponseHeader('Content-Disposition')||'';}catch(e){}}\
return JSON.stringify({visible:t.trim().length+document.images.length\
+document.querySelectorAll('canvas,video,iframe,svg,input').length,\
mse_videos:m,has_mse:typeof MediaSource!=='undefined',text:t.slice(0,2000),\
content_type:ct,content_disposition:cd,script_errors:e});})()";

/// Installs an uncaught-error counter on the page. Evaluated at HeadParsed, so errors thrown
/// by scripts parsed after the head are counted; errors before that are not seen.
pub const ERROR_HOOK_SCRIPT: &str = "(function(){if(typeof window.__godriErrors==='undefined'){\
window.__godriErrors=0;window.addEventListener('error',function(){window.__godriErrors++;},true);}})()";

/// What the probe saw on the page.
#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct Probe {
    pub visible: u32,
    pub mse_videos: u32,
    pub has_mse: bool,
    pub text: String,
    #[serde(default)]
    pub content_disposition: String,
    #[serde(default)]
    pub script_errors: u32,
}

/// Whether a `Content-Disposition` value marks a file download, e.g. `attachment; filename="x"`.
fn is_attachment(header: &str) -> bool {
    header.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("attachment")
}

/// Sentences a site shows when it turns a browser away, lower case.
const REFUSALS: &[&str] = &[
    "your browser isn't supported",
    "your browser is not supported",
    "unsupported browser",
    "works with mozilla firefox",
    "works with google chrome",
    "navegador não suportado",
    "navegador não é suportado",
    "seu navegador não é compatível",
];

/// What a player says when it cannot play; trusted on long pages when a video with no
/// source sits beside it.
const VIDEO_REFUSAL: &str = "your browser can't play this video";

/// A page with more text than this is an article or an app, not a "your browser is not
/// supported" wall; a phrase on it is only a mention. The probe text holds 2000 characters.
const WALL_MAX_CHARS: usize = 1500;

/// Reads the probe's JSON; `None` for anything that is not one.
pub fn parse(json: &str) -> Option<Probe> {
    serde_json::from_str(json).ok()
}

/// Why this page cannot stay in Servo, as the end of "O Servo ... em <site>"; `None` when it
/// looks fine. Blank comes first, then a site that refuses the browser, then video the page
/// can only play through an API Servo lacks.
pub fn verdict(probe: &Probe) -> Option<&'static str> {
    if is_attachment(&probe.content_disposition) {
        return Some("não baixa arquivos");
    }
    if probe.visible == 0 {
        return Some("abriu em branco");
    }
    let text = probe.text.to_lowercase();
    let short = text.chars().count() <= WALL_MAX_CHARS;
    let refused = REFUSALS.iter().any(|phrase| text.contains(phrase));
    let video_refused = probe.mse_videos > 0 && text.contains(VIDEO_REFUSAL);
    if (refused && short) || video_refused {
        return Some("não foi aceito");
    }
    if probe.mse_videos > 0 && !probe.has_mse {
        return Some("não toca vídeo");
    }
    None
}

/// More readable text than this means a script error did not break the page, so it is not worth
/// offering another engine (conservative: false positives never interrupt reading).
const SCRIPT_ERROR_MAX_TEXT: usize = 200;

/// A load that has not completed after this long is treated as stuck and offered Chromium.
pub const HANG_AFTER: Duration = Duration::from_secs(20);

/// The reason shown when a load never completes; never applied automatically.
pub const HANG_REASON: &str = "não terminou de carregar";

/// True once a load passed `HANG_AFTER`.
pub fn stalled(elapsed: Duration) -> bool {
    elapsed >= HANG_AFTER
}

/// Why this page may be broken and Chromium is worth offering, without switching the tab.
/// `None` when `verdict` already moves it, when the page has readable text, or when it looks fine.
pub fn suggestion(probe: &Probe) -> Option<&'static str> {
    if verdict(probe).is_some() {
        return None;
    }
    let short = probe.text.trim().chars().count() < SCRIPT_ERROR_MAX_TEXT;
    (probe.script_errors > 0 && short).then_some("teve erro de script")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(visible: u32, mse_videos: u32, has_mse: bool, text: &str) -> Probe {
        Probe { visible, mse_videos, has_mse, text: text.into(), content_disposition: String::new(), script_errors: 0 }
    }

    fn with_disposition(header: &str) -> Probe {
        Probe { content_disposition: header.into(), ..probe(120, 0, false, "Example Domain") }
    }

    #[test]
    fn a_normal_page_stays() {
        assert_eq!(verdict(&probe(120, 0, false, "Example Domain")), None);
        assert_eq!(verdict(&probe(120, 0, true, "Example Domain")), None);
    }

    #[test]
    fn a_blank_page_falls() {
        assert_eq!(verdict(&probe(0, 0, true, "")), Some("abriu em branco"));
    }

    #[test]
    fn a_site_that_turns_the_browser_away_falls() {
        let whatsapp = "WhatsApp works with Mozilla Firefox 115+. Update your browser";
        assert_eq!(verdict(&probe(30, 0, true, whatsapp)), Some("não foi aceito"));
        let youtube = "Your browser can't play this video. Learn more";
        assert_eq!(verdict(&probe(30, 1, true, youtube)), Some("não foi aceito"));
        assert_eq!(verdict(&probe(30, 0, true, "NAVEGADOR NÃO SUPORTADO")), Some("não foi aceito"));
    }

    #[test]
    fn a_player_with_no_media_source_falls_but_plain_video_stays() {
        assert_eq!(verdict(&probe(50, 1, false, "Watch")), Some("não toca vídeo"));
        assert_eq!(verdict(&probe(50, 1, true, "Watch")), None);
        assert_eq!(verdict(&probe(50, 0, false, "Watch")), None);
    }

    #[test]
    fn a_long_page_that_mentions_the_phrases_stays() {
        let article = format!("{} unsupported browser {}", "word ".repeat(400), "text ".repeat(100));
        assert_eq!(verdict(&probe(500, 0, true, &article)), None);
        let player = format!("{} Your browser can't play this video", "word ".repeat(400));
        assert_eq!(verdict(&probe(500, 0, true, &player)), None);
        assert_eq!(verdict(&probe(500, 1, true, &player)), Some("não foi aceito"));
    }

    #[test]
    fn an_ordinary_mention_of_browsers_stays() {
        assert_eq!(verdict(&probe(50, 0, true, "Chrome and Firefox are browsers")), None);
    }

    #[test]
    fn parses_the_probe_json_and_rejects_garbage() {
        let json = r#"{"visible":3,"mse_videos":1,"has_mse":false,"text":"hi"}"#;
        assert_eq!(parse(json), Some(probe(3, 1, false, "hi")));
        assert_eq!(parse("not json"), None);
        assert_eq!(parse(r#"{"visible":-1}"#), None);
    }

    #[test]
    fn the_script_reports_every_field_the_probe_reads() {
        for key in ["visible", "mse_videos", "has_mse", "text", "content_type", "content_disposition"]
        {
            assert!(PROBE_SCRIPT.contains(key), "{key}");
        }
        assert!(PROBE_SCRIPT.contains("typeof MediaSource"));
        assert!(PROBE_SCRIPT.contains("Content-Disposition"));
        assert!(PROBE_SCRIPT.contains("'HEAD'"));
        assert!(PROBE_SCRIPT.contains("document.contentType"));
    }

    #[test]
    fn an_attachment_falls_before_blank_or_other_reasons() {
        for header in [
            "attachment",
            "attachment; filename=\"qa-download.txt\"",
            "ATTACHMENT; filename=x.txt",
            "  Attachment ; filename=x.txt  ",
        ] {
            assert_eq!(verdict(&with_disposition(header)), Some("não baixa arquivos"), "{header}");
        }
        // An attachment with no visible content still reports the download reason.
        let blank = Probe { content_disposition: "attachment".into(), ..probe(0, 0, true, "") };
        assert_eq!(verdict(&blank), Some("não baixa arquivos"));
    }

    #[test]
    fn inline_and_other_dispositions_stay() {
        for header in [
            "",
            "inline",
            "inline; filename=x.html",
            "form-data; name=file",
            "attachment-ish",
        ] {
            assert_eq!(verdict(&with_disposition(header)), None, "{header}");
        }
    }

    #[test]
    fn parse_tolerates_missing_content_disposition() {
        let json = r#"{"visible":3,"mse_videos":1,"has_mse":false,"text":"hi"}"#;
        assert_eq!(parse(json).map(|p| p.content_disposition), Some(String::new()));
        let json = r#"{"visible":3,"mse_videos":1,"has_mse":false,"text":"hi","content_type":"text/plain","content_disposition":"attachment; filename=x"}"#;
        let parsed = parse(json).expect("probe");
        assert_eq!(parsed.content_disposition, "attachment; filename=x");
        assert_eq!(verdict(&parsed), Some("não baixa arquivos"));
    }

    #[test]
    fn a_script_error_on_a_short_page_only_suggests_chromium() {
        let broken = Probe { script_errors: 2, ..probe(50, 0, true, "Carregando...") };
        assert_eq!(verdict(&broken), None);
        assert_eq!(suggestion(&broken), Some("teve erro de script"));
    }

    #[test]
    fn a_execution_error_on_a_readable_page_never_interrupts_reading() {
        let article = Probe { script_errors: 3, ..probe(500, 0, true, &"leitura ".repeat(40)) };
        assert_eq!(verdict(&article), None);
        assert_eq!(suggestion(&article), None);
    }

    #[test]
    fn automatic_fallbacks_are_not_also_suggested_and_fine_pages_never_are() {
        let blank = Probe { script_errors: 1, ..probe(0, 0, true, "") };
        assert_eq!(verdict(&blank), Some("abriu em branco"));
        assert_eq!(suggestion(&blank), None);
        assert_eq!(suggestion(&probe(120, 0, true, "Example Domain")), None);
    }

    #[test]
    fn a_load_only_counts_as_stalled_after_the_threshold() {
        assert!(!stalled(Duration::from_secs(5)));
        assert!(!stalled(HANG_AFTER - Duration::from_millis(1)));
        assert!(stalled(HANG_AFTER));
        assert!(stalled(HANG_AFTER + Duration::from_secs(5)));
    }

    #[test]
    fn the_error_hook_and_probe_share_the_counter() {
        assert!(ERROR_HOOK_SCRIPT.contains("__godriErrors"));
        assert!(ERROR_HOOK_SCRIPT.contains("addEventListener('error'"));
        assert!(PROBE_SCRIPT.contains("window.__godriErrors"));
        let json = r#"{"visible":3,"mse_videos":1,"has_mse":false,"text":"hi","script_errors":2}"#;
        assert_eq!(parse(json).map(|p| p.script_errors), Some(2));
        let json = r#"{"visible":3,"mse_videos":1,"has_mse":false,"text":"hi"}"#;
        assert_eq!(parse(json).map(|p| p.script_errors), Some(0));
    }
}
