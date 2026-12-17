//! Feed reader, core side: the subscriptions, the cached items and what is read, the periodic
//! refresh and the page-feed detection. Parsing is `feed_parse`; drawing is `ui/js/feeds.js`.
//!
//! Data kept on disk (both under `%APPDATA%\Godri\`):
//! - `feeds.json`: the subscriptions only. Like bookmarks, "clear history" leaves them alone.
//! - `feed-items.json`: cached items and which are read. This records what the user read, so it
//!   is erased by "clear history" and by the exit-time history clear.
//!
//! Network: HTTPS only, through `http_get` (system certificate checks, capped body). A feed
//! address must be a public DNS name: no IP literals, no `localhost` or LAN-style names, no
//! credentials, no custom port, so a subscription cannot be aimed at a device on the user's
//! network. Redirects are followed by hand (at most `MAX_HOPS`) and every new address goes
//! through the same check.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::feed_parse::{self, ParseError};
use crate::{http_get, store};

pub const SUBS_FILE: &str = "feeds.json";
/// Cached items and read marks; named in the "clear history" lists.
pub const ITEMS_FILE: &str = "feed-items.json";
pub const MAX_FEEDS: usize = 30;
const MAX_URL: usize = 2_048;
const MAX_TITLE: usize = 120;
/// Items sent to the UI at once, newest first.
const MAX_SENT: usize = 200;
/// How often a feed is read again, and how long to wait after a failure.
const REFRESH_SECS: i64 = 30 * 60;
const RETRY_SECS: i64 = 2 * 60 * 60;
/// A refresh round that has not answered after this long no longer blocks a new one.
const STALE_BUSY_SECS: i64 = 10 * 60;
/// One refresh round gives up starting new downloads after this long.
const ROUND_BUDGET: Duration = Duration::from_secs(4 * 60);
const MAX_CANDIDATES: usize = 8;
/// Refresh workers downloading feeds at the same time.
const MAX_WORKERS: usize = 4;
/// Newest date an item may claim, ahead of now (clocks and time zones differ).
const FUTURE_SLACK_SECS: i64 = 24 * 60 * 60;

/// Run in the page: the feeds its `<link rel="alternate">` tags announce.
pub const DETECT_SCRIPT: &str = r#"(function(){try{var out=[],ls=document.querySelectorAll('link[rel~="alternate"][href]');
for(var i=0;i<ls.length&&out.length<12;i++){var l=ls[i],t=(l.type||'').toLowerCase();
if(t==='application/rss+xml'||t==='application/atom+xml'||t==='application/rdf+xml'||t==='text/xml'||t==='application/xml'){out.push({h:l.href,t:(l.title||'').slice(0,100)});}}
return out;}catch(e){return[];}})()"#;

/// A subscription.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sub {
    pub id: u32,
    pub url: String,
    pub title: String,
    /// Unix seconds of the last try (0: never).
    #[serde(default)]
    pub checked: i64,
    /// The last try failed.
    #[serde(default)]
    pub failed: bool,
    /// A try has worked at least once; a feed that never did is dropped when its first try fails.
    #[serde(default)]
    pub loaded: bool,
    /// Validators from the last 200 answer, sent as If-None-Match / If-Modified-Since.
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub last_modified: Option<String>,
}

/// An item as kept on disk and shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    pub key: String,
    pub title: String,
    pub url: String,
    pub time: i64,
    pub summary: String,
    #[serde(default)]
    pub read: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct SubsFile {
    #[serde(default)]
    subs: Vec<Sub>,
}

#[derive(Serialize, Deserialize, Default)]
struct ItemsFile {
    #[serde(default)]
    items: HashMap<u32, Vec<Stored>>,
}

/// An address checked for fetching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Normalized `https://` address (no fragment).
    pub url: String,
    pub host: String,
    pub path_and_query: String,
}

