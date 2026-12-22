//! Ad and tracker blocker: decides whether a page request is dropped. Pure
//! decision logic; the engines ask it and the filter lists feed it
//! (`filter_lists.rs`). The rules come from Brave's `adblock` crate (MPL-2.0).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use winit::event_loop::EventLoopProxy;

use adblock::lists::{FilterSet, ParseOptions, RuleTypes};
use adblock::request::Request;
use adblock::Engine;

use crate::list_rules::{for_ublock, without_scriptlets};
use crate::UserEvent;

/// What the user chose in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    /// Tracking and analytics hosts only.
    Trackers,
    /// Trackers and advertising.
    Ads,
}

impl Mode {
    /// `off`, `trackers` or `ads`; anything else is off.
    pub fn parse(text: &str) -> Self {
        match text {
            "trackers" => Self::Trackers,
            "ads" => Self::Ads,
            _ => Self::Off,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Trackers => "trackers",
            Self::Ads => "ads",
        }
    }

    fn from_byte(b: u8) -> Self {
        match b {
            1 => Self::Trackers,
            2 => Self::Ads,
            _ => Self::Off,
        }
    }
}

/// The kind of resource a request loads, in the words the rules use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Script,
    Style,
    Image,
    Media,
    Font,
    Xhr,
    Subdocument,
    Other,
}

/// Per-site blocking level chosen in the page actions menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Only the tracking list (privacy), network only.
    Light,
    /// Follows the global blocker mode (`adblock`).
    Standard,
    /// Ads + trackers and third-party scripts.
    Strict,
}

impl Level {
    /// `light`, `default` or `strict` (Portuguese names accepted too); anything else is unknown.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "light" | "leve" => Some(Self::Light),
            "default" | "padrao" | "padrão" => Some(Self::Standard),
            "strict" | "estrito" => Some(Self::Strict),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Standard => "default",
            Self::Strict => "strict",
        }
    }
}

impl Kind {
    fn rule_type(self) -> &'static str {
        match self {
            Self::Script => "script",
            Self::Style => "stylesheet",
            Self::Image => "image",
            Self::Media => "media",
            Self::Font => "font",
            Self::Xhr => "xmlhttprequest",
            Self::Subdocument => "sub_frame",
            Self::Other => "other",
        }
    }
}

/// What a request is for, as far as blocking cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    /// A page: the main frame or an iframe (the engine may not say which).
    Document,
    Resource(Kind),
}

/// Filter list texts one engine is built from.
#[derive(Default)]
pub struct Lists {
    /// Advertising rules (EasyList); used in `Ads` mode only.
    pub ads: Option<String>,
    /// Tracking rules (EasyPrivacy).
    pub privacy: Option<String>,
    /// uBlock lists: the only ones whose scriptlet rules are used.
    pub ubo: Vec<String>,
    /// The user's own lists (parsed data only).
    pub user: Vec<String>,
    /// Own small list, used when a downloaded one is missing.
    pub fallback: String,
}

/// Compiles the rules the mode needs. Slow for full lists: call it off the UI thread.
/// `None` for `Off`.
pub fn build_engine(mode: Mode, lists: &Lists) -> Option<Engine> {
    let mut set = FilterSet::new(false);
    // Only the ads mode hides page elements; trackers mode stays network-only.
    let rule_types = if mode == Mode::Ads { RuleTypes::All } else { RuleTypes::NetworkOnly };
    let options = ParseOptions { rule_types, ..ParseOptions::default() };
    let mut add = |text: String| {
        set.add_filter_list(text, options.clone());
    };
    match mode {
        Mode::Off => return None,
        Mode::Trackers => {
            add(lists.privacy.as_deref().unwrap_or(&lists.fallback).to_string());
            for text in &lists.user {
                add(without_scriptlets(&for_ublock(text)));
            }
        }
        Mode::Ads => {
            add(without_scriptlets(lists.ads.as_deref().unwrap_or(&lists.fallback)));
            if let Some(privacy) = lists.privacy.as_deref() {
                add(without_scriptlets(privacy));
            }
            lists.ubo.iter().for_each(|text| add(for_ublock(text)));
            for text in &lists.user {
                add(without_scriptlets(&for_ublock(text)));
            }
        }
    }
    let mut engine = Engine::new_with_filter_set(set);
    if mode == Mode::Ads {
        engine.use_resources(crate::scriptlets::resources());
    }
    Some(engine)
}

const CACHE_MAGIC: &[u8; 4] = b"TEC1";
const CACHE_HEADER: usize = 4 + 8 + 1;

fn mode_byte(mode: Mode) -> u8 {
    match mode {
        Mode::Off => 0,
        Mode::Trackers => 1,
        Mode::Ads => 2,
    }
}

/// Wraps compiled rules with a header naming the lists (`key`) and the mode they came from.
pub fn pack_cache(key: u64, mode: Mode, engine: &Engine) -> Vec<u8> {
    let payload = engine.serialize();
    let mut out = Vec::with_capacity(CACHE_HEADER + payload.len());
    out.extend_from_slice(CACHE_MAGIC);
    out.extend_from_slice(&key.to_le_bytes());
    out.push(mode_byte(mode));
    out.extend_from_slice(&payload);
    out
}

/// Rebuilds the rules from `pack_cache` bytes. `None` for a foreign, stale (other `key`
/// or mode), truncated or corrupt file: the caller then compiles from the lists.
pub fn unpack_cache(bytes: &[u8], key: u64, mode: Mode) -> Option<Engine> {
    let (head, payload) = bytes.split_at_checked(CACHE_HEADER)?;
    if &head[..4] != CACHE_MAGIC || head[4..12] != key.to_le_bytes() || head[12] != mode_byte(mode) || mode == Mode::Off {
        return None;
    }
    let mut engine = Engine::default();
    engine.deserialize(payload).ok()?;
    if mode == Mode::Ads {
        engine.use_resources(crate::scriptlets::resources());
    }
    Some(engine)
}

fn mode_slot(mode: Mode) -> usize {
    match mode {
        Mode::Off => 0,
        Mode::Trackers => 1,
        Mode::Ads => 2,
    }
}

struct Inner {
    mode: Mode,
    /// Hosts where the blocker is off (the host and its subdomains).
    allow: HashSet<String>,
    /// Per-site level overrides (host key without `www.`; absent means `Standard`).
    levels: BTreeMap<String, Level>,
    /// One compiled engine per mode (Trackers and Ads); Off never has one.
    engines: [Option<Engine>; 3],
}

struct CachedPageCosmetics {
    url: String,
    site_css: Option<String>,
    scriptlet_js: Option<String>,
    exceptions: Arc<HashSet<String>>,
    generichide: bool,
}

#[derive(Default)]
struct CosmeticPageCache {
    generation: u64,
    entries: Vec<CachedPageCosmetics>,
}

