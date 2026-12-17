//! When a page loaded in Servo shows signs that it will not work there, the tab moves to
//! Chromium. The page is probed once after it loads; this module holds the probe script and
//! the pure decision, so both are tested without an engine.

use serde::Deserialize;

/// Returns the JSON of a `Probe` for the loaded page. `visible` counts what a person could see
/// (text, images, canvas, video, frames, svg, inputs). `mse_videos` counts video elements with
/// no source, which a page fills through Media Source Extensions. For non-HTML documents only,
/// a synchronous same-origin HEAD reads `Content-Disposition` (Servo has no download handler
/// and its delegate exposes no response headers).
pub const PROBE_SCRIPT: &str = "(function(){var t=document.body?document.body.innerText:'';\
var v=document.querySelectorAll('video'),m=0;\
for(var i=0;i<v.length;i++){if(!v[i].getAttribute('src')&&!v[i].querySelector('source'))m++;}\
var ct=document.contentType||'',cd='';\
if(ct.toLowerCase().indexOf('html')<0){try{var x=new XMLHttpRequest();\
x.open('HEAD',location.href,false);x.send();\
cd=x.getResponseHeader('Content-Disposition')||'';}catch(e){}}\
return JSON.stringify({visible:t.trim().length+document.images.length\
+document.querySelectorAll('canvas,video,iframe,svg,input').length,\
mse_videos:m,has_mse:typeof MediaSource!=='undefined',text:t.slice(0,2000),\
content_type:ct,content_disposition:cd});})()";

/// What the probe saw on the page.
#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct Probe {
    pub visible: u32,
    pub mse_videos: u32,
    pub has_mse: bool,
    pub text: String,
    #[serde(default)]
    pub content_disposition: String,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(visible: u32, mse_videos: u32, has_mse: bool, text: &str) -> Probe {
        Probe { visible, mse_videos, has_mse, text: text.into(), content_disposition: String::new() }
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
}
