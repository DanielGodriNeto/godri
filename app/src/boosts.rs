//! Per-site Boosts: tint, font, dark mode, zapped selectors and custom CSS, one entry per
//! host in `boosts.json`. The core cleans every field before saving or injecting; the UI is
//! never trusted. Chromium injects the stylesheet before the document (`inject_script` in a
//! document-created script); agent and private tabs ignore it. Servo v1 has no user sheet.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::store;

const FILE: &str = "boosts.json";
/// Most hosts with a Boost; a new host is refused above this.
pub const MAX_BOOSTS: usize = 200;
/// Most custom CSS accepted, in UTF-8 bytes.
pub const MAX_CSS_BYTES: usize = 16 * 1024;
/// Most zapped selectors per host.
pub const MAX_ZAPPED: usize = 200;
/// Longest selector accepted.
pub const MAX_SELECTOR_CHARS: usize = 240;
/// Longest font name accepted.
pub const MAX_FONT_CHARS: usize = 80;
/// Cosmetic stylesheet slot used for the Boost sheet (`cosmetic::inject_script`).
pub const BOOST_SLOT: u8 = 2;
/// Prefix of the message the zap picker posts from the page.
pub const ZAP_MESSAGE_PREFIX: &str = "godri.boost.zap:";

pub const CSS_TOO_BIG: &str = "CSS acima do limite de 16 KiB.";
pub const CSS_REFUSED: &str = "CSS recusado: sem @import, url(), expressões, endereços remotos ou </style>.";
pub const FONT_REFUSED: &str = "Fonte inválida: use só letras, números, espaços, vírgulas, pontos e hífens.";
pub const COLOR_REFUSED: &str = "Cor inválida.";
pub const HOST_REFUSED: &str = "Host inválido.";
pub const TOO_MANY_BOOSTS: &str = "Limite de sites com Boost atingido. Remova algum Boost.";
pub const SELECTOR_REFUSED: &str = "Seletor inválido; a página não foi alterada.";

/// A color tint for the site, in HSL. `h` is in degrees (`0..360`), `s` and `l` in percent.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hsl {
    pub h: f64,
    pub s: f64,
    pub l: f64,
}

impl Hsl {
    /// Clamped to valid ranges; `None` when any component is not finite.
    pub fn sanitized(self) -> Option<Self> {
        (self.h.is_finite() && self.s.is_finite() && self.l.is_finite()).then(|| Self {
            h: self.h.rem_euclid(360.0),
            s: self.s.clamp(0.0, 100.0),
            l: self.l.clamp(0.0, 100.0),
        })
    }

    fn css(self) -> String {
        format!(
            "hsl({:.0} {:.0}% {:.0}%)",
            self.h.round(),
            self.s.round(),
            self.l.round()
        )
    }
}

/// A validated CSS selector for hiding an element.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Selector(String);