impl CosmeticPageCache {
    fn get_or_build(
        &mut self,
        generation: u64,
        url: &str,
        engine: &Engine,
    ) -> &CachedPageCosmetics {
        if self.generation != generation {
            self.generation = generation;
            self.entries.clear();
        }
        if let Some(pos) = self.entries.iter().position(|e| e.url == url) {
            // Move-to-back as MRU for tiny cache.
            let last = self.entries.len() - 1;
            if pos != last {
                self.entries.swap(pos, last);
            }
            return &self.entries[last];
        }
        let resources = engine.url_cosmetic_resources(url);
        let site_css = {
            let css = hiding_css(resources.hide_selectors);
            (!css.is_empty()).then_some(css)
        };
        let body = resources.injected_script;
        let scriptlet_js = if body.trim().is_empty() || body.len() > MAX_SCRIPT_LEN {
            None
        } else {
            Some(format!("(function(){{\nif(window!==window.top)return;\n{body}\n}})();"))
        };
        if self.entries.len() >= 8 {
            self.entries.remove(0);
        }
        self.entries.push(CachedPageCosmetics {
            url: url.to_string(),
            site_css,
            scriptlet_js,
            exceptions: Arc::new(resources.exceptions),
            generichide: resources.generichide,
        });
        self.entries.last().expect("just pushed")
    }
}

/// Shared decision point. Until rules for the current mode are loaded it blocks nothing.
pub struct Blocker {
    mode_raw: AtomicU8,
    ready_flag: AtomicBool,
    generation: AtomicU64,
    inner: RwLock<Inner>,
    cosmetic_cache: Mutex<CosmeticPageCache>,
}

impl Default for Blocker {
    fn default() -> Self {
        Self {
            mode_raw: AtomicU8::new(0),
            ready_flag: AtomicBool::new(false),
            generation: AtomicU64::new(1),
            inner: RwLock::new(Inner { mode: Mode::Off, allow: HashSet::new(), levels: BTreeMap::new(), engines: std::array::from_fn(|_| None) }),
            cosmetic_cache: Mutex::new(CosmeticPageCache::default()),
        }
    }
}

/// Runs `f` with the lowercase host of an http or https URL without allocating for ASCII hosts.
fn with_http_host_lower<R>(url: &str, f: impl FnOnce(&str) -> R) -> Option<R> {
    if let Some(raw_host) = crate::rules::ascii_http_host(url) {
        if !raw_host.bytes().any(|b| b.is_ascii_uppercase()) {
            return Some(f(raw_host));
        }
        if raw_host.len() <= 253 {
            let mut buf = [0u8; 253];
            for (dst, &src) in buf[..raw_host.len()].iter_mut().zip(raw_host.as_bytes()) {
                *dst = src.to_ascii_lowercase();
            }
            // SAFETY: `raw_host` is valid ASCII.
            let lower = unsafe { std::str::from_utf8_unchecked(&buf[..raw_host.len()]) };
            return Some(f(lower));
        }
    }
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?;
    if host.is_ascii() && host.len() <= 253 {
        let mut buf = [0u8; 253];
        for (dst, &src) in buf[..host.len()].iter_mut().zip(host.as_bytes()) {
            *dst = src.to_ascii_lowercase();
        }
        // SAFETY: `host.is_ascii()` guarantees valid ASCII bytes.
        let lower = unsafe { std::str::from_utf8_unchecked(&buf[..host.len()]) };
        Some(f(lower))
    } else {
        Some(f(&host.to_ascii_lowercase()))
    }
}

/// Lowercase host of an http or https URL.
pub fn host_of(url: &str) -> Option<String> {
    with_http_host_lower(url, str::to_string)
}

fn is_allowed(allow: &HashSet<String>, host: &str) -> bool {
    if allow.is_empty() {
        return false;
    }
    let mut cur = host;
    loop {
        if allow.contains(cur) {
            return true;
        }
        let Some((_, rest)) = cur.split_once('.') else { return false };
        cur = rest;
    }
}

const NET_CACHE_SLOTS: usize = 128;

#[derive(Default, Clone)]
struct NetCacheSlot {
    generation: u64,
    kind: u8,
    url: String,
    page: String,
    blocked: bool,
}

#[derive(Default)]
struct PageDomainSlot {
    page: String,
    host: String,
    etld1: String,
    has_etld1: bool,
}

struct NetCache {
    generation: u64,
    slots: Vec<NetCacheSlot>,
    page_slot: PageDomainSlot,
}

impl Default for NetCache {
    fn default() -> Self {
        Self {
            generation: 0,
            slots: vec![NetCacheSlot::default(); NET_CACHE_SLOTS],
            page_slot: PageDomainSlot::default(),
        }
    }
}

impl NetCache {
    fn clear(&mut self) {
        self.generation = 0;
        for s in &mut self.slots {
            s.generation = 0;
            s.url.clear();
            s.page.clear();
        }
        self.page_slot.page.clear();
        self.page_slot.host.clear();
        self.page_slot.etld1.clear();
        self.page_slot.has_etld1 = false;
    }

    fn clear_for(&mut self, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            for s in &mut self.slots {
                s.generation = 0;
                s.url.clear();
                s.page.clear();
            }
        }
    }

    fn slot_index(url: &str, page: &str, kind: Kind) -> usize {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for b in url.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x100_0000_01b3);
        }
        h ^= u64::from(kind as u8);
        h = h.wrapping_mul(0x100_0000_01b3);
        for b in page.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x100_0000_01b3);
        }
        (h as usize) & (NET_CACHE_SLOTS - 1)
    }

    fn get(&self, generation: u64, url: &str, page: &str, kind: Kind) -> Option<bool> {
        let slot = &self.slots[Self::slot_index(url, page, kind)];
        (slot.generation == generation
            && slot.kind == kind as u8
            && slot.url == url
            && slot.page == page)
            .then_some(slot.blocked)
    }

    fn insert(&mut self, generation: u64, url: &str, page: &str, kind: Kind, blocked: bool) {
        self.clear_for(generation);
        let idx = Self::slot_index(url, page, kind);
        let slot = &mut self.slots[idx];
        slot.generation = generation;
        slot.kind = kind as u8;
        slot.url.clear();
        slot.url.push_str(url);
        slot.page.clear();
        slot.page.push_str(page);
        slot.blocked = blocked;
    }

    fn page_info(&mut self, page: &str) -> (&str, &str, bool) {
        if self.page_slot.page != page {
            self.page_slot.page.clear();
            self.page_slot.page.push_str(page);
            self.page_slot.host.clear();
            self.page_slot.etld1.clear();
            self.page_slot.has_etld1 = false;
            if let Some((host, etld1, has_etld1)) = parse_page_domain(page) {
                self.page_slot.host = host;
                self.page_slot.etld1 = etld1;
                self.page_slot.has_etld1 = has_etld1;
            }
        }
        (&self.page_slot.host, &self.page_slot.etld1, self.page_slot.has_etld1)
    }
}

fn parse_page_domain(page: &str) -> Option<(String, String, bool)> {
    let host = with_http_host_lower(page, str::to_string)?;
    let (etld1, has_etld1) = match psl::domain(host.as_bytes()) {
        Some(d) => {
            let dom = std::str::from_utf8(d.as_bytes()).ok()?;
            let is_reg = d.suffix().as_bytes() != d.as_bytes();
            (dom.to_string(), is_reg)
        }
        None => (host.clone(), false),
    };
    Some((host, etld1, has_etld1))
}

