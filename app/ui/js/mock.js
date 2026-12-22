/* Mock core: runs when window.ipc is missing so every feature can be clicked through. */
(function (T) {
  "use strict";
  const U = T.util;
  const now = Math.floor(Date.now() / 1000);
  const HEAVY = /youtube|github|figma|google|slack|linear|amazon|mercadolivre|gmail/;

  let nextId = 100;
  let tileSet = null; /* the set the core remembers; S.tile shows it only while the active tab is in it */
  const closed = [];
  const S = {
    tabs: [
      tab(1, "https://www.rust-lang.org/", "Rust Programming Language", "servo", { group: "Rust" }),
      tab(2, "https://doc.rust-lang.org/book/", "The Rust Programming Language - Book", "servo", { group: "Rust" }),
      tab(3, "https://github.com/servo/servo", "servo/servo: The Servo Browser Engine", "chromium", { group: "Rust", active: true, audible: true }),
      tab(4, "https://news.ycombinator.com/", "Hacker News", "servo", { pinned: true }),
      tab(5, "https://mail.google.com/", "Caixa de entrada (12) - Gmail", "chromium", { pinned: true, audible: true, muted: true }),
      tab(6, "https://www.youtube.com/watch?v=abc", "Lo-fi Rust coding mix - YouTube", "chromium", { hibernated: true }),
      tab(7, "https://en.wikipedia.org/wiki/Web_browser", "Web browser - Wikipedia", "servo", { group: "Estudos", groupSuggested: true, groupWhy: ["wikipedia", "browser"] }),
      tab(8, "https://developer.mozilla.org/en-US/docs/Web/CSS", "CSS: Cascading Style Sheets | MDN", "servo", { group: "Estudos", groupSuggested: true, groupWhy: ["docs", "css"] }),
      tab(9, "godri://start", "Nova aba", "internal", {}),
      tab(10, "https://www.mercadolivre.com.br/", "Monitor ultrawide 34 polegadas curvo 165Hz com um título muito comprido para testar a elipse", "chromium", { group: "Mercado", hibernated: true }),
      tab(11, "https://www.amazon.com.br/", "Amazon.com.br", "chromium", { group: "Mercado" }),
      tab(12, "https://linear.app/godri/active", "Linear - Sprint 42", "chromium", { workspace: "Trabalho", pinned: true }),
      tab(13, "https://www.figma.com/file/x", "Godri UI - Figma", "chromium", { workspace: "Trabalho", group: "Design" }),
      tab(14, "https://docs.google.com/document/d/x", "Roadmap Q1 - Documentos Google", "chromium", { workspace: "Trabalho" }),
      tab(15, "https://dribbble.com/shots", "Dribbble - Discover the World's Top Designers", "servo", { workspace: "Trabalho", group: "Design" }),
      tab(16, "https://app.slack.com/client", "Slack | #browser", "chromium", { workspace: "Trabalho", hibernated: true }),
      tab(17, "https://example.com/", "Example Domain", "servo", { workspace: "Trabalho", loading: true }),
      tab(18, "https://example.org/", "Example Domain", "chromium", { workspace: "Agentes", agent: true }),
      tab(19, "https://accounts.example.com/login", "Entrar", "chromium", { workspace: "Agentes", agent: true, agentWaiting: "Campo de senha na página", agentWaitingBy: "godri" }),
    ],
    closedCount: 0,
    workspaces: ["Geral", "Trabalho", "Agentes"],
    agent: { enabled: true, active: true },
    obscura: { stealth: false, needsNotice: true, noticeVersion: 1, noticeText: "Aviso de exemplo (modo de teste).", binary: "ready" },
    blocker: { mode: "ads", ready: true },
    ai: { configured: false, ready: false, kind: null, baseUrl: null, model: null, needsKey: false, keyHints: {} },
    webPanels: [{ id: 1, title: "Chat", url: "https://chat.example.com/", zoom: 1, mobile: false }],
    webPanel: null,
    panelUnread: { 1: 3 },
    tileLayouts: [],
    groups: [
      { name: "Rust", color: "#4fa3a5" }, { name: "Estudos", color: "#8fb36a" },
      { name: "Mercado", color: "#d9a441" }, { name: "Design", color: "#c9788a" },
    ],
    bookmarks: [
      bm(1, "https://www.rust-lang.org/", "Rust", "Favoritos"), bm(2, "https://news.ycombinator.com/", "Hacker News", "Favoritos"),
      bm(3, "https://github.com/", "GitHub", "Dev"), bm(4, "https://developer.mozilla.org/", "MDN Web Docs", "Dev"),
      bm(5, "https://crates.io/", "crates.io: Rust Package Registry", "Dev"), bm(6, "https://www.mercadolivre.com.br/", "Mercado Livre", "Compras"),
      bm(7, "https://www.amazon.com.br/", "Amazon.com.br", "Compras"), bm(8, "https://web.dev/", "web.dev", "Dev"),
      bm(9, "https://www.youtube.com/", "YouTube", "Favoritos"), bm(10, "https://servo.org/", "Servo, the embeddable, independent, memory-safe, modular, parallel web rendering engine", "Dev"),
    ],
    history: [],
    notes: [
      { id: 1, text: "Testar o swap de motor em páginas com WebGL.\nVer se Servo aguenta o Figma.", url: "https://www.figma.com/file/x", time: now - 3600 },
      { id: 2, text: "Ideia: agrupar abas por domínio e por assunto.", url: null, time: now - 86400 },
      { id: 3, text: "Comprar monitor ultrawide até sexta.", url: "https://www.mercadolivre.com.br/", time: now - 3 * 86400 },
    ],
    reading: [
      { id: 1, url: "https://blog.rust-lang.org/", title: "Rust Blog", time: now - 7200 },
      { id: 2, url: "https://css-tricks.com/", title: "CSS-Tricks - Tips, Tricks, and Techniques", time: now - 90000 },
      { id: 3, url: "https://paulgraham.com/", title: "Paul Graham: Essays", time: now - 200000 },
    ],
    sessions: [
      { id: 1, name: "Pesquisa da faculdade", time: now - 90000, tabs: 6, workspaces: ["Geral", "Estudos"] },
    ],
    downloads: [
      { id: 1, url: "https://example.com/godri-0.3.zip", file: "C:\\Users\\exemplo\\Downloads\\godri-0.3.zip", state: "done" },
      { id: 2, url: "https://example.com/video-grande.mp4", file: "C:\\Users\\exemplo\\Downloads\\video-grande-com-nome-longo.mp4", state: "running" },
      { id: 3, url: "https://example.com/relatorio.pdf", file: "C:\\Users\\exemplo\\Downloads\\relatorio.pdf", state: "failed" },
      { id: 4, url: "https://example.com/fonte.ttf", file: "C:\\Users\\exemplo\\Downloads\\fonte.ttf", state: "done" },
    ],
    memory: { appMB: 0, liveTabs: 0, hibernatedTabs: 0 },
    settings: {
      theme: "dark", adblock: "ads", adblockAllow: ["example.org"], accent: "#ef7d42", themeStyle: "koi", density: "comfortable", tabPosition: "top", panelSide: "left", showStatusBar: true,
      downloadDir: "C:\\Users\\exemplo\\Downloads", pdfOrientation: "portrait", pdfMargins: "normal", pdfPaper: "a4", pdfHeaderFooter: false, pdfBackgrounds: false,
      searchEngine: "duckduckgo", enginePolicy: "auto", hibernateMinutes: 10, autoGroup: true, gestures: true, rocker: true, passwords: true, restoreSession: true,
      startPage: {
        speedDial: [
          { title: "YouTube", url: "https://youtube.com" }, { title: "GitHub", url: "https://github.com" },
          { title: "Rust", url: "https://www.rust-lang.org" }, { title: "MDN", url: "https://developer.mozilla.org" },
          { title: "Wikipedia", url: "https://pt.wikipedia.org" }, { title: "Hacker News", url: "https://news.ycombinator.com", group: "Compras" },
          { title: "Mercado Livre", url: "https://www.mercadolivre.com.br", group: "Compras" }, { title: "Amazon", url: "https://www.amazon.com.br", group: "Compras" },
          { title: "Booking", url: "https://www.booking.com", group: "Viagens" },
        ],
        showClock: true, showWeather: true, showStats: true, city: "Salvador", background: "default",
      },
    },
  };
  S.history = [
    ["https://github.com/servo/servo", "servo/servo: The Servo Browser Engine"], ["https://www.rust-lang.org/", "Rust Programming Language"],
    ["https://doc.rust-lang.org/book/", "The Rust Programming Language - Book"], ["https://news.ycombinator.com/", "Hacker News"],
    ["https://developer.mozilla.org/en-US/docs/Web/CSS", "CSS: Cascading Style Sheets | MDN"], ["https://www.youtube.com/watch?v=abc", "Lo-fi Rust coding mix - YouTube"],
    ["https://crates.io/", "crates.io: Rust Package Registry"], ["https://web.dev/", "web.dev"], ["https://www.figma.com/file/x", "Godri UI - Figma"],
    ["https://en.wikipedia.org/wiki/Web_browser", "Web browser - Wikipedia"], ["https://www.mercadolivre.com.br/", "Mercado Livre"],
    ["https://dribbble.com/shots", "Dribbble"], ["https://example.com/", "Example Domain"], ["https://servo.org/", "Servo"],
  ].map((r, i) => ({ id: i + 1, url: r[0], title: r[1], time: now - i * 2400 - (i > 7 ? 86400 : 0) }));

  function tab(id, url, title, engine, o) {
    return Object.assign({ id, url, title, engine, active: false, pinned: false, hibernated: false, loading: false, group: null, groupSuggested: false, groupWhy: [], workspace: "Geral", zoom: 1, reader: false, canBack: true, canForward: false, audible: false, muted: false, blocked: 0, private: false }, o);
  }
  function bm(id, url, title, folder) { return { id, url, title, folder }; }

  /* The core's blocker: unknown modes mean off (settings.rs). Allowed hosts and subdomains count nothing. */
  function blockerMode(v) { return v === "trackers" || v === "ads" ? v : "off"; }
  function blockedFor(t) {
    const host = U.isInternal(t.url) ? "" : U.host(t.url);
    const mode = S.blocker.mode;
    if (mode === "off" || !host) return 0;
    if ((S.settings.adblockAllow || []).some((a) => host === a || host.endsWith("." + a))) return 0;
    return (mode === "ads" ? 12 : 5) + ((host.length * 7) % 30);
  }

  const find = (id) => S.tabs.find((t) => t.id === id);
  const active = () => S.tabs.find((t) => t.active);

  function engineFor(url) {
    if (U.isInternal(url)) return "internal";
    const p = S.settings.enginePolicy;
    if (p === "servo" || p === "chromium") return p;
    return HEAVY.test(url) ? "chromium" : "servo";
  }

  function resolve(text) {
    text = text.trim();
    if (U.isInternal(text)) return text;
    if (U.looksLikeUrl(text)) return /^[a-z][a-z0-9+.-]*:\/\//i.test(text) ? text : "https://" + text;
    return (U.ENGINES[S.settings.searchEngine] || U.ENGINES.duckduckgo).url + encodeURIComponent(text);
  }

  function titleFor(url, text) {
    if (url === "godri://start") return "Nova aba";
    if (url === "godri://settings") return "Configurações";
    return U.host(url) === U.host(U.ENGINES.duckduckgo.url) || /[?&]q=/.test(url) ? "Pesquisa: " + text : U.host(url) || text;
  }

  function setActive(id) { S.tabs.forEach((t) => { t.active = t.id === id; }); const t = find(id); if (t) t.hibernated = false; }

  function addHistory(url, title) {
    if (U.isInternal(url)) return;
    S.history = S.history.filter((h) => h.url !== url);
    S.history.unshift({ id: nextId++, url, title, time: Math.floor(Date.now() / 1000) });
    S.history = S.history.slice(0, 300);
  }

  function load(t) {
    t.loading = true;
    emit();
    setTimeout(() => { t.loading = false; emit(); }, 1100);
  }

  function openIn(t, text) {
    const url = resolve(text);
    t.reader = false; t.url = url; t.engine = engineFor(url); t.title = titleFor(url, text); t.hibernated = false;
    if (!t.private) addHistory(url, t.title);
    if (!U.isInternal(url)) load(t);
  }

  function closeTab(id) {
    const i = S.tabs.findIndex((t) => t.id === id);
    if (i < 0) return;
    const [t] = S.tabs.splice(i, 1);
    if (!U.isInternal(t.url) || t.url !== "godri://start") closed.push(t);
    if (t.active) {
      const same = S.tabs.filter((x) => x.workspace === t.workspace);
      const next = same[Math.min(i, same.length - 1)] || S.tabs[0];
      if (next) setActive(next.id);
    }
    if (!S.tabs.length) S.tabs.push(tab(nextId++, "godri://start", "Nova aba", "internal", { active: true }));
  }

  function newTab(url) {
    const u = url || "godri://start";
    const t = tab(nextId++, u, titleFor(u, u), engineFor(u), {});
    S.tabs.push(t);
    setActive(t.id);
    if (!U.isInternal(u)) { addHistory(u, t.title); load(t); }
  }

  /* Per-site choices, as the core keeps them (site_prefs.rs): host without "www." to {zoom, images, scripts, never_hibernate}. */
  const sitePrefs = {};
  /* Per-site Boosts (boosts.rs): host without "www." to {host, tint, font, dark, zapped, css}. */
  const boosts = {};
  function mockCss(raw) {
    if (raw == null) return { ok: true, css: null };
    const text = String(raw).trim();
    if (!text) return { ok: true, css: null };
    if (text.length > 16384) return { ok: false, message: "CSS acima do limite de 16 KiB." };
    const compact = text.toLowerCase().replace(/\/\*[\s\S]*?\*\//g, "").replace(/\s+/g, "");
    for (const bad of ["@import", "url(", "expression(", "</style", "javascript:", "vbscript:", "-moz-binding", "behavior:", "http:", "https:", "data:", "blob:", "file:", "ftp:", "//", "\\", "image-set("]) {
      if (compact.includes(bad)) return { ok: false, message: "CSS recusado: sem @import, url(), expressões, endereços remotos ou </style>." };
    }
    return { ok: true, css: text };
  }
  function mockSelector(s) {
    if (typeof s !== "string") return false;
    const text = s.trim();
    if (!text || text.length > 240 || text.includes("/*")) return false;
    for (const ch of "{};@<>`,\\") if (text.includes(ch)) return false;
    for (let i = 0; i < text.length; i++) if (text.charCodeAt(i) < 32) return false;
    return /[A-Za-z0-9#.*:\[]/.test(text);
  }
  function normBoost(host, raw) {
    const b = raw && typeof raw === "object" ? raw : {};
    let tint = null;
    if (b.tint && [b.tint.h, b.tint.s, b.tint.l].every((v) => typeof v === "number" && isFinite(v))) {
      tint = { h: ((b.tint.h % 360) + 360) % 360, s: U.clamp(b.tint.s, 0, 100), l: U.clamp(b.tint.l, 0, 100) };
    }
    const font = typeof b.font === "string" && b.font.trim() ? b.font.trim().slice(0, 80) : null;
    const zapped = [];
    for (const s of Array.isArray(b.zapped) ? b.zapped : []) {
      if (zapped.length >= 200) break;
      if (mockSelector(s) && !zapped.includes(s.trim())) zapped.push(s.trim());
    }
    const css = typeof b.css === "string" && b.css.trim() ? b.css.trim() : null;
    return { host, tint, font, dark: !!b.dark, zapped, css };
  }
  function mockBoostCss(b) {
    if (!b) return "";
    let css = "";
    if (b.tint) { const c = "hsl(" + Math.round(b.tint.h) + " " + Math.round(b.tint.s) + "% " + Math.round(b.tint.l) + "%)"; css += ":root{--godri-boost-tint:" + c + ";accent-color:" + c + "!important}\n"; }
    if (b.font) css += "body,body *{font-family:" + b.font + "!important}\n";
    if (b.dark) css += "html{color-scheme:dark!important}\n";
    for (const sel of b.zapped || []) css += sel + "{display:none!important}\n";
    if (b.css) css += b.css + "\n";
    return css;
  }
  function applyMockBoost(key, b) {
    const t = active();
    if (!t || t.private || t.agent || siteKey(t) !== key) return;
    let el = document.getElementById("mock-boost-style");
    if (!b || !(b.tint || b.font || b.dark || (b.zapped && b.zapped.length) || b.css)) { if (el) el.remove(); return; }
    if (!el) { el = document.createElement("style"); el.id = "mock-boost-style"; document.head.appendChild(el); }
    el.textContent = mockBoostCss(b);
  }
  function boostSite() {
    const t = active();
    if (!t || t.private || t.agent) return { error: "Aba privada ou do agente: Boosts não são aplicados aqui." };
    if (U.isInternal(t.url)) return { error: "Esta página não tem Boost." };
    const key = siteKey(t);
    if (!key) return { error: "Esta página não tem Boost." };
    return { key, supported: t.engine === "chromium" };
  }
  function replyBoost(r) { setTimeout(() => window.godri && window.godri.onBoost && window.godri.onBoost(r), 0); }
  const siteKey = (t) => (t && !T.util.isInternal(t.url) ? T.util.host(t.url).replace(/^www\./, "") : null);
  function siteView(t) {
    const key = siteKey(t);
    if (!key) return null;
    const p = sitePrefs[key] || {};
    return { host: key, zoom: p.zoom == null ? null : p.zoom, images: p.images !== false, scripts: p.scripts !== false, neverHibernate: p.never_hibernate === true, scriptsSupported: t.engine === "chromium", boost: !!boosts[key] };
  }

  function recompute() {
    S.site = siteView(active());
    const live = S.tabs.filter((t) => !t.hibernated && t.engine !== "internal").length;
    const hib = S.tabs.filter((t) => t.hibernated).length;
    S.memory = { appMB: 160 + live * 62 + hib * 4, liveTabs: live, hibernatedTabs: hib };
    S.closedCount = closed.length;
    S.blocker.mode = blockerMode(S.settings.adblock);
    S.tabs.forEach((t) => { t.blocked = blockedFor(t); });
    const on = active();
    S.tile = tileSet && on && tileSet.ids.includes(on.id) ? tileSet : null;
    const names = new Set(S.workspaces);
    S.tabs.forEach((t) => names.add(t.workspace));
    S.workspaces = Array.from(names);
    const gnames = new Set(S.groups.map((g) => g.name));
    S.tabs.forEach((t) => { if (t.group && !gnames.has(t.group)) { S.groups.push({ name: t.group, color: U.groupColor(t.group) }); gnames.add(t.group); } });
  }

  function emit() {
    recompute();
    const snap = JSON.parse(JSON.stringify(S));
    queueMicrotask(() => window.godri && window.godri.onState(snap));
  }
  let mockExtensions = [{ id: "ddkjiahejlhfcafbddmgiahcphecmpfh", name: "uBlock Origin Lite", enabled: true }];
  const toast = (t) => setTimeout(() => window.godri && window.godri.onToast(t), 0);

  let feeds = [], feedItems = [], nextFeed = 1;
  function pushFeeds() {
    const items = feedItems.slice().sort((a, b) => b.time - a.time);
    const unread = feedItems.filter((i) => !i.read).length;
    const list = feeds.map((f) => Object.assign({}, f, { unread: feedItems.filter((i) => i.feed === f.id && !i.read).length }));
    setTimeout(() => window.godri && window.godri.onFeeds({ feeds: list, items, unread, busy: false }), 0);
  }

  const H = {
    ready() {},
    print() { if (!active() || active().engine !== "chromium") T.toast.show("Imprimir só funciona em abas Chromium abertas. Troque o motor da aba."); },
    save_pdf() {
      const t = active();
      T.toast.show(t && t.engine === "chromium" ? "PDF salvo em Downloads: " + (t.title || "pagina") + ".pdf" : "Imprimir só funciona em abas Chromium abertas. Troque o motor da aba.");
    },
    ext_list() { setTimeout(() => window.godri.onExtensions(mockExtensions), 0); },
    ext_set(m) { const e = mockExtensions.find((x) => x.id === m.id); if (e) e.enabled = m.enabled; toast("Extensão atualizada."); },
    ext_remove(m) { mockExtensions = mockExtensions.filter((x) => x.id !== m.id); toast("Extensão removida."); this.ext_list(); },
    ext_install() { toast("Instalação de extensões só funciona no app."); },
    ext_install_folder() { toast("Instalação de extensões só funciona no app."); },
    import_browsers() { setTimeout(() => window.godri && window.godri.onImport({ kind: "browsers", ok: true, profiles: [] }), 0); },
    import_preferences() { setTimeout(() => window.godri && window.godri.onImport({ kind: "preferences", ok: true, message: "Preferências importadas (simulado)." }), 0); },
    import_extensions() { setTimeout(() => window.godri && window.godri.onImport({ kind: "extensions", ok: true, message: "Nenhuma extensão encontrada (simulado)." }), 0); },
    import_passwords() { setTimeout(() => window.godri && window.godri.onImport({ kind: "passwords", ok: true, message: "Senhas importadas: 0 gravadas (simulado)." }), 0); },
    import_cookies() { setTimeout(() => window.godri && window.godri.onImport({ kind: "cookies", ok: true, message: "Cookies importados: 0 (simulado)." }), 0); },
    pick_downloads_dir() {
      S.settings.downloadDir = "C:\\Users\\exemplo\\Documentos\\Godri";
      T.toast.show("Downloads agora vão para " + S.settings.downloadDir);
    },
    capture(m) {
      const t = active();
      if (!t || t.engine !== "chromium") return T.toast.show("A captura só funciona em abas Chromium abertas. Troque o motor da aba.");
      const c = document.createElement("canvas");
      c.width = 1280; c.height = 800;
      const g = c.getContext("2d");
      g.fillStyle = "#4fa3a5"; g.fillRect(0, 0, 1280, 800);
      g.fillStyle = "#fff"; g.font = "64px sans-serif"; g.fillText(T.util.host(t.url), 60, 400);
      if (m.copy) window.godri.onCapture(c.toDataURL("image/png"), "copy");
      else if (m.area && !m.full) window.godri.onCapture(c.toDataURL("image/png"), "crop");
      else T.toast.show("Captura salva em Imagens\\Godri: Godri (mock).png");
    },
    capture_save() { T.toast.show("Captura salva em Imagens\\Godri: Godri (mock).png"); },
    picture_in_picture() {
      const t = active();
      if (!t || t.engine === "internal") return toast("Páginas internas não têm vídeo para o Picture-in-Picture.");
      if (t.hibernated) return toast("A aba está hibernada; abra a página para usar o Picture-in-Picture.");
      if (t.agent) return toast("Picture-in-Picture não funciona em abas de agente; use uma aba Chromium normal.");
      if (t.engine !== "chromium") return toast("Picture-in-Picture só funciona em abas Chromium abertas. Troque o motor da aba.");
      setTimeout(() => window.godri && window.godri.onPictureInPicture({ status: "no-video", message: "Nenhum vídeo encontrado nesta página." }), 20);
    },
    pwa_install() {
      const t = active();
      const fail = (message) => setTimeout(() => window.godri && window.godri.onPwa({ status: "error", message }), 20);
      if (!t || t.engine === "internal") return fail("Páginas internas não podem ser instaladas como app.");
      if (t.private) return fail("Não é possível instalar sites a partir de abas privadas.");
      if (t.agent) return fail("Não é possível instalar sites a partir de abas de agente.");
      if (t.hibernated) return fail("A aba está hibernada; abra a página para instalar como app.");
      if (!/^https?:\/\//.test(t.url)) return fail("Só é possível instalar sites http:// ou https:// como app.");
      const name = (t.title || T.util.host(t.url) || "App").slice(0, 80);
      const slug = (T.util.host(t.url) || "app").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "app";
      const shortcut = "webapps/" + slug + ".lnk";
      setTimeout(() => window.godri && window.godri.onPwa({ status: "ok", name, start_url: t.url, shortcut, message: "App \"" + name + "\" instalado: " + shortcut }), 20);
    },
    find(m) {
      const t = active();
      if (!t || m.clear) return;
      if (t.engine !== "chromium") return T.toast.show("A busca na página só funciona em abas Chromium. Troque o motor da aba.");
      const hay = (t.title + " " + t.url).toLowerCase(), q = m.text.toLowerCase();
      let n = 0, i = 0;
      while (q && (i = hay.indexOf(q, i)) >= 0) { n++; i += q.length; }
      setTimeout(() => window.godri.onFind({ n, ok: n > 0 }), 30);
    },
    suggest_query(m) {
      if (!S.settings.searchSuggest) return;
      setTimeout(() => window.godri.onSuggest(m.seq, [m.text + " tutorial", m.text + " download"]), 20);
    },
    omnibox_typed() {},
    omnibox_query(m) {
      const q = m.text.trim().toLowerCase();
      const known = S.bookmarks.map((b) => ({ url: b.url, title: b.title, bookmark: true, historyId: null })).concat(S.history.map((h) => ({ url: h.url, title: h.title, bookmark: false, historyId: h.id })));
      const items = q ? known.filter((k) => (k.title + " " + k.url).toLowerCase().includes(q)).slice(0, 6) : [];
      const host = (known.map((k) => U.host(k.url)).find((x) => x.startsWith(q)) || "");
      const inline = q && !/[\s/]/.test(q) && host.length > q.length ? m.text + host.slice(q.length) : null;
      setTimeout(() => window.godri.onOmnibox(m.seq, { inline, items }), 5);
    },
    layout(m) { T.content && T.content.onLayout(m); },
    navigate(m) { const t = active(); t ? openIn(t, m.text) : newTab(resolve(m.text)); },
    new_tab(m) { newTab(m.url); },
    new_private_tab(m) {
      const u = m.url || "godri://start";
      const t = tab(nextId++, u, titleFor(u, u), engineFor(u), { private: true });
      S.tabs.push(t);
      setActive(t.id);
      if (!U.isInternal(u)) load(t);
    },
    select(m) { setActive(m.id); },
    close(m) { closeTab(m.id); },
    reopen_closed() { const t = closed.pop(); if (!t) return toast("Nenhuma aba fechada"); t.id = nextId++; S.tabs.push(t); setActive(t.id); },
    move_tab(m) { const i = S.tabs.findIndex((t) => t.id === m.id); if (i < 0) return; const [t] = S.tabs.splice(i, 1); S.tabs.splice(U.clamp(m.index, 0, S.tabs.length), 0, t); },
    pin(m) { const t = find(m.id); if (t) t.pinned = !!m.pinned; },
    set_group(m) { const t = find(m.id); if (t) { t.group = m.group; t.groupSuggested = false; t.groupWhy = []; } },
    set_workspace(m) { const t = find(m.id); if (t) t.workspace = m.workspace; },
    swap() { const t = active(); if (!t || t.engine === "internal") return; t.engine = t.engine === "servo" ? "chromium" : "servo"; toast("Aba movida para " + (t.engine === "servo" ? "Servo" : "Chromium")); load(t); },
    session_save(m) {
      const ws = m.workspace, tabs = S.tabs.filter((t) => !ws || t.workspace === ws);
      const name = m.name.trim();
      if (!name || !tabs.length) return toast("Não foi possível salvar: dê um nome e abra ao menos uma aba (limite de 50 sessões).");
      const view = { id: Math.max(0, ...S.sessions.map((x) => x.id)) + 1, name, time: now, tabs: tabs.length, workspaces: Array.from(new Set(tabs.map((t) => t.workspace))) };
      const same = S.sessions.findIndex((x) => x.name.toLowerCase() === name.toLowerCase());
      if (same >= 0) { view.id = S.sessions[same].id; S.sessions.splice(same, 1); }
      S.sessions.unshift(view);
      toast("Sessão \"" + name + "\" salva.");
    },
    session_open(m) {
      const s = S.sessions.find((x) => x.id === m.id);
      if (!s) return;
      const id = Math.max(...S.tabs.map((t) => t.id)) + 1;
      S.tabs.forEach((t) => { t.active = false; });
      S.tabs.push(tab(id, "https://www.rust-lang.org/learn", "Aprender Rust (sessão " + s.name + ")", "chromium", { active: true, workspace: s.workspaces[0] }));
    },
    session_delete(m) { S.sessions = S.sessions.filter((x) => x.id !== m.id); },
    webpanel_add(m) {
      const list = S.webPanels || (S.webPanels = []);
      if (!/^https?:\/\/[^\s/]+/.test(m.url)) return T.toast.show("Painel web: use um endereço http:// ou https://.");
      let p = list.find((x) => x.url === m.url);
      if (!p) { p = { id: list.reduce((n, x) => Math.max(n, x.id), 0) + 1, title: m.title || T.util.host(m.url), url: m.url, zoom: 1, mobile: false }; list.push(p); }
      S.webPanel = p.id;
    },
    webpanel_open(m) { S.webPanel = m.id; },
    webpanel_zoom(m) { const p = (S.webPanels || []).find((x) => x.id === m.id); if (p) p.zoom = Math.round(Math.min(3, Math.max(0.25, m.level)) * 100) / 100; },
    webpanel_mobile(m) { const p = (S.webPanels || []).find((x) => x.id === m.id); if (p) p.mobile = !!m.mobile; },
    webpanel_close() { S.webPanel = null; },
    webpanel_remove(m) { S.webPanels = (S.webPanels || []).filter((p) => p.id !== m.id); if (S.webPanel === m.id) S.webPanel = null; },
    panel_layout() {},
    tile(m) {
      S.tabs.forEach((t) => { t.tiled = m.ids.includes(t.id); });
      if (!m.ids.includes((active() || {}).id)) setActive(m.ids[0]);
      const cols = m.ids.length === 4 ? 2 : m.ids.length;
      tileSet = { ids: m.ids, cols: Array(cols).fill(1 / cols), row: 0.5 };
    },
    tile_resize(m) { if (tileSet) { tileSet.cols = m.cols; tileSet.row = m.row; } },
    tile_save(m) {
      if (!tileSet) return toast("Coloque abas lado a lado antes de salvar o layout.");
      const ws = (active() || {}).workspace || "Geral";
      (S.tileLayouts = S.tileLayouts || []).push({ id: nextId++, name: m.name, workspace: ws, count: tileSet.ids.length, ids: tileSet.ids.slice(), cols: tileSet.cols.slice(), row: tileSet.row });
      toast("Layout \"" + m.name + "\" salvo no espaço " + ws + ".");
    },
    tile_apply(m) {
      const l = (S.tileLayouts || []).find((x) => x.id === m.id);
      if (l) H.tile({ ids: l.ids });
      if (l && tileSet) { tileSet.cols = l.cols.slice(); tileSet.row = l.row; }
    },
    tile_delete(m) { S.tileLayouts = (S.tileLayouts || []).filter((x) => x.id !== m.id); },
    untile() { S.tabs.forEach((t) => { t.tiled = false; }); tileSet = null; },
    mute(m) {
      const t = find(m.id);
      if (!t) return;
      if (t.engine !== "chromium") return toast("Silenciar só funciona em abas Chromium. Troque o motor da aba.");
      t.muted = !!m.muted;
    },
    /* The core builds the Servo page menu; the mock never opens one, so these only accept the UI's replies. */
    page_menu_close() {},
    page_menu_pick() {},
    reader(m) {
      const t = active();
      const want = m.on == null ? !(t && t.reader) : m.on;
      if (!want) { if (t) t.reader = false; return; }
      if (!t || t.engine === "internal" || t.hibernated) return toast("O modo leitura precisa de uma aba com uma página aberta (não vale para páginas internas nem abas hibernadas).");
      t.reader = true;
      setTimeout(() => { emit(); window.godri.onReader(t.id, sampleArticle(t)); }, 40);
    },
    obscura_stealth(m) {
      if (m.on && S.obscura.needsNotice && m.accept_version !== S.obscura.noticeVersion) return toast("Aceite o aviso para ligar o modo furtivo.");
      if (m.on) S.obscura.needsNotice = false;
      S.obscura.stealth = !!m.on;
    },
    obscura_run(m) {
      setTimeout(() => window.godri.onObscura({ req: m.req, status: "done", text: "Resultado simulado (modo de teste)." }), 400);
    },
    translate(m) {
      const t = find(m.id);
      const reply = (r) => setTimeout(() => window.godri.onTranslate(Object.assign({ req: m.req }, r)), 300);
      if (t && t.agent && !m.confirm) return reply({ status: "consent", tabs: [{ id: t.id, title: t.title }] });
      reply({ status: "done", lang: m.lang, url: t ? t.url : "", title: "Título traduzido (simulado)", paragraphs: ["Primeiro parágrafo traduzido de forma simulada.", "Segundo parágrafo, também simulado."], truncated: false });
    },
    ai_provider_set(m) {
      const remote = m.kind === "openai" || m.kind === "anthropic";
      if (!remote && m.kind !== "ollama" && m.kind !== "lmstudio") return toast("Provedor desconhecido.");
      S.ai.configured = true;
      S.ai.kind = m.kind;
      S.ai.baseUrl = m.base_url || null;
      S.ai.model = m.model;
      S.ai.needsKey = remote;
      S.ai.ready = !remote || !!S.ai.keyHints[m.kind];
      toast("Modelo de IA salvo.");
    },
    ai_provider_clear() { S.ai = { configured: false, ready: false, kind: null, baseUrl: null, model: null, needsKey: false, keyHints: S.ai.keyHints }; toast("IA desligada."); },
    ai_key_set(m) {
      S.ai.keyHints[m.kind] = "••••" + String(m.key).slice(-4);
      S.ai.ready = S.ai.configured && S.ai.kind === m.kind ? true : S.ai.ready;
      toast("Chave salva no Gerenciador de Credenciais do Windows.");
    },
    ai_key_clear(m) {
      delete S.ai.keyHints[m.kind];
      if (S.ai.kind === m.kind && S.ai.needsKey) S.ai.ready = false;
    },
    ai_test() {
      const ok = S.ai.configured && S.ai.ready;
      setTimeout(() => window.godri.onAiTest(ok ? { status: "ok", message: "Conexão funcionando: o modelo respondeu." } : { status: "error", message: "Nenhum modelo de IA está configurado. Escolha um nas configurações.", action: "open_settings" }), 300);
    },
    default_browser_get() {
      setTimeout(() => window.godri.onDefaultBrowser({ registered: false, matchesCurrent: false, command: null, message: null }), 10);
    },
    default_browser_register() {
      setTimeout(() => window.godri.onDefaultBrowser({ registered: true, matchesCurrent: true, command: "\"godri.exe\" \"%1\"", message: "Godri registrado. Escolha Godri em Configurações do Windows > Aplicativos > Aplicativos padrão." }), 10);
    },
    default_browser_open_settings() {},
    nl_command(m) {
      setTimeout(() => window.godri.onNlCommand({ status: "ok", action: "mock", message: "Comando recebido: " + String(m.text || "") }), 20);
    },
    mcp_test() {
      setTimeout(() => window.godri.onMcpTest({ status: "ok", message: "MCP: initialize e notifications/initialized responderam." }), 200);
    },
    feeds_get() { pushFeeds(); },
    feed_add(m) {
      if (!/^https:\/\/[^/]+\.[^/]+/.test(m.url)) return toast("Use o endereço de um feed que comece com https://");
      if (!feeds.some((f) => f.url === m.url)) {
        const id = nextFeed++;
        feeds.push({ id, title: U.host(m.url), url: m.url, failed: false });
        [1, 2, 3].forEach((n) => feedItems.push({ feed: id, key: id + "-" + n, title: "Novidade " + n + " de " + U.host(m.url), url: "https://" + U.host(m.url) + "/p/" + n, time: now - n * 3600, summary: "Resumo simulado do item " + n + ".", read: false }));
      }
      pushFeeds();
    },
    feed_remove(m) { feeds = feeds.filter((f) => f.id !== m.id); feedItems = feedItems.filter((i) => i.feed !== m.id); pushFeeds(); },
    feed_refresh() { if (feeds.length) pushFeeds(); else toast("Você ainda não assinou nenhum feed."); },
    feed_read(m) {
      feedItems.forEach((i) => { if ((m.feed == null || i.feed === m.feed) && (m.key == null || i.key === m.key)) i.read = true; });
      pushFeeds();
    },
    feed_detect() {
      const t = active();
      const url = t && /^https?:\/\//.test(t.url) ? "https://" + U.host(t.url) + "/feed.xml" : null;
      setTimeout(() => window.godri.onFeedCandidates({ feeds: url ? [{ url, title: "Feed de " + U.host(t.url), subscribed: feeds.some((f) => f.url === url) }] : [] }), 30);
    },
    assistant_ask(m) {
      const reply = (r) => setTimeout(() => window.godri.onAssistant(Object.assign({ req: m.req }, r)), 400);
      const tabs = m.ids.map((id) => S.tabs.find((t) => t.id === id)).filter(Boolean);
      const held = tabs.filter((t) => t.agent && !(m.confirm || []).includes(t.id));
      if (held.length) return reply({ status: "consent", tabs: held.map((t) => ({ id: t.id, title: t.title })) });
      const first = tabs[0];
      if (!first) return reply({ status: "error", message: "Não há aba para ler." });
      const cite = (n) => ({ n, tab: first.id, title: first.title, url: first.url + "#:~:text=exemplo" + n });
      reply({ status: "done", text: (m.mode === "summary" ? "A página apresenta o tema em três partes [1]. Os pontos principais são o contexto e os exemplos [2]." : "Segundo a página, a resposta está na seção inicial [1].") + "\n\nEsta resposta é simulada (modo de teste).", citations: [cite(1), cite(2)], skipped: [] });
    },
    back() { const t = active(); if (t) load(t); },
    forward() { const t = active(); if (t) load(t); },
    reload() { const t = active(); if (t) load(t); },
    stop() { const t = active(); if (t) t.loading = false; },
    zoom(m) {
      const t = active();
      if (!t) return;
      t.zoom = U.clamp(m.level, 0.25, 5);
      const key = siteKey(t);
      if (key) sitePrefs[key] = Object.assign(sitePrefs[key] || {}, { zoom: Math.abs(t.zoom - 1) < 0.005 ? null : t.zoom });
    },
    site_pref(m) {
      const t = active(), key = siteKey(t);
      if (!key) return toast("Esta página não tem ações por site.");
      if (m.scripts === false && t.engine !== "chromium") return toast("Desligar scripts do site só funciona em abas Chromium. Troque o motor da aba.");
      if (m.reset) { delete sitePrefs[key]; t.zoom = 1; }
      const p = (sitePrefs[key] = sitePrefs[key] || {});
      if (m.images != null) p.images = m.images;
      if (m.scripts != null) p.scripts = m.scripts;
      if (m.never_hibernate != null) p.never_hibernate = m.never_hibernate;
      load(t);
    },
    boost_get() {
      const s = boostSite();
      if (s.error) return replyBoost({ status: "error", message: s.error });
      const b = boosts[s.key] || normBoost(s.key, {});
      replyBoost({ status: "ok", host: s.key, boost: b, supported: s.supported });
    },
    boost_set(m) {
      const s = boostSite();
      if (s.error) return replyBoost({ status: "error", message: s.error });
      const raw = m && m.boost;
      if (!raw || typeof raw !== "object" || Array.isArray(raw)) return replyBoost({ status: "error", message: "Boost inválido." });
      if (raw.font != null && typeof raw.font === "string" && raw.font.trim()) {
        const f = raw.font.trim();
        if (f.length > 80 || !/^[A-Za-z0-9 _.,-]+$/.test(f)) return replyBoost({ status: "error", message: "Fonte inválida: use só letras, números, espaços, vírgulas, pontos e hífens." });
      }
      const css = mockCss(raw.css);
      if (!css.ok) return replyBoost({ status: "error", message: css.message });
      const b = normBoost(s.key, Object.assign({}, raw, { css: css.css }));
      const empty = !b.tint && !b.font && !b.dark && !b.zapped.length && !b.css;
      if (empty) delete boosts[s.key]; else boosts[s.key] = b;
      applyMockBoost(s.key, boosts[s.key] || null);
      const reply = { status: "ok", host: s.key, boost: boosts[s.key] || normBoost(s.key, {}), supported: s.supported };
      if (!s.supported) reply.message = "Boost salvo, mas só é aplicado em abas Chromium na v1.";
      replyBoost(reply);
    },
    boost_zap_start() {
      const s = boostSite();
      if (s.error) return replyBoost({ status: "error", message: s.error });
      if (!s.supported) return replyBoost({ status: "error", message: "O modo zap só funciona em abas Chromium abertas. Troque o motor da aba." });
      replyBoost({ status: "ok", host: s.key, boost: boosts[s.key] || normBoost(s.key, {}), supported: true, message: "Clique em um elemento da página para escondê-lo. Esc cancela." });
      setTimeout(() => {
        const cur = boosts[s.key] || normBoost(s.key, {});
        if (!cur.zapped.includes("#ad")) cur.zapped.push("#ad");
        boosts[s.key] = cur;
        applyMockBoost(s.key, cur);
        emit();
        replyBoost({ status: "ok", host: s.key, boost: cur, supported: true });
      }, 40);
    },
    hibernate(m) { const t = find(m.id); if (t && !t.active) { t.hibernated = true; toast("Aba hibernada"); } else toast("A aba ativa não pode hibernar"); },
    settings_set(m) { S.settings = m.settings; },
    bookmark_add(m) { S.bookmarks.unshift(bm(nextId++, m.url, m.title, m.folder || "Favoritos")); toast("Adicionado aos favoritos"); },
    bookmark_remove(m) { S.bookmarks = S.bookmarks.filter((b) => b.id !== m.id); toast("Favorito removido"); },
    note_save(m) {
      const n = m.id && S.notes.find((x) => x.id === m.id);
      if (n) { n.text = m.text; n.url = m.url || null; if (m.quote) n.quote = m.quote; else delete n.quote; }
      else S.notes.unshift({ id: nextId++, text: m.text, url: m.url || null, quote: m.quote || null, time: Math.floor(Date.now() / 1000) });
    },
    note_remove(m) { S.notes = S.notes.filter((n) => n.id !== m.id); },
    reading_add(m) { S.reading.unshift({ id: nextId++, url: m.url, title: m.title, time: Math.floor(Date.now() / 1000) }); toast("Salvo na lista de leitura"); },
    reading_remove(m) { S.reading = S.reading.filter((n) => n.id !== m.id); },
    history_clear() { S.history = []; toast("Histórico limpo"); },
    history_remove_url(m) { S.history = S.history.filter((h) => h.url !== m.url); },
    history_remove(m) { S.history = S.history.filter((h) => h.id !== m.id); },
    download_open(m) { const d = S.downloads.find((x) => x.id === m.id); toast("Abrindo pasta de " + U.baseName(d && d.file)); },
    agent_resume(m) { const t = find(m.id); if (t) t.agentWaiting = null; },
    agent_stop() { S.agent.active = false; toast("IA parada. Reinicie o Godri para liberar a IA de novo."); },
    group_rename(m) {
      S.tabs.forEach((t) => { if (t.group === m.from) t.group = m.to; });
      const g = S.groups.find((x) => x.name === m.from); if (g) g.name = m.to;
    },
  };

  /* Stands in for the core's article extraction. */
  function sampleArticle(t) {
    const para = "Este é um parágrafo de exemplo para o modo leitura, com texto suficiente para mostrar a medida da linha, o espaçamento entre linhas e o ritmo da leitura em uma tela larga. ";
    return {
      title: t.title, byline: "Equipe Godri", site: T.util.host(t.url), lang: "pt", minutes: 4,
      blocks: [
        { t: "h2", x: "Uma seção para começar" }, { t: "p", x: para.repeat(2) }, { t: "p", x: para },
        { t: "quote", x: "Uma citação curta destaca uma ideia do texto." },
        { t: "h3", x: "Detalhes" }, { t: "li", x: "Primeiro item de uma lista de exemplo" }, { t: "li", x: "Segundo item da mesma lista" },
        { t: "pre", x: "fn main() {\n    println!(\"olá\");\n}" }, { t: "p", x: para.repeat(3) },
      ],
    };
  }

  /* Stands in for the core's page capture: a plain picture per site. */
  function fakeThumb() {
    const t = S.tabs.find((x) => x.active);
    if (!t || !T.thumbs || t.engine !== "chromium") return;
    const c = document.createElement("canvas");
    c.width = 640; c.height = 400;
    const g = c.getContext("2d");
    g.fillStyle = T.util.tileColor ? T.util.tileColor(t.url) : "#4fa3a5";
    g.fillRect(0, 0, 640, 400);
    g.fillStyle = "rgba(255,255,255,.85)";
    g.font = "48px sans-serif";
    g.fillText(T.util.host(t.url), 30, 200);
    T.thumbs.onThumb(t.id, c.toDataURL("image/jpeg", 0.8));
  }

  /* Commands the core answers without a state push (IPC.md). */
  const SILENT = new Set(["layout", "panel_layout", "tile_resize", "page_menu_close", "translate", "ai_test", "default_browser_get", "default_browser_register", "default_browser_open_settings", "nl_command", "mcp_test", "feeds_get", "feed_add", "feed_remove", "feed_refresh", "feed_read", "feed_detect", "import_browsers", "import_preferences", "import_extensions", "import_passwords", "import_cookies", "boost_get", "boost_zap_start"]);

  function handle(msg) {
    const fn = H[msg.cmd];
    if (!fn) return;
    fn(msg);
    if (!SILENT.has(msg.cmd)) emit();
    if (msg.cmd === "select" || msg.cmd === "new_tab") setTimeout(fakeThumb, 30);
  }

  function flood(n) {
    const ws = "Geral";
    const sites = ["wikipedia.org", "github.com", "reddit.com", "stackoverflow.com", "medium.com", "bbc.com", "nytimes.com", "twitch.tv"];
    for (let i = 0; i < n; i++) {
      const s = sites[i % sites.length];
      S.tabs.push(tab(nextId++, "https://" + s + "/page" + i, "Página " + (i + 1) + " em " + s, i % 3 ? "servo" : "chromium", { workspace: ws, hibernated: i % 5 === 0 }));
    }
    emit();
  }

  T.mock = { handle, flood, initial: () => { recompute(); return JSON.parse(JSON.stringify(S)); } };
})((window.T = window.T || {}));