/// Checks a feed address: `https`, a public DNS name, no credentials, default port.
pub fn check_url(raw: &str) -> Result<Target, &'static str> {
    const BAD: &str = "Use o endereço de um feed que comece com https://";
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > MAX_URL {
        return Err(BAD);
    }
    let mut url = Url::parse(raw).map_err(|_| BAD)?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() || url.port().is_some_and(|p| p != 443) {
        return Err(BAD);
    }
    let Some(Host::Domain(name)) = url.host() else { return Err("O endereço do feed precisa ser um nome de site, não um número de IP.") };
    let host = name.to_string();
    if !is_public_name(&host) {
        return Err("O endereço do feed precisa ser de um site público, não da rede local.");
    }
    url.set_fragment(None);
    let path_and_query = match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_string(),
    };
    Ok(Target { url: url.to_string(), host, path_and_query })
}

/// A DNS name that is not a local one (`localhost`, `.local`, `.lan`, ...). A name with no dot is local.
fn is_public_name(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() {
        return false;
    }
    const LOCAL: &[&str] = &["localhost", "local", "lan", "home", "home.arpa", "internal", "intranet", "corp", "private", "localdomain", "test", "invalid"];
    host.contains('.') && !LOCAL.iter().any(|tld| host == *tld || host.ends_with(&format!(".{tld}")))
}

/// A feed announced by a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub url: String,
    pub title: String,
}

/// Reads the page's answer to `DETECT_SCRIPT`: at most `MAX_CANDIDATES` fetchable, distinct addresses.
pub fn candidates(json: &str) -> Vec<Candidate> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    let mut out: Vec<Candidate> = Vec::new();
    for entry in value.as_array().into_iter().flatten().take(32) {
        let Some(target) = entry.get("h").and_then(|h| h.as_str()).and_then(|h| check_url(h).ok()) else { continue };
        if out.len() >= MAX_CANDIDATES || out.iter().any(|c| c.url == target.url) {
            continue;
        }
        let title = entry.get("t").and_then(|t| t.as_str()).map(|t| clean_line(t, 80)).unwrap_or_default();
        out.push(Candidate { title, url: target.url });
    }
    out
}

/// Text from a page, as one line without control characters, at most `max` characters.
fn clean_line(text: &str, max: usize) -> String {
    let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// What `fetch` brings back for one feed.
#[derive(Debug)]
pub struct Fetched {
    pub id: u32,
    pub result: Result<feed_parse::Feed, Failure>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Network,
    Status(u32),
    TooBig,
    Parse(ParseError),
}

impl Failure {
    fn message(&self) -> String {
        match self {
            Self::Network => "Não consegui conectar ao site do feed.".into(),
            Self::Status(code) => format!("O site do feed respondeu com o erro {code}."),
            Self::TooBig => "O feed é grande demais (o limite é 2 MiB).".into(),
            Self::Parse(ParseError::NotAFeed) => "Esse endereço não é um feed RSS ou Atom.".into(),
            Self::Parse(_) => "Não consegui ler o conteúdo do feed.".into(),
        }
    }
}

/// Downloads and parses one feed. Blocking: call it from a worker thread.
fn fetch(id: u32, url: &str, etag: Option<&str>, last_modified: Option<&str>) -> Fetched {
    match check_url(url) {
        Err(_) => Fetched { id, result: Err(Failure::Network), etag: None, last_modified: None },
        Ok(target) => {
            let (result, etag, last_modified) = fetch_target(target, etag, last_modified);
            Fetched { id, result, etag, last_modified }
        }
    }
}

/// Redirects followed before giving up.
const MAX_HOPS: usize = 5;

fn fetch_target(mut target: Target, etag: Option<&str>, last_modified: Option<&str>) -> (Result<feed_parse::Feed, Failure>, Option<String>, Option<String>) {
    let current_etag = etag.map(str::to_string);
    let current_lm = last_modified.map(str::to_string);
    for _ in 0..=MAX_HOPS {
        match http_get::get_no_redirect_conditional(&target.host, &target.path_and_query, feed_parse::MAX_INPUT, current_etag.as_deref(), current_lm.as_deref()) {
            Ok(response) => {
                if response.not_modified {
                    return (Ok(feed_parse::Feed { title: String::new(), items: Vec::new() }), current_etag, current_lm);
                }
                let result = feed_parse::parse(&response.body, &target.url).map_err(Failure::Parse);
                return (result, response.etag.or(current_etag), response.last_modified.or(current_lm));
            }
            Err(http_get::HttpError::Redirect(location)) => match next_hop(&target.url, &location) {
                Some(next) => target = next,
                None => return (Err(Failure::Network), None, None),
            },
            Err(http_get::HttpError::Network) => return (Err(Failure::Network), None, None),
            Err(http_get::HttpError::Status(code)) => return (Err(Failure::Status(code)), None, None),
            Err(http_get::HttpError::TooBig) => return (Err(Failure::TooBig), None, None),
        }
    }
    (Err(Failure::Network), None, None)
}

/// Where a redirect from `current` to `location` goes, only if the new address passes `check_url`
/// (so a feed cannot bounce the browser to an IP, a local name or plain http).
pub(crate) fn next_hop(current: &str, location: &str) -> Option<Target> {
    let joined = Url::parse(current).ok()?.join(location.trim()).ok()?;
    check_url(joined.as_str()).ok()
}

/// A feed to download in a refresh round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: u32,
    pub url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// Downloads jobs with a small fixed worker pool (the round gives up starting new ones after a while).
pub fn run_round(jobs: &[Job]) -> Vec<Fetched> {
    if jobs.is_empty() {
        return Vec::new();
    }
    let started = Instant::now();
    let next = Mutex::new(0usize);
    let slots: Mutex<Vec<Option<Fetched>>> = Mutex::new((0..jobs.len()).map(|_| None).collect());
    let workers = MAX_WORKERS.min(jobs.len());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = {
                    let mut cursor = next.lock().unwrap_or_else(|e| e.into_inner());
                    if *cursor >= jobs.len() {
                        break;
                    }
                    let index = *cursor;
                    *cursor += 1;
                    index
                };
                let job = &jobs[index];
                let fetched = if started.elapsed() > ROUND_BUDGET {
                    Fetched { id: job.id, result: Err(Failure::Network), etag: None, last_modified: None }
                } else {
                    fetch(job.id, &job.url, job.etag.as_deref(), job.last_modified.as_deref())
                };
                if let Ok(mut slots) = slots.lock() {
                    slots[index] = Some(fetched);
                }
            });
        }
    });
    slots.into_inner().unwrap_or_else(|e| e.into_inner()).into_iter().flatten().collect()
}