#[inline]
fn host_is_same_site(host: &str, etld1: &str) -> bool {
    host == etld1
        || (host.len() > etld1.len()
            && host.as_bytes()[host.len() - etld1.len() - 1] == b'.'
            && host.ends_with(etld1))
}

fn build_fast_request(
    url: &str,
    page: &str,
    kind: Kind,
    page_host: &str,
    page_etld1: &str,
    page_has_etld1: bool,
) -> Option<Request> {
    if page_has_etld1 {
        if let Some(raw_host) = crate::rules::ascii_http_host(url) {
            let prefix_len = if url.as_bytes().get(4).is_some_and(|&b| b == b's' || b == b'S') { 8 } else { 7 };
            let url_head_lower = !url.as_bytes()[..prefix_len + raw_host.len()].iter().any(u8::is_ascii_uppercase);
            let url_clean = url_head_lower
                && url.is_ascii()
                && !url.as_bytes().iter().any(|&b| b <= b' ' || matches!(b, b'<' | b'>' | b'"' | b'`' | b'{' | b'}' | b'\\'));
            if url_clean && !raw_host.is_empty() {
                let third_party = !host_is_same_site(raw_host, page_etld1);
                return Some(Request::preparsed(url, raw_host, page_host, kind.rule_type(), third_party, "GET"));
            }
        }
    }
    Request::new(url, page, kind.rule_type(), "GET").ok()
}

