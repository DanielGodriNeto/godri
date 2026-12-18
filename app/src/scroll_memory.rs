//! Remembers where a Chromium page was scrolled so a discarded tab can come back to the
//! same place. Like `form_guard`, a script injected into every user tab posts
//! `sc:<nonce>:<x>,<y>` when the page scrolls; the nonce is the one of that view.
//! Scroll offsets stay in memory only (one pair of numbers per tab).

const MESSAGE_PREFIX: &str = "sc";

/// Reads a page message `sc:<nonce>:<x>,<y>`; `None` unless the nonce matches and both
/// numbers are finite and non-negative.
pub fn from_message(nonce: &str, body: &str) -> Option<(f64, f64)> {
    let mut parts = body.splitn(3, ':');
    let (prefix, given, coords) = (parts.next()?, parts.next()?, parts.next()?);
    if prefix != MESSAGE_PREFIX || given != nonce {
        return None;
    }
    let (x, y) = coords.split_once(',')?;
    let x: f64 = x.parse().ok()?;
    let y: f64 = y.parse().ok()?;
    valid(x, y).then_some((x, y))
}

/// Finite, non-negative offsets within a sane page size.
pub fn valid(x: f64, y: f64) -> bool {
    x.is_finite() && y.is_finite() && (0.0..=10_000_000.0).contains(&x) && (0.0..=10_000_000.0).contains(&y)
}

/// The script injected into every document of a user tab: posts the scroll offset on load,
/// on scroll (at most every 200 ms) and when leaving the page.
pub fn script(nonce: &str) -> String {
    r#"(function(){
if(window.top!==window||!window.ipc)return;
var S="__NONCE__",post=window.ipc.postMessage.bind(window.ipc),last=0,t=0;
function send(){t=0;last=Date.now();post("sc:"+S+":"+(window.scrollX||0)+","+(window.scrollY||0));}
function ask(){if(t)return;t=setTimeout(send,Math.max(0,200-(Date.now()-last)));}
window.addEventListener("scroll",ask,{passive:true});
window.addEventListener("pagehide",send);
send();
})();"#
        .replace("__NONCE__", nonce)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scroll_message_needs_the_nonce_and_two_valid_numbers() {
        assert_eq!(from_message("abc", "sc:abc:12.5,340"), Some((12.5, 340.0)));
        assert_eq!(from_message("abc", "sc:abc:0,0"), Some((0.0, 0.0)));
        assert_eq!(from_message("abc", "sc:xyz:1,2"), None);
        assert_eq!(from_message("abc", "fd:abc:1"), None);
        assert_eq!(from_message("abc", "sc:abc:1"), None);
        assert_eq!(from_message("abc", "sc:abc:a,2"), None);
        assert_eq!(from_message("abc", "sc:abc:-1,2"), None);
        assert_eq!(from_message("abc", "sc:abc:NaN,2"), None);
        assert_eq!(from_message("abc", "sc:abc:1,inf"), None);
        assert_eq!(from_message("abc", "sc:abc:1,99999999"), None);
    }

    #[test]
    fn the_script_carries_the_nonce_and_posts_on_scroll_and_pagehide() {
        let s = script("n0nce");
        assert!(s.contains("\"n0nce\""));
        assert!(!s.contains("__NONCE__"));
        assert!(s.contains("sc:"));
        assert!(s.contains("pagehide"));
        assert!(s.contains("passive:true"));
        assert_eq!(s.matches("window.ipc.postMessage").count(), 1);
    }
}