/// Subscriptions and cached items.
#[derive(Default)]
pub struct Hub {
    subs: Vec<Sub>,
    items: HashMap<u32, Vec<Stored>>,
    next_id: u32,
    /// When the running refresh round began (Unix seconds).
    busy_since: Option<i64>,
}

struct PendingSave {
    subs: Option<Vec<Sub>>,
    items: Option<HashMap<u32, Vec<Stored>>>,
}

enum SaveMsg {
    Save(PendingSave),
    Flush(Sender<()>),
}

fn saver() -> &'static Sender<SaveMsg> {
    static TX: OnceLock<Sender<SaveMsg>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<SaveMsg>();
        let _ = std::thread::Builder::new().name("feeds-save".into()).spawn(move || save_loop(rx));
        tx
    })
}

fn save_loop(rx: Receiver<SaveMsg>) {
    while let Ok(mut msg) = rx.recv() {
        let mut pending = PendingSave { subs: None, items: None };
        let mut acks = Vec::new();
        loop {
            match msg {
                SaveMsg::Save(next) => {
                    if next.subs.is_some() {
                        pending.subs = next.subs;
                    }
                    if next.items.is_some() {
                        pending.items = next.items;
                    }
                }
                SaveMsg::Flush(ack) => acks.push(ack),
            }
            match rx.try_recv() {
                Ok(next) => msg = next,
                Err(_) => break,
            }
        }
        if let Some(subs) = pending.subs {
            store::save(SUBS_FILE, &SubsFile { subs });
        }
        if let Some(items) = pending.items {
            store::save(ITEMS_FILE, &ItemsFile { items });
        }
        for ack in acks {
            let _ = ack.send(());
        }
    }
}

/// Waits for all queued feed writes to finish (called on exit).
pub fn flush() {
    let (ack, done) = mpsc::channel();
    if saver().send(SaveMsg::Flush(ack)).is_ok() {
        let _ = done.recv();
    }
}