fn same_site_party(a: &str, b: &str) -> bool {
    fn registrable(host: &str) -> Option<String> {
        psl::domain(host.as_bytes()).and_then(|d| std::str::from_utf8(d.as_bytes()).ok()).map(|s| s.to_ascii_lowercase())
    }
    match (registrable(a), registrable(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b || a.ends_with(&format!(".{b}")) || b.ends_with(&format!(".{a}")),
    }
}

/// True when `url` (a script of the page at `page`) belongs to another site (eTLD+1).
fn is_third_party_url(url: &str, page: &str) -> bool {
    let (Some(resource), Some(document)) = (with_http_host_lower(url, str::to_string), with_http_host_lower(page, str::to_string)) else {
        return false;
    };
    !same_site_party(&resource, &document)
}

thread_local! {
    static TLS_NET_CACHE: RefCell<NetCache> = RefCell::new(NetCache::default());
}

impl Blocker {
    pub fn mode(&self) -> Mode {
        Mode::from_byte(self.mode_raw.load(Ordering::Relaxed))
    }

    /// Replaces the per-site level overrides (only non-`Standard` entries matter).
    pub fn set_levels(&self, levels: Vec<(String, Level)>) {
        let Ok(mut inner) = self.inner.write() else { return };
        let next: BTreeMap<String, Level> = levels.into_iter().filter(|(key, level)| !key.is_empty() && *level != Level::Standard).collect();
        if inner.levels != next {
            inner.levels = next;
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Whether the compiled rules for `mode` are already installed.
    pub fn has_engine(&self, mode: Mode) -> bool {
        self.inner.read().is_ok_and(|inner| mode != Mode::Off && inner.engines[mode_slot(mode)].is_some())
    }

    fn level_for(inner: &Inner, page: &str) -> Level {
        if inner.levels.is_empty() {
            return Level::Standard;
        }
        crate::site_prefs::key_of(page).and_then(|key| inner.levels.get(&key).copied()).unwrap_or(Level::Standard)
    }

    fn effective_mode(inner: &Inner, level: Level) -> Mode {
        match level {
            Level::Light => Mode::Trackers,
            Level::Standard => inner.mode,
            Level::Strict => Mode::Ads,
        }
    }

    /// Applies the user's mode and exception hosts. Returns true when the
    /// compiled rules for the mode are not loaded (the caller must build them).
    pub fn configure(&self, mode: Mode, allow: HashSet<String>) -> bool {
        let Ok(mut inner) = self.inner.write() else { return false };
        inner.mode = mode;
        inner.allow = allow;
        let ready = mode != Mode::Off && inner.engines[mode_slot(mode)].is_some();
        self.mode_raw.store(mode_byte(mode), Ordering::Relaxed);
        self.ready_flag.store(ready, Ordering::Relaxed);
        self.generation.fetch_add(1, Ordering::Relaxed);
        mode != Mode::Off && !ready
    }

    /// Installs rules built for `mode`; a second mode may be installed later for site levels.
    pub fn install(&self, mode: Mode, engine: Engine) {
        if mode == Mode::Off {
            return;
        }
        if let Ok(mut inner) = self.inner.write() {
            inner.engines[mode_slot(mode)] = Some(engine);
            let ready = inner.mode != Mode::Off && inner.engines[mode_slot(inner.mode)].is_some();
            self.ready_flag.store(ready, Ordering::Relaxed);
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Whether the rules for the current mode are loaded.
    pub fn ready(&self) -> bool {
        self.ready_flag.load(Ordering::Relaxed)
    }

    fn blocks_with_cache(&self, url: &str, page: &str, kind: Kind, cache: &mut NetCache) -> bool {
        if !self.ready_flag.load(Ordering::Relaxed) {
            return false;
        }
        let gen = self.generation.load(Ordering::Relaxed);
        if let Some(hit) = cache.get(gen, url, page, kind) {
            return hit;
        }
        let Ok(inner) = self.inner.read() else { return false };
        if inner.mode == Mode::Off {
            return false;
        }
        let level = Self::level_for(&inner, page);
        let effective = Self::effective_mode(&inner, level);
        if effective == Mode::Off {
            return false;
        }
        if !inner.allow.is_empty() && with_http_host_lower(page, |host| is_allowed(&inner.allow, host)).unwrap_or(false) {
            cache.insert(gen, url, page, kind, false);
            return false;
        }
        let Some(engine) = inner.engines[mode_slot(effective)].as_ref() else { return false };
        let (page_host, page_etld1, page_has_etld1) = cache.page_info(page);
        let strict_script = level == Level::Strict && kind == Kind::Script && is_third_party_url(url, page);
        let blocked = strict_script
            || match build_fast_request(url, page, kind, page_host, page_etld1, page_has_etld1) {
                Some(request) => engine.check_network_request(&request).should_block(),
                None => false,
            };
        cache.insert(gen, url, page, kind, blocked);
        blocked
    }

    /// True when the request for `url`, made by the page at `page`, must be dropped.
    /// Never true for the page's own navigation: callers skip main-frame loads.
    pub fn blocks(&self, url: &str, page: &str, kind: Kind) -> bool {
        if !self.ready_flag.load(Ordering::Relaxed) {
            return false;
        }
        TLS_NET_CACHE.with(|cache| self.blocks_with_cache(url, page, kind, &mut cache.borrow_mut()))
    }
}

impl Blocker {
    /// Stylesheet text that hides ad elements on the page at `url`, or `None` when nothing
    /// applies: not the ads mode, rules not loaded, a site with an exception, or no rule matches.
    /// `found` is `None` for the rules of the site itself; with the classes and ids the page
    /// uses it returns the generic rules for those instead.
    pub fn cosmetic_css(&self, url: &str, found: Option<(&[String], &[String])>) -> Option<String> {
        if !self.ready() {
            return None;
        }
        let inner = self.inner.read().ok()?;
        if inner.mode == Mode::Off {
            return None;
        }
        let level = Self::level_for(&inner, url);
        let effective = Self::effective_mode(&inner, level);
        if effective != Mode::Ads {
            return None;
        }
        let engine = inner.engines[mode_slot(Mode::Ads)].as_ref()?;
        let allowed = with_http_host_lower(url, |host| is_allowed(&inner.allow, host))?;
        if allowed {
            return None;
        }
        let gen = self.generation.load(Ordering::Relaxed);
        let mut cache = self.cosmetic_cache.lock().ok()?;
        let cached = cache.get_or_build(gen, url, engine);
        match found {
            None => cached.site_css.clone(),
            Some((classes, ids)) => {
                if cached.generichide {
                    return None;
                }
                let selectors = engine.hidden_class_id_selectors(classes, ids, &cached.exceptions);
                if selectors.is_empty() {
                    return None;
                }
                let css = hiding_css(selectors);
                (!css.is_empty()).then_some(css)
            }
        }
    }
}

/// Longest scriptlet script one page gets; our own scriptlets are far smaller.
const MAX_SCRIPT_LEN: usize = 100_000;

impl Blocker {
    /// Script for the page at `url` made of the scriptlets its rules ask for (`site##+js(...)`),
    /// or `None` when nothing applies: not the ads mode, rules not loaded, a site with an
    /// exception, or no usable rule. The script runs in a function of its own, so its helper
    /// functions never become page globals, and only in the top frame; it must run before the
    /// page's own scripts.
    pub fn scriptlet_js(&self, url: &str) -> Option<String> {
        if !self.ready() {
            return None;
        }
        let inner = self.inner.read().ok()?;
        if inner.mode == Mode::Off {
            return None;
        }
        let level = Self::level_for(&inner, url);
        let effective = Self::effective_mode(&inner, level);
        if effective != Mode::Ads {
            return None;
        }
        let engine = inner.engines[mode_slot(Mode::Ads)].as_ref()?;
        let allowed = with_http_host_lower(url, |host| is_allowed(&inner.allow, host))?;
        if allowed {
            return None;
        }
        let gen = self.generation.load(Ordering::Relaxed);
        let mut cache = self.cosmetic_cache.lock().ok()?;
        cache.get_or_build(gen, url, engine).scriptlet_js.clone()
    }
}

/// Most selectors one stylesheet gets, and the longest selector accepted.
const MAX_SELECTORS: usize = 30_000;
const MAX_SELECTOR_LEN: usize = 500;

#[inline]
fn contains_ascii_ci(haystack: &str, needle: &[u8]) -> bool {
    haystack.as_bytes().windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

/// A selector from a list is data from the network: it must stay one plain selector. A block,
/// a second statement, markup or a CSS function that loads something would make it more.
fn is_plain_selector(selector: &str) -> bool {
    if selector.is_empty()
        || selector.len() > MAX_SELECTOR_LEN
        || selector.starts_with('@')
        || selector.bytes().any(|b| matches!(b, b'{' | b'}' | b';' | b'<') || (b < 0x20 || b == 0x7f))
        || selector.contains("/*")
    {
        return false;
    }
    if selector.as_bytes().contains(&b'(')
        && (contains_ascii_ci(selector, b"url(")
            || contains_ascii_ci(selector, b"image-set(")
            || contains_ascii_ci(selector, b"src(")
            || contains_ascii_ci(selector, b"expression("))
    {
        return false;
    }
    true
}

/// One `display: none` rule per selector (one bad selector then cannot cancel the others),
/// sorted so the result does not depend on hash order. Unsafe selectors are left out.
pub fn hiding_css(selectors: impl IntoIterator<Item = String>) -> String {
    let mut plain: Vec<String> = selectors
        .into_iter()
        .filter_map(|mut s| {
            let trimmed = s.trim();
            if trimmed.is_empty() || !is_plain_selector(trimmed) {
                return None;
            }
            if trimmed.len() != s.len() {
                s = trimmed.to_string();
            }
            Some(s)
        })
        .collect();
    if plain.is_empty() {
        return String::new();
    }
    plain.sort_unstable();
    plain.dedup();
    plain.truncate(MAX_SELECTORS);
    const SUFFIX: &str = "{display:none!important}";
    let total = plain.iter().map(|s| s.len() + SUFFIX.len() + 1).sum();
    let mut out = String::with_capacity(total);
    for (i, s) in plain.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(s);
        out.push_str(SUFFIX);
    }
    out
}

/// Fewest time between two UI updates caused by blocked requests.
const NOTIFY_GAP: Duration = Duration::from_millis(400);

/// Tells the UI that block counts changed, at most once per `NOTIFY_GAP`
/// however many requests are dropped (a page may drop hundreds).
#[derive(Clone)]
pub struct Notifier {
    waiting: Arc<AtomicBool>,
    proxy: EventLoopProxy<UserEvent>,
}

impl Notifier {
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        Self { waiting: Arc::new(AtomicBool::new(false)), proxy }
    }

    pub fn wake(&self) {
        if self.waiting.swap(true, Ordering::Relaxed) {
            return;
        }
        let (waiting, proxy) = (self.waiting.clone(), self.proxy.clone());
        std::thread::spawn(move || {
            std::thread::sleep(NOTIFY_GAP);
            waiting.store(false, Ordering::Relaxed);
            let _ = proxy.send_event(UserEvent::StateChanged);
        });
    }
}

/// Servo's name for what a request loads (its `Destination::as_str`, lowercase; debug names
/// accepted too) in our terms. A document that is not the main frame is an iframe; `None`
/// covers fetch and XHR.
pub fn servo_kind(destination: &str) -> Kind {
    match destination {
        "script" | "Script" | "worker" | "Worker" | "sharedworker" | "SharedWorker"
        | "serviceworker" | "ServiceWorker" | "audioworklet" | "AudioWorklet"
        | "paintworklet" | "PaintWorklet" => Kind::Script,
        "style" | "Style" | "xslt" | "Xslt" => Kind::Style,
        "image" | "Image" => Kind::Image,
        "audio" | "Audio" | "video" | "Video" | "track" | "Track" => Kind::Media,
        "font" | "Font" => Kind::Font,
        "document" | "Document" | "frame" | "Frame" | "iframe" | "IFrame" | "embed" | "Embed"
        | "object" | "Object" => Kind::Subdocument,
        "" | "none" | "None" | "json" | "Json" | "text" | "Text" => Kind::Xhr,
        _ => Kind::Other,
    }
}

/// True when two addresses name the same document: parsed, so letter case of the host, a
/// missing trailing slash on a bare host and default ports do not matter, and the fragment is
/// ignored (it is never sent in a request). Unparsable addresses compare as plain text.
fn same_document(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (url::Url::parse(a), url::Url::parse(b)) {
        (Ok(mut x), Ok(mut y)) => {
            x.set_fragment(None);
            y.set_fragment(None);
            x == y
        }
        _ => false,
    }
}

/// Blocking state of one page view: which navigation is the page's own
/// (never blocked) and how many requests were dropped since it began.
#[derive(Default)]
pub struct PageGuard {
    pending: RefCell<Option<String>>,
    blocked: Cell<u32>,
    cache: RefCell<NetCache>,
}

impl PageGuard {
    /// Clears pending navigation, blocked counter, and per-tab cache (used when claiming a warm view).
    pub fn reset(&self) {
        *self.pending.borrow_mut() = None;
        self.blocked.set(0);
        self.cache.borrow_mut().clear();
    }

    /// The view starts a main-frame navigation to `uri`.
    pub fn navigating(&self, uri: &str) {
        *self.pending.borrow_mut() = Some(uri.to_string());
    }

    /// Requests dropped since the page began loading.
    pub fn blocked(&self) -> u32 {
        self.blocked.get()
    }

    /// Decides one request made by the page at `page`; true means drop it and count it.
    /// The page's own document starts a new count and is never dropped. Any other
    /// document request is an iframe.
    pub fn should_drop(&self, blocker: &Blocker, uri: &str, page: Option<&str>, load: Load) -> bool {
        if blocker.mode() == Mode::Off {
            return false;
        }
        let kind = match load {
            Load::Resource(kind) => kind,
            Load::Document => {
                let own = self.pending.borrow().as_deref().is_some_and(|pending| same_document(pending, uri));
                if own {
                    self.pending.borrow_mut().take();
                    self.blocked.set(0);
                    return false;
                }
                Kind::Subdocument
            }
        };
        let Some(page) = page else { return false };
        if !blocker.ready() {
            return false;
        }
        let drop = blocker.blocks_with_cache(uri, page, kind, &mut self.cache.borrow_mut());
        if drop {
            self.blocked.set(self.blocked.get().saturating_add(1));
        }
        drop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADS: &str = "||ads.example.com^\n||cdn.example.net/banner.js\n";
    const PRIVACY: &str = "||track.example.org^$third-party\n";

    fn lists() -> Lists {
        Lists { ads: Some(ADS.into()), privacy: Some(PRIVACY.into()), fallback: "||fallback.example^\n".into(), ..Lists::default() }
    }

    fn blocker(mode: Mode, allow: &[&str]) -> Blocker {
        let b = Blocker::default();
        b.configure(mode, allow.iter().map(|h| (*h).to_string()).collect());
        b.install(mode, build_engine(mode, &lists()).unwrap());
        b
    }

    fn cosmetic_blocker(mode: Mode, allow: &[&str]) -> Blocker {
        let b = Blocker::default();
        b.configure(mode, allow.iter().map(|h| (*h).to_string()).collect());
        let text = "##.banner-ad\n##div[data-ad=\"1\"]\nnews.example##.promo\nnews.example#@#.banner-ad\n||ads.example.com^\n";
        let lists = Lists { ads: Some(text.into()), privacy: None, fallback: String::new(), ..Lists::default() };
        b.install(mode, build_engine(mode, &lists).unwrap());
        b
    }

    #[test]
    fn cached_rules_block_like_the_compiled_ones() {
        let engine = build_engine(Mode::Ads, &lists()).unwrap();
        let bytes = pack_cache(7, Mode::Ads, &engine);
        let b = Blocker::default();
        b.configure(Mode::Ads, HashSet::new());
        b.install(Mode::Ads, unpack_cache(&bytes, 7, Mode::Ads).unwrap());
        assert!(b.blocks("https://ads.example.com/x.js", "https://news.example/", Kind::Script));
        assert!(!b.blocks("https://good.example/x.js", "https://news.example/", Kind::Script));
    }

    #[test]
    fn a_cache_for_other_lists_or_mode_is_refused() {
        let bytes = pack_cache(7, Mode::Ads, &build_engine(Mode::Ads, &lists()).unwrap());
        assert!(unpack_cache(&bytes, 8, Mode::Ads).is_none(), "lists changed");
        assert!(unpack_cache(&bytes, 7, Mode::Trackers).is_none(), "mode changed");
        assert!(unpack_cache(&bytes, 7, Mode::Off).is_none());
    }

    #[test]
    fn empty_truncated_and_corrupt_caches_are_refused() {
        let bytes = pack_cache(7, Mode::Ads, &build_engine(Mode::Ads, &lists()).unwrap());
        assert!(unpack_cache(&[], 7, Mode::Ads).is_none());
        assert!(unpack_cache(&bytes[..5], 7, Mode::Ads).is_none());
        assert!(unpack_cache(&bytes[..bytes.len() / 2], 7, Mode::Ads).is_none());
        let mut flipped = bytes.clone();
        let mid = flipped.len() / 2;
        flipped[mid] ^= 0xFF;
        assert!(unpack_cache(&flipped, 7, Mode::Ads).is_none());
        assert!(unpack_cache(b"garbage garbage garbage", 7, Mode::Ads).is_none());
    }

    fn names(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn site_rules_hide_elements_only_in_the_ads_mode() {
        let b = cosmetic_blocker(Mode::Ads, &[]);
        let css = b.cosmetic_css("https://news.example/story", None).unwrap();
        assert!(css.contains(".promo{display:none!important}"), "{css}");
        assert!(css.contains("div[data-ad=\"1\"]{display:none!important}"), "{css}");
        assert!(cosmetic_blocker(Mode::Trackers, &[]).cosmetic_css("https://news.example/", None).is_none());
        assert!(Blocker::default().cosmetic_css("https://news.example/", None).is_none());
    }

    #[test]
    fn generic_rules_follow_the_classes_and_ids_of_the_page() {
        let b = cosmetic_blocker(Mode::Ads, &[]);
        let css = b.cosmetic_css("https://other.example/", Some((&names(&["banner-ad", "content"]), &names(&[])))).unwrap();
        assert!(css.contains(".banner-ad{display:none!important}") && !css.contains(".content"), "{css}");
        assert!(b.cosmetic_css("https://other.example/", Some((&names(&["content"]), &names(&[])))).is_none());
    }

    #[test]
    fn a_site_exception_rule_and_the_user_exception_both_turn_hiding_off() {
        let b = cosmetic_blocker(Mode::Ads, &["other.example"]);
        assert!(b.cosmetic_css("https://other.example/", Some((&names(&["banner-ad"]), &names(&[])))).is_none());
        assert!(b.cosmetic_css("https://www.other.example/", None).is_none());
        let css = cosmetic_blocker(Mode::Ads, &[]).cosmetic_css("https://news.example/", Some((&names(&["banner-ad"]), &names(&[]))));
        assert!(css.is_none(), "news.example has #@#.banner-ad");
    }

    fn scriptlet_blocker(mode: Mode, allow: &[&str]) -> Blocker {
        let b = Blocker::default();
        b.configure(mode, allow.iter().map(|h| (*h).to_string()).collect());
        let text = "news.example##+js(set-constant, adsEnabled, false)
news.example##+js(aopr, tracker.start)
news.example##+js(no-such-scriptlet, x)
other.example##+js(remove-attr, onclick, a.ad)
||ads.example.com^
";
        let lists = Lists { ubo: vec![text.into()], ..Lists::default() };
        if let Some(engine) = build_engine(mode, &lists) {
            b.install(mode, engine);
        }
        b
    }

    #[test]
    fn a_scriptlet_rule_becomes_a_call_of_our_own_function() {
        let script = scriptlet_blocker(Mode::Ads, &[]).scriptlet_js("https://news.example/story").unwrap();
        assert!(script.starts_with("(function(){") && script.ends_with("})();"));
        assert!(script.contains("if(window!==window.top)return;"), "top frame only");
        assert!(script.contains("function godriTrap(") && script.contains("function godriSetConstant("));
        assert!(script.contains(r#"godriSetConstant("adsEnabled", "false")"#), "{script}");
        assert!(script.contains(r#"godriAbortOnRead("tracker.start")"#), "{script}");
        assert!(!script.contains("no-such-scriptlet") && !script.contains("godriRemoveAttr"));
    }

    #[test]
    fn scriptlets_count_only_from_the_ublock_lists() {
        let rule = "news.example##+js(set-constant, adsEnabled, false)
||ads.example.com^
";
        let build = |lists: Lists| {
            let b = Blocker::default();
            b.configure(Mode::Ads, HashSet::new());
            b.install(Mode::Ads, build_engine(Mode::Ads, &lists).unwrap());
            b
        };
        let from_easylist = build(Lists { ads: Some(rule.into()), privacy: Some(rule.into()), ..Lists::default() });
        assert_eq!(from_easylist.scriptlet_js("https://news.example/"), None);
        assert!(from_easylist.blocks("https://ads.example.com/a.js", "https://news.example/", Kind::Script));
        let from_ublock = build(Lists { ubo: vec![rule.into()], ..Lists::default() });
        assert!(from_ublock.scriptlet_js("https://news.example/").is_some());
    }

    #[test]
    fn the_common_ublock_scriptlets_are_known_by_name_and_alias() {
        let b = Blocker::default();
        b.configure(Mode::Ads, HashSet::new());
        let text = "a.example##+js(acs, document.write, /ads/)
b.example##+js(abort-current-script, Math.random)
c.example##+js(nowoif)
d.example##+js(aeld, click, /pop/)
e.example##+js(addEventListener-defuser, load)
";
        b.install(Mode::Ads, build_engine(Mode::Ads, &Lists { ubo: vec![text.into()], ..Lists::default() }).unwrap());
        let call = |host: &str, needle: &str| b.scriptlet_js(&format!("https://{host}/")).unwrap_or_default().contains(needle);
        assert!(call("a.example", "godriAbortCurrentScript(\"document.write\", \"/ads/\")"));
        assert!(call("b.example", "godriAbortCurrentScript(\"Math.random\")"));
        assert!(call("c.example", "godriNoWindowOpen()"));
        assert!(call("d.example", "godriDefuseListener(\"click\", \"/pop/\")"));
        assert!(call("e.example", "godriDefuseListener(\"load\")"));
        assert!(call("a.example", "function godriMatcher(") && call("a.example", "function godriTrap("));
    }

    #[test]
    fn redirect_rules_of_the_ublock_lists_do_not_block() {
        let b = Blocker::default();
        b.configure(Mode::Ads, HashSet::new());
        let text = "||stub.example^$script,redirect=noopjs
||plain.example^
";
        b.install(Mode::Ads, build_engine(Mode::Ads, &Lists { ubo: vec![text.into()], ..Lists::default() }).unwrap());
        assert!(!b.blocks("https://stub.example/a.js", "https://news.example/", Kind::Script));
        assert!(b.blocks("https://plain.example/a.js", "https://news.example/", Kind::Script));
    }

    #[test]
    fn the_scriptlets_of_another_site_are_not_sent() {
        let script = scriptlet_blocker(Mode::Ads, &[]).scriptlet_js("https://other.example/").unwrap();
        assert!(script.contains("godriRemoveAttr(") && script.contains("godriWatch"));
        assert!(!script.contains("godriSetConstant("));
        assert_eq!(scriptlet_blocker(Mode::Ads, &[]).scriptlet_js("https://plain.example/"), None);
    }

    #[test]
    fn scriptlets_run_only_in_the_ads_mode_and_not_on_exception_sites() {
        assert_eq!(scriptlet_blocker(Mode::Trackers, &[]).scriptlet_js("https://news.example/"), None);
        assert_eq!(scriptlet_blocker(Mode::Off, &[]).scriptlet_js("https://news.example/"), None);
        assert_eq!(scriptlet_blocker(Mode::Ads, &["news.example"]).scriptlet_js("https://www.news.example/"), None);
        assert_eq!(Blocker::default().scriptlet_js("https://news.example/"), None);
    }

    #[test]
    fn only_web_pages_get_scriptlets() {
        let b = scriptlet_blocker(Mode::Ads, &[]);
        assert_eq!(b.scriptlet_js("godri://start"), None);
        assert_eq!(b.scriptlet_js("not a url"), None);
    }

    #[test]
    fn an_argument_cannot_break_out_of_its_string() {
        let b = Blocker::default();
        b.configure(Mode::Ads, HashSet::new());
        let text = "news.example##+js(set-constant, a, x\\\"); alert(1); (\\\")\n";
        b.install(Mode::Ads, build_engine(Mode::Ads, &Lists { ubo: vec![text.into()], ..Lists::default() }).unwrap());
        let script = b.scriptlet_js("https://news.example/").unwrap_or_default();
        let call = script.lines().find(|l| l.starts_with("godriSetConstant(")).unwrap_or_default();
        assert!(!call.is_empty(), "no call in {script}");
        let inner = call.strip_prefix("godriSetConstant(\"a\", \"").and_then(|c| c.strip_suffix("\")")).unwrap_or("<no call>");
        let bare_quote = inner.char_indices().any(|(i, c)| c == '"' && !inner[..i].ends_with(char::from(92)));
        assert!(!bare_quote, "{script}");
    }

    #[test]
    fn only_web_pages_get_cosmetic_rules() {
        let b = cosmetic_blocker(Mode::Ads, &[]);
        assert!(b.cosmetic_css("file:///C:/x.html", None).is_none());
        assert!(b.cosmetic_css("about:blank", None).is_none());
    }

    #[test]
    fn hiding_css_keeps_plain_selectors_only() {
        let css = hiding_css(names(&[".ad", ".ad", "a[href^=\"https://x.example\"]", ".x{color:red}", ".a;b", "<b>", "@import 'x'", ".u{}", "div[style*=\"url(http://e)\"]", "", ".y /* */", "ul > li.ad"]));
        assert_eq!(css, ".ad{display:none!important}\na[href^=\"https://x.example\"]{display:none!important}\nul > li.ad{display:none!important}");
        let many = (0..MAX_SELECTORS + 10).map(|i| format!(".c{i}"));
        assert_eq!(hiding_css(many).lines().count(), MAX_SELECTORS);
        assert!(hiding_css(names(&[&"a".repeat(MAX_SELECTOR_LEN + 1)])).is_empty());
    }

    #[test]
    fn modes_parse_and_fall_back_to_off() {
        assert_eq!(Mode::parse("ads"), Mode::Ads);
        assert_eq!(Mode::parse("trackers"), Mode::Trackers);
        assert_eq!(Mode::parse("x"), Mode::Off);
        assert_eq!(Mode::parse(Mode::Ads.name()), Mode::Ads);
    }

    #[test]
    fn trackers_mode_ignores_ad_rules() {
        let b = blocker(Mode::Trackers, &[]);
        assert!(b.blocks("https://track.example.org/p.gif", "https://site.com/", Kind::Image));
        assert!(!b.blocks("https://ads.example.com/a.js", "https://site.com/", Kind::Script));
    }

    #[test]
    fn ads_mode_blocks_both_lists() {
        let b = blocker(Mode::Ads, &[]);
        assert!(b.blocks("https://ads.example.com/a.js", "https://site.com/", Kind::Script));
        assert!(b.blocks("https://track.example.org/p.gif", "https://site.com/", Kind::Image));
        assert!(!b.blocks("https://site.com/app.js", "https://site.com/", Kind::Script));
    }

    #[test]
    fn third_party_rule_spares_the_same_site() {
        let b = blocker(Mode::Trackers, &[]);
        assert!(!b.blocks("https://track.example.org/p.gif", "https://track.example.org/", Kind::Image));
    }

    #[test]
    fn exception_covers_the_host_and_its_subdomains() {
        let b = blocker(Mode::Ads, &["site.com"]);
        assert!(!b.blocks("https://ads.example.com/a.js", "https://site.com/", Kind::Script));
        assert!(!b.blocks("https://ads.example.com/a.js", "https://www.site.com/x", Kind::Script));
        assert!(b.blocks("https://ads.example.com/a.js", "https://notsite.com/", Kind::Script));
    }

    #[test]
    fn nothing_is_blocked_while_off_or_not_loaded() {
        let b = Blocker::default();
        assert!(!b.blocks("https://ads.example.com/a.js", "https://site.com/", Kind::Script));
        assert!(b.configure(Mode::Ads, HashSet::new()), "rules must be built for a new mode");
        assert!(!b.ready());
        assert!(!b.blocks("https://ads.example.com/a.js", "https://site.com/", Kind::Script));
        assert!(build_engine(Mode::Off, &lists()).is_none());
    }

    #[test]
    fn rules_built_for_another_mode_are_not_used() {
        let b = blocker(Mode::Ads, &[]);
        assert!(!b.configure(Mode::Ads, HashSet::new()));
        assert!(b.configure(Mode::Trackers, HashSet::new()), "mode change needs a rebuild");
        assert!(!b.blocks("https://ads.example.com/a.js", "https://site.com/", Kind::Script));
    }

    #[test]
    fn a_stale_build_is_not_installed() {
        let b = Blocker::default();
        b.configure(Mode::Trackers, HashSet::new());
        b.install(Mode::Ads, build_engine(Mode::Ads, &lists()).unwrap());
        assert!(!b.ready());
    }

    #[test]
    fn missing_downloads_fall_back_to_the_bundled_list() {
        let none = Lists { fallback: "||fallback.example^\n".into(), ..Lists::default() };
        let b = Blocker::default();
        b.configure(Mode::Ads, HashSet::new());
        b.install(Mode::Ads, build_engine(Mode::Ads, &none).unwrap());
        assert!(b.blocks("https://fallback.example/x.js", "https://site.com/", Kind::Script));
    }

    #[test]
    fn non_web_pages_and_bad_urls_are_not_blocked() {
        let b = blocker(Mode::Ads, &[]);
        assert!(!b.blocks("not a url", "https://site.com/", Kind::Other));
        assert_eq!(host_of("ftp://a.com/"), None);
        assert_eq!(host_of("https://A.Com/x").as_deref(), Some("a.com"));
    }

    #[test]
    fn servo_destinations_map_to_kinds() {
        assert_eq!(servo_kind("Script"), Kind::Script);
        assert_eq!(servo_kind("IFrame"), Kind::Subdocument);
        assert_eq!(servo_kind("None"), Kind::Xhr);
        assert_eq!(servo_kind("Report"), Kind::Other);
        assert_eq!(servo_kind("script"), Kind::Script);
        assert_eq!(servo_kind("iframe"), Kind::Subdocument);
        assert_eq!(servo_kind(""), Kind::Xhr);
        assert_eq!(servo_kind("report"), Kind::Other);
    }

    fn ads_blocker() -> Blocker {
        blocker(Mode::Ads, &[])
    }

    #[test]
    fn the_pages_own_document_is_never_dropped_and_resets_the_count() {
        let (b, guard) = (ads_blocker(), PageGuard::default());
        let page = Some("https://site.com/");
        assert!(guard.should_drop(&b, "https://ads.example.com/a.js", page, Load::Resource(Kind::Script)));
        assert_eq!(guard.blocked(), 1);
        guard.navigating("https://ads.example.com/landing");
        assert!(!guard.should_drop(&b, "https://ads.example.com/landing", page, Load::Document));
        assert_eq!(guard.blocked(), 0);
    }

    #[test]
    fn the_own_document_matches_even_when_the_two_addresses_are_spelled_differently() {
        for (navigation, request) in [
            ("https://Site.com", "https://site.com/"),
            ("https://site.com/page#top", "https://site.com/page"),
            ("https://site.com:443/a", "https://site.com/a"),
            ("https://site.com/a?q=1#x", "https://site.com/a?q=1"),
        ] {
            let (b, guard) = (ads_blocker(), PageGuard::default());
            guard.navigating(navigation);
            assert!(!guard.should_drop(&b, request, Some("https://old.example/"), Load::Document), "{navigation} vs {request}");
        }
    }

    #[test]
    fn a_different_document_does_not_use_up_the_pending_navigation() {
        let (b, guard) = (ads_blocker(), PageGuard::default());
        guard.navigating("https://site.com/");
        assert!(guard.should_drop(&b, "https://ads.example.com/frame.html", Some("https://old.example/"), Load::Document));
        assert!(!guard.should_drop(&b, "https://site.com/", Some("https://old.example/"), Load::Document));
    }

    #[test]
    fn same_document_tells_pages_apart() {
        assert!(!same_document("https://site.com/a", "https://site.com/b"));
        assert!(!same_document("https://site.com/?a=1", "https://site.com/?a=2"));
        assert!(!same_document("http://site.com/", "https://site.com/"));
        assert!(same_document("not a url", "not a url"));
        assert!(!same_document("not a url", "other"));
    }

    #[test]
    fn other_documents_are_checked_as_iframes() {
        let (b, guard) = (ads_blocker(), PageGuard::default());
        guard.navigating("https://site.com/");
        assert!(!guard.should_drop(&b, "https://site.com/", Some("https://site.com/"), Load::Document));
        assert!(guard.should_drop(&b, "https://ads.example.com/frame.html", Some("https://site.com/"), Load::Document));
        assert_eq!(guard.blocked(), 1);
    }

    #[test]
    fn nothing_is_dropped_or_counted_when_off_or_without_a_page() {
        let guard = PageGuard::default();
        assert!(!guard.should_drop(&Blocker::default(), "https://ads.example.com/a.js", Some("https://site.com/"), Load::Resource(Kind::Script)));
        assert!(!guard.should_drop(&ads_blocker(), "https://ads.example.com/a.js", None, Load::Resource(Kind::Script)));
        assert_eq!(guard.blocked(), 0);
    }

    #[test]
    fn fast_request_matches_adblock_request_new_across_cases() {
        let cases = [
            ("https://track.example.org/a.js", "https://www.track.example.org/page", Kind::Script),
            ("https://track.example.org/a.js", "https://other.example.com/page", Kind::Script),
            ("https://ads.example.com/a.js", "https://sub.news.example.co.uk/", Kind::Script),
            ("https://CDN.EXAMPLE.NET/banner.js", "https://example.com/", Kind::Script),
            ("https://127.0.0.1:8080/a.js", "https://127.0.0.1:8080/", Kind::Script),
            ("https://example.com/path?x=1", "https://example.com/", Kind::Xhr),
        ];
        let b = blocker(Mode::Ads, &[]);
        let guard = PageGuard::default();
        let expected: Vec<bool> = {
            let inner = b.inner.read().unwrap();
            let engine = inner.engines[mode_slot(Mode::Ads)].as_ref().unwrap();
            cases
                .iter()
                .map(|(u, p, k)| engine.check_network_request(&Request::new(u, p, k.rule_type(), "GET").unwrap()).should_block())
                .collect()
        };
        for ((u, p, k), want) in cases.into_iter().zip(expected) {
            assert_eq!(b.blocks(u, p, k), want, "{u} on {p}");
            assert_eq!(guard.should_drop(&b, u, Some(p), Load::Resource(k)), want, "guard {u} on {p}");
        }
    }

    #[test]
    fn user_list_rules_block_and_never_bring_scriptlets() {
        let lists = Lists {
            ads: Some("||ads.example^\n".into()),
            user: vec!["||custom.example^\nnews.example##+js(set-constant, a, b)\n##.user-ad\n".into()],
            ..Lists::default()
        };
        let b = Blocker::default();
        b.configure(Mode::Ads, HashSet::new());
        b.install(Mode::Ads, build_engine(Mode::Ads, &lists).unwrap());
        assert!(b.blocks("https://custom.example/x.js", "https://plain.example/", Kind::Script));
        assert!(b.blocks("https://ads.example/x.js", "https://plain.example/", Kind::Script));
        assert_eq!(b.scriptlet_js("https://news.example/"), None);
        assert!(b.cosmetic_css("https://news.example/", None).unwrap_or_default().contains(".user-ad"));
    }

    #[test]
    fn levels_parse_and_fall_back_to_standard() {
        assert_eq!(Level::parse("light"), Some(Level::Light));
        assert_eq!(Level::parse("leve"), Some(Level::Light));
        assert_eq!(Level::parse("default"), Some(Level::Standard));
        assert_eq!(Level::parse("padrao"), Some(Level::Standard));
        assert_eq!(Level::parse("strict"), Some(Level::Strict));
        assert_eq!(Level::parse("estrito"), Some(Level::Strict));
        assert_eq!(Level::parse("bogus"), None);
        assert_eq!(Level::Strict.name(), "strict");
    }

    fn level_lists() -> Lists {
        Lists {
            ads: Some("||ads.example^\n##.banner-ad\n".into()),
            privacy: Some("||track.example^$third-party\n".into()),
            fallback: "||fallback.example^\n".into(),
            ..Lists::default()
        }
    }

    #[test]
    fn per_site_levels_pick_the_engine_and_strict_drops_third_party_scripts() {
        let lists = level_lists();
        let b = Blocker::default();
        b.configure(Mode::Ads, HashSet::new());
        b.install(Mode::Ads, build_engine(Mode::Ads, &lists).unwrap());
        b.install(Mode::Trackers, build_engine(Mode::Trackers, &lists).unwrap());
        b.set_levels(vec![("light.example".into(), Level::Light), ("strict.example".into(), Level::Strict)]);
        // Default site follows the global Ads mode.
        assert!(b.blocks("https://ads.example/a.js", "https://plain.example/", Kind::Script));
        assert!(b.blocks("https://track.example/t.gif", "https://plain.example/", Kind::Image));
        // Light site only uses the tracking list engine (also through www.).
        assert!(b.blocks("https://track.example/t.gif", "https://www.light.example/", Kind::Image));
        assert!(!b.blocks("https://ads.example/a.js", "https://light.example/", Kind::Script));
        // Strict site blocks ads and every third-party script, but not its own.
        assert!(b.blocks("https://ads.example/a.js", "https://strict.example/", Kind::Script));
        assert!(b.blocks("https://cdn.other.example/app.js", "https://strict.example/", Kind::Script));
        assert!(b.blocks("https://cdn.other.example/app.js", "https://www.strict.example/", Kind::Script));
        assert!(!b.blocks("https://strict.example/app.js", "https://strict.example/", Kind::Script));
        assert!(!b.blocks("https://sub.strict.example/app.js", "https://strict.example/", Kind::Script));
    }

    #[test]
    fn strict_loads_the_ads_engine_even_when_the_global_mode_is_trackers() {
        let lists = level_lists();
        let b = Blocker::default();
        b.configure(Mode::Trackers, HashSet::new());
        b.install(Mode::Trackers, build_engine(Mode::Trackers, &lists).unwrap());
        b.set_levels(vec![("strict.example".into(), Level::Strict)]);
        assert!(b.blocks("https://track.example/t.gif", "https://strict.example/", Kind::Image));
        assert!(!b.blocks("https://ads.example/a.js", "https://strict.example/", Kind::Script), "no ads engine yet");
        b.install(Mode::Ads, build_engine(Mode::Ads, &lists).unwrap());
        assert!(b.blocks("https://ads.example/a.js", "https://strict.example/", Kind::Script));
        assert!(b.blocks("https://cdn.other.example/app.js", "https://strict.example/", Kind::Script));
    }

    #[test]
    fn allow_list_wins_over_strict_and_cosmetics_respect_levels() {
        let lists = level_lists();
        let b = Blocker::default();
        b.configure(Mode::Ads, ["strict.example".to_string()].into_iter().collect());
        b.install(Mode::Ads, build_engine(Mode::Ads, &lists).unwrap());
        b.set_levels(vec![("strict.example".into(), Level::Strict)]);
        assert!(!b.blocks("https://cdn.other.example/app.js", "https://strict.example/", Kind::Script));
        let c = cosmetic_blocker(Mode::Ads, &[]);
        c.set_levels(vec![("light.example".into(), Level::Light), ("strict.example".into(), Level::Strict)]);
        assert!(c.cosmetic_css("https://light.example/", None).is_none());
        assert!(c.cosmetic_css("https://strict.example/", None).is_some());
    }
}
