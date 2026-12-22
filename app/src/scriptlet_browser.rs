//! Runs scriptlets in a real (headless) Chrome page, since they are JavaScript. A test skips
//! itself, with a note, when Chrome is not installed (set `CHROME` to point at another one).

use crate::blocker::{build_engine, Blocker, Lists, Mode};
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DEFAULT_CHROME: &str = "C:/Program Files/Google/Chrome/Application/chrome.exe";

fn chrome() -> Option<String> {
    let path = std::env::var("CHROME").unwrap_or_else(|_| DEFAULT_CHROME.to_string());
    std::path::Path::new(&path).exists().then_some(path)
}

/// Loads a page whose first script is the scriptlet script of `rules` for `url`, followed by
/// `body` (markup and scripts), and returns the DOM Chrome dumps after the page settled. Pages
/// report by writing into the DOM. `None` when Chrome is missing.
pub fn run_page(name: &str, rules: &str, url: &str, body: &str) -> Option<String> {
    let chrome = chrome().or_else(|| {
        eprintln!("skipped: Chrome not found");
        None
    })?;
    let blocker = Blocker::default();
    blocker.configure(Mode::Ads, Default::default());
    let lists = Lists { ubo: vec![rules.to_string()], ..Lists::default() };
    blocker.install(Mode::Ads, build_engine(Mode::Ads, &lists)?);
    let script = blocker.scriptlet_js(url).unwrap_or_default();

    let dir = std::env::temp_dir().join(format!("godri-scriptlet-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let page = dir.join("page.html");
    std::fs::write(&page, format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><script>{script}</script></head><body>{body}</body></html>")).ok()?;
    let out_file = dir.join("dom.html");
    // One Chrome at a time: many cold headless starts in parallel miss `LIMIT` on a loaded machine.
    static ONE_CHROME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE_CHROME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut child = Command::new(chrome)
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg(format!("--user-data-dir={}", dir.join("profile").display()))
        .arg("--virtual-time-budget=4000")
        .arg("--dump-dom")
        .arg(format!("file:///{}", page.display().to_string().replace('\\', "/")))
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::fs::File::create(&out_file).ok()?)
        .spawn()
        .ok()?;
    let dom = wait_for_dom(&mut child, &out_file);
    let _ = std::fs::remove_dir_all(&dir);
    Some(dom)
}

/// A page that hangs (a runaway pattern) must fail the test, not freeze it: Chrome is stopped
/// after `LIMIT` and whatever it wrote is returned.
fn wait_for_dom(child: &mut std::process::Child, out_file: &std::path::Path) -> String {
    const LIMIT: std::time::Duration = std::time::Duration::from_secs(25);
    let started = std::time::Instant::now();
    while child.try_wait().ok().flatten().is_none() {
        if started.elapsed() > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            return "TIMEOUT".to_string();
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    std::fs::read_to_string(out_file).unwrap_or_default()
}

/// The text of `<pre id="out">` in a dumped page.
pub fn result(dom: &str) -> String {
    let start = dom.find("<pre id=\"out\">").map_or(0, |i| i + "<pre id=\"out\">".len());
    let rest = &dom[start..];
    rest[..rest.find("</pre>").unwrap_or(rest.len())].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<pre id="out"></pre><script>document.getElementById('out').textContent = 'adsEnabled=' + window.adsEnabled;</script>"#;

    #[test]
    fn set_constant_runs_in_chrome_before_the_page_scripts() {
        let rules = "news.example##+js(set-constant, adsEnabled, false)\n";
        let Some(dom) = run_page("set", rules, "https://news.example/", PAGE) else { return };
        assert_eq!(result(&dom), "adsEnabled=false");
    }

    #[test]
    fn a_runaway_pattern_from_a_list_is_refused_and_the_page_keeps_running() {
        let rules = "news.example##+js(aeld, click, /(a+)+$/)
";
        let body = r#"<pre id="out"></pre><script>
var t = performance.now(), fired = 0;
document.addEventListener('click', function () { var s = 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa!'; fired = 1; });
document.dispatchEvent(new Event('click'));
document.getElementById('out').textContent = 'fired=' + fired + ' fast=' + (performance.now() - t < 2000);
</script>"#;
        let Some(dom) = run_page("evil", rules, "https://news.example/", body) else { return };
        assert_eq!(result(&dom), "fired=1 fast=true");
    }

    #[test]
    fn a_plain_pattern_still_defuses_the_listener() {
        let rules = "news.example##+js(aeld, click, /sec+ret/)
";
        let body = r#"<pre id="out"></pre><script>
var fired = '';
document.addEventListener('click', function () { var s = 'secret'; fired += 'a'; });
document.addEventListener('click', function () { fired += 'b'; });
document.dispatchEvent(new Event('click'));
document.getElementById('out').textContent = 'fired=' + fired;
</script>"#;
        let Some(dom) = run_page("plain", rules, "https://news.example/", body) else { return };
        assert_eq!(result(&dom), "fired=b");
    }

    #[test]
    fn a_page_of_another_site_is_left_alone() {
        let rules = "news.example##+js(set-constant, adsEnabled, false)\n";
        let Some(dom) = run_page("other", rules, "https://other.example/", PAGE) else { return };
        assert_eq!(result(&dom), "adsEnabled=undefined");
    }

    #[test]
    fn remove_node_text_empties_a_matching_inline_script_before_it_runs() {
        let rules = "news.example##+js(rmnt, script, /BANNER_AD/)
";
        let body = r#"<script>window.adRan = 1; /* BANNER_AD */</script><script>window.okRan = 1;</script>
<pre id="out"></pre><script>document.getElementById('out').textContent = 'ad=' + window.adRan + ' ok=' + window.okRan;</script>"#;
        let Some(dom) = run_page("rmnt", rules, "https://news.example/", body) else { return };
        assert_eq!(result(&dom), "ad=undefined ok=1");
    }

    #[test]
    fn remove_node_text_does_nothing_without_a_condition() {
        let rules = "news.example##+js(rmnt, script)
";
        let body = r#"<script>window.okRan = 1;</script><pre id="out"></pre><script>document.getElementById('out').textContent = 'ok=' + window.okRan;</script>"#;
        let Some(dom) = run_page("rmnt-empty", rules, "https://news.example/", body) else { return };
        assert_eq!(result(&dom), "ok=1");
    }

    #[test]
    fn remove_node_text_clears_matching_text_nodes_added_later() {
        let rules = "news.example##+js(rmnt, #text, Sponsored)
";
        let body = r#"<p id="a">Sponsored link</p><pre id="out"></pre><script>
var p = document.createElement('p'); p.id = 'b'; p.appendChild(document.createTextNode('Spons' + 'ored too'));
document.body.appendChild(p);
var q = document.createElement('p'); q.id = 'c'; q.appendChild(document.createTextNode('Plain'));
document.body.appendChild(q);
setTimeout(function () {
  document.getElementById('out').textContent = [a, b, c].map(function (e) { return e.textContent; }).join('|');
}, 300);
</script>"#;
        let Some(dom) = run_page("rmnt-text", rules, "https://news.example/", body) else { return };
        assert_eq!(result(&dom), "||Plain");
    }

    #[test]
    fn replace_node_text_rewrites_an_inline_script_before_it_runs() {
        let rules = "news.example##+js(rpnt, script, /var limit = 5/, var limit = 0)
";
        let body = r#"<script>var limit = 5; window.got = limit;</script>
<pre id="out"></pre><script>document.getElementById('out').textContent = 'got=' + window.got;</script>"#;
        let Some(dom) = run_page("rpnt", rules, "https://news.example/", body) else { return };
        assert_eq!(result(&dom), "got=0");
    }

    #[test]
    fn replace_node_text_with_plain_text_and_a_condition() {
        let rules = "news.example##+js(rpnt, #text, Buy, Skip, /now/)
";
        let body = r#"<p id="a">Buy now</p><p id="b">Buy later</p><pre id="out"></pre><script>
setTimeout(function () { document.getElementById('out').textContent = a.textContent.charAt(0) + '|' + b.textContent.charAt(0); }, 300);
</script>"#;
        let Some(dom) = run_page("rpnt-text", rules, "https://news.example/", body) else { return };
        assert_eq!(result(&dom), "S|B");
    }

    #[test]
    fn replace_node_text_survives_a_replacement_that_matches_its_own_pattern() {
        let rules = "news.example##+js(rpnt, script, /x=1/, x=1x=1)
";
        let body = r#"<script>window.x = 1; /* x=1 */</script><pre id="out"></pre><script>document.getElementById('out').textContent = 'done';</script>"#;
        let Some(dom) = run_page("rpnt-loop", rules, "https://news.example/", body) else { return };
        assert_eq!(result(&dom), "done");
    }

    const FETCH_PAGE: &str = r#"<pre id="out"></pre><script>
var out = [];
var ask = function (label, url, init) {
  return fetch(url, init).then(function (r) { return r.text().then(function (t) { out.push(label + '=' + r.status + ':' + t); }); },
    function () { out.push(label + '=failed'); });
};
Promise.all([
  ask('ad', 'https://ads.example/pixel?x=1'),
  ask('api', 'http://127.0.0.1:1/api'),
  ask('post', 'http://127.0.0.1:1/api', { method: 'POST', body: 'track=1' }),
  ask('req', new Request('https://ads.example/r'))
]).then(function () { document.getElementById('out').textContent = out.sort().join(' '); });
</script>"#;

    #[test]
    fn no_fetch_if_answers_a_matching_address_without_a_request() {
        let rules = "news.example##+js(no-fetch-if, ads.example)
";
        let Some(dom) = run_page("fetch", rules, "https://news.example/", FETCH_PAGE) else { return };
        assert_eq!(result(&dom), "ad=200: api=failed post=failed req=200:");
    }

    #[test]
    fn no_fetch_if_can_match_the_method_and_body_and_choose_the_answer() {
        let rules = "news.example##+js(no-fetch-if, method:POST body:track, emptyObj)
";
        let Some(dom) = run_page("fetch-post", rules, "https://news.example/", FETCH_PAGE) else { return };
        assert_eq!(result(&dom), "ad=failed api=failed post=200:{} req=failed");
    }

    #[test]
    fn no_fetch_if_without_an_argument_blocks_nothing() {
        let rules = "news.example##+js(no-fetch-if)
";
        let Some(dom) = run_page("fetch-none", rules, "https://news.example/", FETCH_PAGE) else { return };
        assert_eq!(result(&dom), "ad=failed api=failed post=failed req=failed");
    }

    const XHR_PAGE: &str = r#"<pre id="out"></pre><script>
var out = [], pending = 0;
var ask = function (label, method, url, body) {
  pending++;
  var x = new XMLHttpRequest(), events = '';
  x.onreadystatechange = function () { if (x.readyState === 4) events += 'r'; };
  x.onload = function () { events += 'l'; };
  x.onloadend = function () {
    out.push(label + '=' + (x.status === 0 ? 'failed' : x.status + ':' + x.responseText + ':' + events + 'e'));
    done();
  };
  x.open(method, url);
  x.send(body);
};
var done = function () { if (--pending === 0) document.getElementById('out').textContent = out.sort().join(' '); };
ask('ad', 'GET', 'https://ads.example/pixel');
ask('post', 'POST', 'http://127.0.0.1:1/api', 'track=1');
ask('get', 'GET', 'http://127.0.0.1:1/api');
</script>"#;

    #[test]
    fn no_xhr_if_finishes_a_matching_request_without_sending_it() {
        let rules = "news.example##+js(no-xhr-if, ads.example)
";
        let Some(dom) = run_page("xhr", rules, "https://news.example/", XHR_PAGE) else { return };
        assert_eq!(result(&dom), "ad=200::rle get=failed post=failed");
    }

    #[test]
    fn no_xhr_if_can_match_the_method_and_body() {
        let rules = "news.example##+js(no-xhr-if, method:POST body:track)
";
        let Some(dom) = run_page("xhr-post", rules, "https://news.example/", XHR_PAGE) else { return };
        assert_eq!(result(&dom), "ad=failed get=failed post=200::rle");
    }
}