impl Hub {
    /// Reads both files; anything unreadable or odd is dropped, not trusted.
    pub fn load() -> Self {
        let subs: SubsFile = store::load(SUBS_FILE).unwrap_or_default();
        let items: ItemsFile = store::load(ITEMS_FILE).unwrap_or_default();
        Self::from_parts(subs.subs, items.items)
    }

    fn from_parts(subs: Vec<Sub>, items: HashMap<u32, Vec<Stored>>) -> Self {
        let mut ids = std::collections::HashSet::new();
        let mut urls = std::collections::HashSet::new();
        let subs: Vec<Sub> = subs
            .into_iter()
            .filter(|s| check_url(&s.url).is_ok_and(|t| t.url == s.url))
            .filter(|s| ids.insert(s.id) & urls.insert(s.url.clone()))
            .take(MAX_FEEDS)
            .map(|mut s| {
                s.title = clean_line(&s.title, MAX_TITLE);
                s
            })
            .collect();
        let items = items
            .into_iter()
            .filter(|(id, _)| subs.iter().any(|s| s.id == *id))
            .map(|(id, list)| (id, list.into_iter().filter_map(sanitize_stored).take(feed_parse::MAX_ITEMS).collect()))
            .collect();
        let next_id = subs.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        Self { subs, items, next_id, busy_since: None }
    }

    pub fn save_subs(&self) {
        let _ = saver().send(SaveMsg::Save(PendingSave { subs: Some(self.subs.clone()), items: None }));
    }

    pub fn save_items(&self) {
        let _ = saver().send(SaveMsg::Save(PendingSave { subs: None, items: Some(self.items.clone()) }));
    }