impl Selector {
    /// Trimmed, validated selector; `None` when empty, too long or not a safe simple selector.
    pub fn new(raw: &str) -> Option<Self> {
        let text = raw.trim();
        valid_selector(text).then(|| Self(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Conservative selector check: rejects anything that could break out of a rule or sheet
/// (`{}`, `;`, `@`, `<`, `\`, comments) and unbalanced quotes/brackets/parentheses. The
/// browser still parses the final sheet inside a try/catch, so a browser-rejected selector
/// can never break the page; this keeps the core from storing hostile or malformed input.
pub fn valid_selector(s: &str) -> bool {
    if s.is_empty() || s.len() > MAX_SELECTOR_CHARS {
        return false;
    }
    if s.chars().any(|c| c.is_control() || matches!(c, '\\' | '{' | '}' | ';' | '@' | '<' | '`' | ',')) {
        return false;
    }
    if s.contains("/*") || s.contains("*/") || s.contains("<!--") || s.contains("-->") {
        return false;
    }
    let mut brackets = 0i32;
    let mut parens = 0i32;
    let mut quote: Option<char> = None;
    for c in s.chars() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '[' => brackets += 1,
            ']' => {
                brackets -= 1;
                if brackets < 0 {
                    return false;
                }
            }
            '(' => parens += 1,
            ')' => {
                parens -= 1;
                if parens < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    if quote.is_some() || brackets != 0 || parens != 0 {
        return false;
    }
    let first = s.chars().next().unwrap_or(' ');
    let last = s.chars().last().unwrap_or(' ');
    if matches!(first, '>' | '+' | '~') || matches!(last, '>' | '+' | '~' | ':') {
        return false;
    }
    s.chars()
        .any(|c| c.is_ascii_alphanumeric() || matches!(c, '#' | '.' | '*' | ':' | '['))
}

/// Removes CSS comments so `@im/**/port` and `u/**/rl(` cannot hide from the checks.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// Checks and normalizes custom CSS. `Ok(None)` for blank input; `Err` with a user-facing
/// message for forbidden rules or more than 16 KiB. No network-capable syntax survives.
pub fn sanitize_css(raw: &str) -> Result<Option<String>, &'static str> {
    let text = raw.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.len() > MAX_CSS_BYTES {
        return Err(CSS_TOO_BIG);
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("/*") && !lower.matches("/*").count().le(&lower.matches("*/").count()) {
        return Err(CSS_REFUSED);
    }
    let stripped = strip_comments(&lower);
    // Whitespace inside `url ( ... )` or between `@` and `import` is still worth catching.
    let compact: String = stripped.chars().filter(|c| !c.is_whitespace()).collect();
    for bad in [
        "@import",
        "url(",
        "expression(",
        "</style",
        "javascript:",
        "vbscript:",
        "-moz-binding",
        "behavior:",
        "http:",
        "https:",
        "data:",
        "blob:",
        "file:",
        "ftp:",
        "//",
        "\\",
        "image-set(",
    ] {
        if compact.contains(bad) {
            return Err(CSS_REFUSED);
        }
    }
    Ok(Some(text.to_string()))
}

/// Checks a font family list; only harmless characters are accepted.
pub fn sanitize_font(raw: &str) -> Result<Option<String>, &'static str> {
    let text = raw.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.chars().count() > MAX_FONT_CHARS
        || !text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | ',' | '.'))
    {
        return Err(FONT_REFUSED);
    }
    Ok(Some(text.to_string()))
}

/// Normalizes a host to lowercase without a leading `www.`; `None` for invalid hosts.
pub fn normalize_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > 253 || trimmed.contains('/') {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return None;
    }
    let host = lower.strip_prefix("www.").unwrap_or(&lower);
    crate::settings::is_host_name(host).then(|| host.to_string())
}

/// The host key for a page address: lowercase, no `www.`, only http(s). Exact match only.
pub fn host_of_url(url: &str) -> Option<String> {
    crate::site_prefs::key_of(url)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Boost {
    #[serde(default)]
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<Hsl>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default)]
    pub dark: bool,
    #[serde(default)]
    pub zapped: Vec<Selector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css: Option<String>,
}

impl Boost {
    /// True when there is nothing to apply (the host is always present in the struct).
    pub fn is_empty(&self) -> bool {
        self.tint.is_none() && self.font.is_none() && !self.dark && self.zapped.is_empty() && self.css.is_none()
    }

    /// Strict cleaning for `boost_set`: invalid CSS or font is an error. Host comes from the
    /// caller (the active tab), never from the UI payload.
    pub fn cleaned(mut self, host: &str) -> Result<Self, &'static str> {
        self.host = normalize_host(host).ok_or(HOST_REFUSED)?;
        self.tint = match self.tint {
            Some(tint) => Some(tint.sanitized().ok_or(COLOR_REFUSED)?),
            None => None,
        };
        self.font = sanitize_font(self.font.as_deref().unwrap_or(""))?;
        self.css = sanitize_css(self.css.as_deref().unwrap_or(""))?;
        let mut seen = Vec::new();
        for raw in self.zapped {
            if let Some(sel) = Selector::new(raw.as_str()) {
                if !seen.contains(&sel) {
                    seen.push(sel);
                }
            }
            if seen.len() >= MAX_ZAPPED {
                break;
            }
        }
        self.zapped = seen;
        Ok(self)
    }

    /// Lenient cleaning for data read from disk: invalid fields are dropped, never kept.
    fn from_disk(mut self, host: &str) -> Option<Self> {
        let host = normalize_host(host)?;
        self.host = host;
        self.tint = self.tint.and_then(Hsl::sanitized);
        self.font = sanitize_font(self.font.as_deref().unwrap_or("")).ok().flatten();
        self.css = sanitize_css(self.css.as_deref().unwrap_or("")).ok().flatten();
        self.zapped = self
            .zapped
            .into_iter()
            .filter_map(|s| Selector::new(s.as_str()))
            .fold(Vec::new(), |mut acc, s| {
                if acc.len() < MAX_ZAPPED && !acc.contains(&s) {
                    acc.push(s);
                }
                acc
            });
        (!self.is_empty()).then_some(self)
    }

    /// The stylesheet Chromium injects for the site. Empty when the Boost has no rules.
    pub fn stylesheet(&self) -> String {
        let mut out = String::new();
        if let Some(tint) = self.tint {
            let css = tint.css();
            let _ = writeln!(out, ":root{{--godri-boost-tint:{css};accent-color:{css}!important}}");
            let _ = writeln!(out, "::selection{{background:{css}!important;color:#111!important}}");
        }
        if let Some(font) = &self.font {
            let _ = writeln!(out, "body,body *{{font-family:{font}!important}}");
        }
        if self.dark {
            out.push_str("html{color-scheme:dark!important}html,body{background-color:#121212!important;color:#e6e6e6!important}\n");
        }
        if !self.zapped.is_empty() {
            for sel in &self.zapped {
                let _ = writeln!(out, "{}{{display:none!important}}", sel.as_str());
            }
        }
        if let Some(css) = &self.css {
            out.push_str(css);
            out.push('\n');
        }
        out
    }
}

