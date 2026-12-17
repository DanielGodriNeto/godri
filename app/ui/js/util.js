(function (T) {
  "use strict";
  const GROUP_COLORS = ["#4fa3a5", "#d9a441", "#8fb36a", "#c9788a", "#6f9fd8", "#c27a5a", "#9b8fd0"];
  const ENGINES = {
    duckduckgo: { name: "DuckDuckGo", url: "https://duckduckgo.com/?q=" },
    google: { name: "Google", url: "https://www.google.com/search?q=" },
    bing: { name: "Bing", url: "https://www.bing.com/search?q=" },
    brave: { name: "Brave Search", url: "https://search.brave.com/search?q=" },
    startpage: { name: "Startpage", url: "https://www.startpage.com/do/search?q=" },
  };

  /* "g rust" searches Google for "rust": a nickname plus a space picks the engine for one query. */
  const NICKNAMES = { d: "duckduckgo", g: "google", b: "bing", br: "brave", sp: "startpage" };

  /* User engines: {name, nick, url} with "%s" where the query goes. Only http(s) templates with %s count. */
  const validEngine = (e) => !!e && /^[a-z0-9]{1,8}$/i.test(e.nick || "") && !!(e.name || "").trim() && /^https?:\/\/[^\s]+$/i.test(e.url || "") && (e.url || "").includes("%s");
  const customEngines = (settings) => ((settings && settings.customEngines) || []).filter(validEngine);
  const fillEngine = (e, query) => e.url.split("%s").join(encodeURIComponent(query));

  function nickname(text, custom) {
    const m = /^(\S+)\s+(\S.*)$/.exec(text.trim());
    if (!m) return null;
    const key = m[1].toLowerCase();
    const own = (custom || []).find((e) => e.nick.toLowerCase() === key);
    if (own) return { nick: key, engine: "custom:" + own.nick, name: own.name, query: m[2], url: fillEngine(own, m[2]) };
    const built = NICKNAMES[key];
    if (!built) return null;
    return { nick: key, engine: built, name: ENGINES[built].name, query: m[2], url: ENGINES[built].url + encodeURIComponent(m[2]) };
  }

  /* Plain text typed with a custom default engine becomes a URL here; the core only knows the built-in engines. */
  function customSearchUrl(settings, text) {
    const key = settings && settings.searchEngine;
    if (typeof key !== "string" || !key.startsWith("custom:")) return null;
    const e = customEngines(settings).find((x) => "custom:" + x.nick === key);
    return e ? fillEngine(e, text) : null;
  }

  function engineName(settings) {
    const key = settings.searchEngine;
    const own = typeof key === "string" && key.startsWith("custom:") ? customEngines(settings).find((x) => "custom:" + x.nick === key) : null;
    return own ? own.name : (ENGINES[key] || ENGINES.duckduckgo).name;
  }

  const isInternal = (u) => typeof u === "string" && u.startsWith("godri://");

  function host(u) {
    try { return new URL(u).hostname.replace(/^www\./, ""); } catch (e) { return ""; }
  }

  function splitUrl(u) {
    try {
      const x = new URL(u);
      const rest = x.pathname.replace(/\/$/, "") + x.search + x.hash;
      return { scheme: x.protocol + "//", host: x.host, rest, secure: x.protocol === "https:" };
    } catch (e) { return null; }
  }

  function looksLikeUrl(t) {
    t = t.trim();
    if (!t || /\s/.test(t)) return false;
    return /^[a-z][a-z0-9+.-]*:\/\//i.test(t) || /^localhost(:\d+)?(\/|$)/i.test(t) || /^[^\s/]+\.[a-z]{2,}(:\d+)?(\/|$)/i.test(t);
  }

  function hash(s) {
    let n = 0;
    for (let i = 0; i < s.length; i++) n = (n * 31 + s.charCodeAt(i)) >>> 0;
    return n;
  }
  const tileColor = (s) => ["#e8b98f", "#9fcfd0", "#c9d6a3", "#e3a9b6", "#a9c3e6", "#e0c27c", "#c4bbe6"][hash(s || "?") % 7];
  const groupColor = (name) => GROUP_COLORS[hash(name || "") % GROUP_COLORS.length];
  const letter = (t, u) => ((t || host(u) || "?").trim()[0] || "?").toUpperCase();

  function fuzzy(q, text) {
    q = q.toLowerCase(); text = text.toLowerCase();
    if (!q) return 0;
    const at = text.indexOf(q);
    if (at >= 0) return 100 - at + (at === 0 ? 40 : 0) - (text.length - q.length) * 0.1;
    let ti = 0, score = 0, streak = 0;
    for (const c of q) {
      const f = text.indexOf(c, ti);
      if (f < 0) return -1;
      streak = f === ti ? streak + 1 : 0;
      score += 4 + streak * 3 - Math.min(f - ti, 6);
      ti = f + 1;
    }
    return score;
  }

  const DAY_FMT = new Intl.DateTimeFormat("pt-BR", { weekday: "long", day: "numeric", month: "long" });
  const HHMM_FMT = new Intl.DateTimeFormat("pt-BR", { hour: "2-digit", minute: "2-digit" });
  const dayCache = new Map();
  function dayLabel(ts) {
    const d = new Date(ts * 1000), n = new Date();
    const day = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
    const diff = Math.round((day(n) - day(d)) / 864e5);
    if (diff <= 0) return "Hoje";
    if (diff === 1) return "Ontem";
    const key = d.getFullYear() + "-" + d.getMonth() + "-" + d.getDate();
    let label = dayCache.get(key);
    if (!label) { label = DAY_FMT.format(d); if (dayCache.size > 64) dayCache.clear(); dayCache.set(key, label); }
    return label;
  }
  const hhmm = (ts) => HHMM_FMT.format(new Date(ts * 1000));
  const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
  const baseName = (p) => String(p || "").split(/[\\/]/).pop();

  function debounce(fn, ms) {
    let t;
    return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); };
  }

  function deepMerge(base, over) {
    if (Array.isArray(base) || typeof base !== "object" || base === null) return over === undefined ? base : over;
    const out = {};
    for (const k of Object.keys(base)) out[k] = deepMerge(base[k], over && over[k]);
    if (over && typeof over === "object") for (const k of Object.keys(over)) if (!(k in out)) out[k] = over[k];
    return out;
  }
  const clone = (o) => JSON.parse(JSON.stringify(o));

  const reducedMotion = () => !!(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches);

  function copyText(s) {
    try { return navigator.clipboard.writeText(s); } catch (e) { return Promise.reject(e); }
  }

  T.util = { GROUP_COLORS, ENGINES, NICKNAMES, nickname, customEngines, validEngine, customSearchUrl, engineName, isInternal, host, splitUrl, looksLikeUrl, tileColor, groupColor, letter, fuzzy, dayLabel, hhmm, clamp, baseName, debounce, deepMerge, clone, copyText, reducedMotion };
})((window.T = window.T || {}));