    /// Adds a subscription (a known address returns its id). The first download is a separate step.
    pub fn add(&mut self, raw_url: &str) -> Result<u32, &'static str> {
        let target = check_url(raw_url)?;
        if let Some(have) = self.subs.iter().find(|s| s.url == target.url) {
            return Ok(have.id);
        }
        if self.subs.len() >= MAX_FEEDS {
            return Err("Limite de 30 feeds. Remova um antes de adicionar outro.");
        }
        let id = self.next_id;
        self.next_id += 1;
        self.subs.push(Sub { id, url: target.url, title: target.host, checked: 0, failed: false, loaded: false, etag: None, last_modified: None });
        Ok(id)
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.subs.len();
        self.subs.retain(|s| s.id != id);
        self.items.remove(&id);
        self.subs.len() != before
    }

    pub fn has_subs(&self) -> bool {
        !self.subs.is_empty()
    }

    /// Feeds to download now: every one when `all`, else those whose time has come. An empty
    /// list while a round is still running. Marks a round as running when it returns jobs.
    pub fn start_round(&mut self, now: i64, all: bool) -> Vec<Job> {
        if self.busy_since.is_some_and(|since| now - since < STALE_BUSY_SECS) {
            return Vec::new();
        }
        let jobs: Vec<Job> = self
            .subs
            .iter()
            .filter(|s| all || is_due(s, now))
            .map(|s| Job { id: s.id, url: s.url.clone(), etag: s.etag.clone(), last_modified: s.last_modified.clone() })
            .collect();
        self.busy_since = (!jobs.is_empty()).then_some(now);
        jobs
    }

    /// A subscription's own jobs (a new one is read at once).
    pub fn start_one(&mut self, id: u32, now: i64) -> Vec<Job> {
        if self.busy_since.is_some_and(|since| now - since < STALE_BUSY_SECS) {
            return Vec::new();
        }
        let jobs: Vec<Job> = self
            .subs
            .iter()
            .filter(|s| s.id == id)
            .map(|s| Job { id: s.id, url: s.url.clone(), etag: s.etag.clone(), last_modified: s.last_modified.clone() })
            .collect();
        self.busy_since = (!jobs.is_empty()).then_some(now);
        jobs
    }

    /// Takes in a finished round. Returns messages for the user (a brand-new feed that could not
    /// be read is dropped, and says why).
    pub fn apply(&mut self, results: Vec<Fetched>, now: i64) -> Vec<String> {
        self.busy_since = None;
        let mut messages = Vec::new();
        for fetched in results {
            let Fetched { id, result, etag, last_modified } = fetched;
            let Some(sub) = self.subs.iter_mut().find(|s| s.id == id) else { continue };
            sub.checked = now;
            match result {
                Ok(feed) => {
                    sub.failed = false;
                    sub.loaded = true;
                    if let Some(tag) = etag {
                        sub.etag = Some(tag);
                    }
                    if let Some(value) = last_modified {
                        sub.last_modified = Some(value);
                    }
                    if !feed.title.is_empty() {
                        sub.title = feed.title.clone();
                    }
                    let old = self.items.remove(&sub.id).unwrap_or_default();
                    self.items.insert(sub.id, merge(old, feed.items, now));
                }
                Err(failure) => {
                    sub.failed = true;
                    if !sub.loaded {
                        messages.push(failure.message());
                        let id = sub.id;
                        self.remove(id);
                    }
                }
            }
        }
        messages
    }

    /// Marks read: one item (`feed` and `key`), a whole feed (`feed` only) or everything. True when something changed.
    pub fn mark_read(&mut self, feed: Option<u32>, key: Option<&str>) -> bool {
        let mut changed = false;
        for (id, list) in &mut self.items {
            if feed.is_some_and(|f| f != *id) {
                continue;
            }
            for item in list.iter_mut().filter(|i| !i.read && key.is_none_or(|k| k == i.key)) {
                item.read = true;
                changed = true;
            }
        }
        changed
    }

    /// "Clear history": the cache and read marks go; the subscriptions stay and are read again.
    pub fn forget_reading(&mut self) {
        self.items.clear();
        for sub in &mut self.subs {
            sub.checked = 0;
        }
    }

    fn unread(&self, id: u32) -> usize {
        self.items.get(&id).map_or(0, |l| l.iter().filter(|i| !i.read).count())
    }

    /// The JSON for `onFeeds`.
    pub fn json(&self, now: i64) -> String {
        let feeds: Vec<_> = self
            .subs
            .iter()
            .map(|s| serde_json::json!({ "id": s.id, "title": s.title, "url": s.url, "unread": self.unread(s.id), "failed": s.failed }))
            .collect();
        let mut all: Vec<_> = self.items.iter().flat_map(|(id, list)| list.iter().map(move |i| (*id, i))).collect();
        all.sort_by(|a, b| b.1.time.cmp(&a.1.time).then(a.0.cmp(&b.0)).then(a.1.key.cmp(&b.1.key)));
        let items: Vec<_> = all
            .into_iter()
            .take(MAX_SENT)
            .map(|(id, i)| serde_json::json!({ "feed": id, "key": i.key, "title": i.title, "url": i.url, "time": i.time, "summary": i.summary, "read": i.read }))
            .collect();
        let unread: usize = self.subs.iter().map(|s| self.unread(s.id)).sum();
        serde_json::json!({ "feeds": feeds, "items": items, "unread": unread, "busy": self.busy_since.is_some_and(|s| now - s < STALE_BUSY_SECS) }).to_string()
    }

    /// JSON for `onFeedCandidates`: the feeds a page announces, each marked when already subscribed.
    pub fn candidates_json(&self, found: &[Candidate]) -> String {
        let list: Vec<_> = found
            .iter()
            .map(|c| serde_json::json!({ "url": c.url, "title": c.title, "subscribed": self.subs.iter().any(|s| s.url == c.url) }))
            .collect();
        serde_json::json!({ "feeds": list }).to_string()
    }
}

fn is_due(sub: &Sub, now: i64) -> bool {
    let wait = if sub.failed { RETRY_SECS } else { REFRESH_SECS };
    sub.checked == 0 || now - sub.checked >= wait
}

/// Drops an item from the disk file that cannot be shown safely.
fn sanitize_stored(mut item: Stored) -> Option<Stored> {
    let web = Url::parse(&item.url).ok().is_some_and(|u| matches!(u.scheme(), "http" | "https"));
    if !item.url.is_empty() && !web {
        item.url.clear();
    }
    if item.url.len() > MAX_URL {
        item.url.clear();
    }
    item.title = clean_line(&item.title, 300);
    item.summary = clean_line(&item.summary, 400);
    item.key = clean_line(&item.key, 40);
    (!item.key.is_empty() && !(item.title.is_empty() && item.url.is_empty())).then_some(item)
}