/// The page script for the "zap" picker: highlights the element under the cursor, clicks
/// capture and hide it, Esc cancels, and the chosen selector is posted as
/// `godri.boost.zap:<selector>`. It never throws out of the IIFE; the core validates the
/// selector before storing it.
pub const ZAP_SCRIPT: &str = r#"(function(){try{
var d=document;var old=window.__godriBoostZap;if(old&&typeof old.cancel==='function'){try{old.cancel()}catch(e){}}
var simple=function(v){return /^[A-Za-z_][A-Za-z0-9_-]*$/.test(v)};
var box=d.createElement('div');box.setAttribute('data-godri-zap','box');
box.style.cssText='position:fixed;pointer-events:none;z-index:2147483647;border:2px solid #ef7d42;background:rgba(239,125,66,.18);box-sizing:border-box;display:none';
var tip=d.createElement('div');tip.textContent='Boost: clique para esconder (Esc cancela)';
tip.style.cssText='position:fixed;left:8px;bottom:8px;z-index:2147483647;padding:4px 8px;border-radius:6px;background:#111;color:#fff;font:12px sans-serif;pointer-events:none';
(d.body||d.documentElement).appendChild(box);(d.body||d.documentElement).appendChild(tip);
var selOf=function(el){
 if(!el||el.nodeType!==1)return null;
 if(el===d.documentElement)return 'html';
 if(el===d.body)return 'body';
 var tag=el.tagName.toLowerCase();
 var id=el.getAttribute&&el.getAttribute('id');
 if(id&&simple(id)){try{if(d.querySelectorAll('#'+id).length===1)return '#'+id}catch(e){}}
 var cls='';
 if(el.classList){for(var i=0;i<el.classList.length;i++){var c=el.classList[i];if(simple(c)){var q=tag+'.'+c;try{if(d.querySelectorAll(q).length===1){cls='.'+c;break}}catch(e){}}}}
 var parent=el.parentElement;
 if(!parent)return tag+cls;
 var n=1,sib=el;while((sib=sib.previousElementSibling)){if(sib.tagName===el.tagName)n++;}
 var part=tag+cls+':nth-of-type('+n+')';
 if(parent===d.body)return 'body>'+part;
 var up=selOf(parent);if(!up)return part;
 var full=up+'>'+part;
 return full.length>200?part:full;
};
var cleanup=function(){
 d.removeEventListener('mousemove',move,true);d.removeEventListener('click',click,true);d.removeEventListener('keydown',key,true);
 if(box.parentNode)box.parentNode.removeChild(box);if(tip.parentNode)tip.parentNode.removeChild(tip);
 try{delete window.__godriBoostZap}catch(e){window.__godriBoostZap=null}
};
var target=null;
var move=function(ev){target=ev.target;if(!target||target.nodeType!==1)return;var r=target.getBoundingClientRect();box.style.display='block';box.style.left=r.left+'px';box.style.top=r.top+'px';box.style.width=r.width+'px';box.style.height=r.height+'px';};
var click=function(ev){ev.preventDefault();ev.stopPropagation();var s=selOf(ev.target||target);cleanup();if(!s)return;try{if(window.chrome&&window.chrome.webview&&window.chrome.webview.postMessage)window.chrome.webview.postMessage('godri.boost.zap:'+s)}catch(e){}};
var key=function(ev){if(ev.key==='Escape'){ev.preventDefault();cleanup();}};
window.__godriBoostZap={cancel:cleanup};
d.addEventListener('mousemove',move,true);d.addEventListener('click',click,true);d.addEventListener('keydown',key,true);
return {status:'started'};
}catch(e){return {status:'error',message:String(e&&e.message||e)};}})()"#;

/// Reads the selector out of a zap message from the page.
pub fn parse_zap_message(message: &str) -> Option<&str> {
    let raw = message.strip_prefix(ZAP_MESSAGE_PREFIX)?.trim();
    (!raw.is_empty()).then_some(raw)
}

/// The saved Boosts, one per host, read and written as `boosts.json`.
#[derive(Debug, Default)]
pub struct Boosts {
    boosts: BTreeMap<String, Boost>,
}