/// New items first (keeping read marks and first-seen dates), then older ones still cached.
fn merge(old: Vec<Stored>, fresh: Vec<feed_parse::Item>, now: i64) -> Vec<Stored> {
    let mut known: HashMap<String, Stored> = old.into_iter().map(|i| (i.key.clone(), i)).collect();
    let mut out: Vec<Stored> = Vec::new();
    for item in fresh {
        if out.iter().any(|o| o.key == item.key) {
            continue;
        }
        let before = known.remove(&item.key);
        let time = match (item.time, &before) {
            (0, Some(b)) => b.time,
            (0, None) => now,
            (t, _) => t.min(now + FUTURE_SLACK_SECS),
        };
        out.push(Stored { key: item.key, title: item.title, url: item.url, time, summary: item.summary, read: before.is_some_and(|b| b.read) });
    }
    let mut rest: Vec<Stored> = known.into_values().collect();
    rest.sort_by(|a, b| b.time.cmp(&a.time).then(a.key.cmp(&b.key)));
    out.extend(rest);
    out.sort_by(|a, b| b.time.cmp(&a.time));
    out.truncate(feed_parse::MAX_ITEMS);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(key: &str, time: i64) -> feed_parse::Item {
        feed_parse::Item { key: key.into(), title: format!("t-{key}"), url: format!("https://a.example/{key}"), time, summary: "s".into() }
    }

    fn feed(items: Vec<feed_parse::Item>) -> feed_parse::Feed {
        feed_parse::Feed { title: "Blog".into(), items }
    }

    fn hub_with_one() -> (Hub, u32) {
        let mut hub = Hub::default();
        hub.next_id = 1;
        let id = hub.add("https://blog.example/feed.xml").unwrap();
        (hub, id)
    }

    #[test]
    fn redirects_are_checked_like_subscriptions() {
        let from = "https://a.example.com/feed.xml";
        assert_eq!(next_hop(from, "/new.xml").unwrap().url, "https://a.example.com/new.xml");
        assert_eq!(next_hop(from, "https://b.example.org/f").unwrap().host, "b.example.org");
        for bad in ["https://192.168.0.1/f", "https://localhost/f", "https://intranet/f", "https://nas.local/f", "http://b.example.org/f", "https://u:p@b.example.org/f", "https://b.example.org:8443/f", "//127.0.0.1/f", "file:///c:/x"] {
            assert!(next_hop(from, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn only_public_https_names_may_be_subscribed() {
        assert!(check_url("https://blog.example.org/feed.xml?x=1#top").is_ok_and(|t| t.url == "https://blog.example.org/feed.xml?x=1" && t.path_and_query == "/feed.xml?x=1"));
        for bad in [
            "http://blog.example.org/feed", "ftp://a.org/", "file:///C:/x", "javascript:alert(1)", "https://user:pw@a.org/f", "https://a.org:8443/f", "https://127.0.0.1/f",
            "https://127.0.0.1./f", "https://192.168.1.1./f", "https://[::1]/f", "https://192.168.0.10/f", "https://localhost/f", "https://printer.local/f", "https://nas/f", "https://x.internal/f", "", "   ",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
        assert!(check_url(&format!("https://a.org/{}", "x".repeat(3_000))).is_err());
        assert!(check_url("https://a.org:443/f").is_ok());
    }

    #[test]
    fn adding_the_same_address_twice_gives_the_same_id_and_the_list_is_capped() {
        let (mut hub, id) = hub_with_one();
        assert_eq!(hub.add("https://blog.example/feed.xml#x"), Ok(id));
        for n in 1..MAX_FEEDS {
            hub.add(&format!("https://site{n}.example.org/f")).unwrap();
        }
        assert!(hub.add("https://one-more.example.org/f").is_err());
        assert_eq!(hub.subs.len(), MAX_FEEDS);
    }

    #[test]
    fn a_new_feed_that_cannot_be_read_is_dropped_with_a_reason() {
        let (mut hub, id) = hub_with_one();
        let jobs = hub.start_one(id, 100);
        assert_eq!(jobs.len(), 1);
        let messages = hub.apply(vec![Fetched { id, result: Err(Failure::Parse(ParseError::NotAFeed)), etag: None, last_modified: None }], 101);
        assert_eq!(messages, ["Esse endereço não é um feed RSS ou Atom."]);
        assert!(!hub.has_subs());
    }

    #[test]
    fn a_known_feed_that_fails_is_kept_and_retried_later() {
        let (mut hub, id) = hub_with_one();
        hub.apply(vec![Fetched { id, result: Ok(feed(vec![parsed("a", 50)])), etag: None, last_modified: None }], 100);
        assert!(hub.apply(vec![Fetched { id, result: Err(Failure::Status(503)), etag: None, last_modified: None }], 200).is_empty());
        assert!(hub.subs[0].failed && hub.subs[0].loaded);
        assert!(hub.start_round(200 + REFRESH_SECS, false).is_empty(), "failed feeds wait longer");
        assert_eq!(hub.start_round(200 + RETRY_SECS, false).len(), 1);
    }

    #[test]
    fn refresh_rounds_do_not_overlap_and_unstick_after_a_while() {
        let (mut hub, id) = hub_with_one();
        assert_eq!(hub.start_round(10, false).len(), 1, "never read: due");
        assert!(hub.start_round(20, true).is_empty(), "a round is running");
        assert!(hub.start_one(id, 20).is_empty());
        assert_eq!(hub.start_round(10 + STALE_BUSY_SECS, true).len(), 1, "a lost round does not block forever");
        hub.apply(vec![Fetched { id, result: Ok(feed(vec![])), etag: None, last_modified: None }], 700);
        assert!(hub.start_round(701, false).is_empty(), "just read");
        assert_eq!(hub.start_round(700 + REFRESH_SECS, false).len(), 1);
    }

    #[test]
    fn merging_keeps_read_marks_and_first_seen_dates_and_old_items() {
        let (mut hub, id) = hub_with_one();
        hub.apply(vec![Fetched { id, result: Ok(feed(vec![parsed("a", 100), parsed("b", 0)])), etag: None, last_modified: None }], 1_000);
        assert!(hub.mark_read(Some(id), Some("a")));
        hub.apply(vec![Fetched { id, result: Ok(feed(vec![parsed("c", 300), parsed("a", 100), parsed("b", 0)])), etag: None, last_modified: None }], 2_000);
        let list = &hub.items[&id];
        let keys: Vec<&str> = list.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(keys, ["b", "c", "a"], "b is dated by when it was first seen");
        assert_eq!(list.iter().find(|i| i.key == "b").unwrap().time, 1_000);
        assert!(list.iter().find(|i| i.key == "a").unwrap().read);
        assert!(!list.iter().find(|i| i.key == "c").unwrap().read);
        hub.apply(vec![Fetched { id, result: Ok(feed(vec![parsed("c", 300)])), etag: None, last_modified: None }], 3_000);
        assert_eq!(hub.items[&id].len(), 3, "items that left the feed stay cached");
    }

    #[test]
    fn future_dates_are_pulled_back_and_the_cache_is_capped() {
        let (mut hub, id) = hub_with_one();
        let many: Vec<_> = (0..200).map(|n| parsed(&format!("k{n}"), n)).collect();
        hub.apply(vec![Fetched { id, result: Ok(feed(vec![parsed("future", 9_999_999_999)])), etag: None, last_modified: None }], 1_000);
        assert_eq!(hub.items[&id][0].time, 1_000 + FUTURE_SLACK_SECS);
        hub.apply(vec![Fetched { id, result: Ok(feed(many)), etag: None, last_modified: None }], 2_000);
        assert_eq!(hub.items[&id].len(), feed_parse::MAX_ITEMS);
    }

    #[test]
    fn marking_read_one_feed_or_everything() {
        let (mut hub, a) = hub_with_one();
        let b = hub.add("https://other.example.org/rss").unwrap();
        hub.apply(vec![Fetched { id: a, result: Ok(feed(vec![parsed("a1", 1), parsed("a2", 2)])), etag: None, last_modified: None }, Fetched { id: b, result: Ok(feed(vec![parsed("b1", 3)])), etag: None, last_modified: None }], 10);
        assert!(hub.mark_read(Some(a), None));
        assert_eq!((hub.unread(a), hub.unread(b)), (0, 1));
        assert!(!hub.mark_read(Some(a), None), "nothing left to change");
        assert!(hub.mark_read(None, None));
        assert_eq!(hub.unread(b), 0);
    }

    #[test]
    fn the_ui_json_has_counts_sorted_items_and_plain_values() {
        let (mut hub, id) = hub_with_one();
        hub.apply(vec![Fetched { id, result: Ok(feed(vec![parsed("old", 5), parsed("new", 9)])), etag: None, last_modified: None }], 100);
        let json: serde_json::Value = serde_json::from_str(&hub.json(100)).unwrap();
        assert_eq!(json["unread"], 2);
        assert_eq!(json["feeds"][0]["title"], "Blog");
        assert_eq!(json["items"][0]["key"], "new");
        assert_eq!(json["busy"], false);
        assert!(json["items"][0].get("html").is_none());
    }

    #[test]
    fn forgetting_the_reading_keeps_the_subscriptions() {
        let (mut hub, id) = hub_with_one();
        hub.apply(vec![Fetched { id, result: Ok(feed(vec![parsed("a", 1)])), etag: None, last_modified: None }], 100);
        hub.forget_reading();
        assert!(hub.has_subs() && hub.items.is_empty());
        assert_eq!(hub.start_round(101, false).len(), 1, "read again at the next round");
    }

    #[test]
    fn loaded_files_are_checked_before_they_are_trusted() {
        let sub = |id: u32, url: &str| Sub { id, url: url.into(), title: "t\u{7}\n".into(), checked: 0, failed: false, loaded: true, etag: None, last_modified: None };
        let stored = |key: &str, url: &str| Stored { key: key.into(), title: "x".into(), url: url.into(), time: 1, summary: String::new(), read: false };
        let mut items = HashMap::new();
        items.insert(1, vec![stored("k1", "javascript:alert(1)"), stored("", "https://a.example/"), stored("k3", "https://a.example/3")]);
        items.insert(9, vec![stored("orphan", "https://a.example/")]);
        let hub = Hub::from_parts(vec![sub(1, "https://ok.example.org/f"), sub(2, "http://insecure.example.org/f"), sub(1, "https://dup.example.org/f"), sub(3, "https://192.168.0.1/f")], items);
        assert_eq!(hub.subs.len(), 1);
        assert_eq!(hub.subs[0].title, "t");
        let list = &hub.items[&1];
        assert_eq!(list.iter().map(|i| (i.key.as_str(), i.url.as_str())).collect::<Vec<_>>(), [("k1", ""), ("k3", "https://a.example/3")]);
        assert!(!hub.items.contains_key(&9));
        assert_eq!(hub.next_id, 2);
    }

    #[test]
    fn page_candidates_are_filtered_and_deduplicated() {
        let json = r#"[{"h":"https://a.example/feed","t":"Feed\nA"},{"h":"https://a.example/feed#x","t":"dup"},{"h":"http://a.example/old","t":"http"},
                       {"h":"https://10.0.0.1/f","t":"lan"},{"h":"javascript:1","t":"js"},{"t":"sem href"},{"h":"https://b.example/atom","t":""}]"#;
        let found = candidates(json);
        assert_eq!(found, vec![Candidate { url: "https://a.example/feed".into(), title: "Feed A".into() }, Candidate { url: "https://b.example/atom".into(), title: String::new() }]);
        assert!(candidates("not json").is_empty());
        assert!(candidates(r#"{"h":"https://a.example/f"}"#).is_empty());
        let (mut hub, id) = hub_with_one();
        hub.subs[0].url = "https://a.example/feed".into();
        let shown: serde_json::Value = serde_json::from_str(&hub.candidates_json(&found)).unwrap();
        assert_eq!((shown["feeds"][0]["subscribed"].as_bool(), shown["feeds"][1]["subscribed"].as_bool()), (Some(true), Some(false)));
        let _ = id;
    }
}
