(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store, U = T.util;
  const RECENT_KEY = "godri.paletteRecent", RECENT_MAX = 20;
  const MARKS = /[̀-ͯ]/g, WORD = /[\p{L}\p{N}]/u;
  let el = null, rows = [], sel = 0, release = null, scope = null, input, list;
  S.registerTabField(() => { if (el) close(); });
  let recent = loadRecent();

  /* ---------- sources ---------- */
  function sources() {
    const st = S.get(), A = T.actions;
    const tabs = st.tabs.map((t) => ({ group: scope === "tabs" ? "Abas abertas" : "Abas", icon: "tabs", title: t.title || t.url, sub: S.tabWs(t) + " · " + (t.engine === "internal" ? "interno" : t.engine), run: () => A.selectTab(t.id), active: t.active }));
    if (scope === "tabs") return tabs;
    const acts = A.list().map((a) => ({ group: "Ações", icon: a.icon, title: a.label, sub: T.actions.keyLabel(a), run: a.run }));
    const cats = T.settingsPage.categories().map((c) => ({ group: "Configurações", icon: c.icon, title: c.title, sub: "Configurações", run: () => { A.openInternal("godri://settings", c.id); T.settingsPage.goto(c.id); } }));
    const bms = st.bookmarks.map((b) => ({ group: "Favoritos", icon: "star", title: b.title, sub: U.host(b.url), run: () => A.navigate(b.url) }));
    const hist = st.history.slice(0, 120).map((x) => ({ group: "Histórico", icon: "history", title: x.title || x.url, sub: U.host(x.url), run: () => A.navigate(x.url) }));
    const chains = T.chains.list().map((c) => ({ group: "Cadeias", icon: "bolt", title: c.name, sub: c.steps.length + (c.steps.length === 1 ? " passo" : " passos"), run: () => T.chains.run(c) }));
    const notes = st.notes.map((n) => {
      const text = (n.text || n.quote || "").replace(/\s+/g, " ").trim();
      const excerpt = n.quote && n.text ? n.quote.replace(/\s+/g, " ").trim() : "";
      const where = n.url ? U.host(n.url) : "Sem p\u00e1gina";
      return { group: "Notas", icon: "note", title: text, sub: excerpt ? where + " \u00b7 " + excerpt : where, run: () => T.panels.showNote(n.id) };
    });
    const webs = st.webPanels.map((p) => ({ group: "Pain\u00e9is web", icon: "panel", title: p.title || U.host(p.url), sub: U.host(p.url), run: () => T.panels.showWebPanel(p.id) }));
    return [].concat(tabs, acts, chains, cats, bms, hist, notes, webs);
  }

  /* ---------- matching ---------- */
  // One entry per folded character: lowercase, no accents, and its start index in the original text.
  function fold(text) {
    const out = [];
    let i = 0;
    for (const ch of text) {
      for (const c of ch.normalize("NFD").replace(MARKS, "").toLowerCase()) out.push({ c, at: i });
      i += ch.length;
    }
    return out;
  }

  function nextIndex(units, c, from) {
    for (let i = from; i < units.length; i++) if (units[i].c === c) return i;
    return -1;
  }

  // Score one matched character at p. prev is the previous match (-1 for the first one).
  function stepScore(units, p, prev) {
    let s = 1;
    if (p === 0) s += 16;                         // prefix of the whole text
    else if (!WORD.test(units[p - 1].c)) s += 8;  // start of a word
    if (prev >= 0 && p === prev + 1) s += 4;      // consecutive run
    else s -= Math.min(p - prev - 1, 8) * 0.5;    // gap penalty
    return s;
  }

  // Greedy subsequence match that must begin at `start`.
  function chainFrom(units, qs, start) {
    let score = stepScore(units, start, -1), prev = start;
    const at = [start];
    for (let k = 1; k < qs.length; k++) {
      const p = nextIndex(units, qs[k], prev + 1);
      if (p < 0) return null;
      score += stepScore(units, p, prev);
      at.push(p);
      prev = p;
    }
    return { score, at };
  }

  // Returns { score, at } or null. `at` lists the matched indices in the original text.
  function match(query, text) {
    const qs = fold(query).map((u) => u.c).filter((c) => c.trim() !== "");
    if (!qs.length) return { score: 0, at: [] };
    const units = fold(text);
    let best = null;
    for (let s = 0; s < units.length; s++) {
      if (units[s].c !== qs[0]) continue;
      const r = chainFrom(units, qs, s);
      if (r && (!best || r.score > best.score)) best = r;
    }
    if (!best) return null;
    return { score: best.score - (units.length - qs.length) * 0.05, at: best.at.map((k) => units[k].at) };
  }

  function score(query, text) {
    const m = match(query, text);
    return m ? m.score : -Infinity;
  }

  /* ---------- recent ---------- */
  function loadRecent() {
    try {
      const v = JSON.parse(localStorage.getItem(RECENT_KEY) || "[]");
      return Array.isArray(v) ? v.filter((x) => typeof x === "string").slice(0, RECENT_MAX) : [];
    } catch (e) { return []; }
  }

  function pushRecent(list, key) {
    return [key].concat(list.filter((x) => x !== key)).slice(0, RECENT_MAX);
  }

  function remember(key) {
    recent = pushRecent(recent, key);
    try { T.store.writeStorage(RECENT_KEY, JSON.stringify(recent)); } catch (e) { /* private mode */ }
  }

  function keyOf(r) { return r.group + "|" + r.title; }

  function recentBonus(r) {
    const idx = recent.indexOf(keyOf(r));
    return idx < 0 ? 0 : (RECENT_MAX - idx) * 0.4;
  }

  /* ---------- ranking ---------- */
  function webRow(q) {
    return { group: "Web", icon: "search", title: "Pesquisar ou abrir \"" + q + "\"", sub: "Enter", run: () => T.actions.navigate(q), at: [] };
  }

  function defaults(all) {
    return all.filter((r) => r.group.startsWith("Abas") || r.group === "Ações" || r.group === "Cadeias")
      .map((r) => ({ r, s: recentBonus(r) }))
      .sort((a, b) => b.s - a.s).slice(0, 30).map((x) => x.r);
  }

  function bonus(r) {
    return (r.group === "Ações" || r.group === "Cadeias" ? 4 : 0) + (r.active ? -3 : 0) + recentBonus(r);
  }

  function rank(q) {
    if (!q) return defaults(sources());
    const scored = [];
    for (const r of sources()) {
      const t = match(q, r.title), s = match(q, r.sub || "");
      const base = Math.max(t ? t.score : -Infinity, s ? s.score - 8 : -Infinity);
      if (base === -Infinity) continue;
      scored.push({ r: Object.assign({}, r, { at: t ? t.at : [] }), s: base + bonus(r) });
    }
    const out = scored.sort((a, b) => b.s - a.s).slice(0, 40).map((x) => x.r);
    if (scope !== "tabs") out.push(webRow(q));
    return out;
  }

  /* ---------- view ---------- */
  // Splits text into plain strings and <mark> nodes for the matched indices. Uses textContent only.
  function hilite(text, at) {
    const hit = new Set(at), parts = [];
    let buf = "", hot = false, i = 0;
    const flush = () => { if (buf) parts.push(hot ? h("mark", null, buf) : buf); buf = ""; };
    for (const ch of text) {
      const on = hit.has(i);
      if (on !== hot) { flush(); hot = on; }
      buf += ch;
      i += ch.length;
    }
    flush();
    return parts;
  }

  function paint() {
    const q = input.value.trim();
    rows = rank(q);
    sel = Math.min(sel, Math.max(rows.length - 1, 0));
    let last = "";
    mount(list, rows.length ? rows.map((r, i) => {
      const head = r.group !== last ? h("div", { class: "pal-h" }, (last = r.group)) : null;
      const row = h("div", { class: "pi" + (i === sel ? " hot" : ""), role: "option", onPointerMove: () => { if (sel !== i) { sel = i; mark(); } }, onClick: () => run(i) },
        T.icon(r.icon, 16), h("span", { class: "pi-t" }, hilite(r.title, r.at)), h("span", { class: "pi-s" }, r.sub || ""));
      return [head, row];
    }) : h("div", { class: "empty" }, T.icon("search", 24), h("b", null, "Nada encontrado"), h("p", null, "Tente outro termo.")));
  }

  function mark() {
    list.querySelectorAll(".pi").forEach((n, i) => { n.classList.toggle("hot", i === sel); if (i === sel) n.scrollIntoView({ block: "nearest" }); });
  }

  function run(i) {
    const r = rows[i];
    close();
    if (!r) return;
    if (r.group !== "Web") remember(keyOf(r));
    setTimeout(r.run, 0);
  }

  function onKey(e) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") { sel = (sel + (e.key === "ArrowDown" ? 1 : -1) + rows.length) % Math.max(rows.length, 1); mark(); }
    else if (e.key === "Enter") run(sel);
    else if (e.key === "Escape") close();
    else if (e.key === "Tab") { e.preventDefault(); return; }
    else return;
    e.preventDefault();
    e.stopPropagation();
  }

  function open(opts) {
    if (el) return close();
    scope = opts && opts.scope;
    T.menus.close();
    input = h("input", { placeholder: scope === "tabs" ? "Buscar em todas as abas…" : "Buscar abas, favoritos, histórico, configurações e ações…", "aria-label": "Comandos rápidos", spellcheck: false, autocomplete: "off" });
    list = h("div", { class: "pal-list", role: "listbox" });
    const back = h("div", { class: "backdrop dim", onPointerDown: close });
    const box = h("div", { class: "pal", role: "dialog", "aria-label": "Comandos rápidos" },
      h("div", { class: "pal-in" }, T.icon("cmd", 18), input),
      list,
      h("div", { class: "pal-foot" }, h("span", null, h("span", { class: "kbd" }, "↑↓"), "navegar"), h("span", null, h("span", { class: "kbd" }, "Enter"), "abrir"), h("span", null, h("span", { class: "kbd" }, "Esc"), "fechar")));
    document.getElementById("overlay-root").append(back, box);
    el = { back, box };
    release = T.layout.hold();
    sel = 0;
    input.addEventListener("input", () => { sel = 0; paint(); });
    input.addEventListener("keydown", onKey);
    paint();
    input.focus();
  }

  function close() {
    if (!el) return false;
    el.back.remove(); el.box.remove();
    el = null;
    if (release) { release(); release = null; }
    return true;
  }

  /* ---------- self-test ---------- */
  function selfCases() {
    const cfg = match("configuracoes", "Configurações");
    const cfgCut = match("cfg", "Configurações");
    return [
      ["acento: configuracoes acha Configurações", !!cfg],
      ["acento: consulta com acento acha texto sem acento", match("configurações", "configuracoes") !== null],
      ["sem letras suficientes não acha", match("xyz", "Configurações") === null],
      ["subsequência acha letras espaçadas", !!cfgCut],
      ["índices apontam para o texto original", !!cfgCut && JSON.stringify(cfgCut.at) === "[0,3,5]" && !!cfg && cfg.at.length === 13],
      ["prefixo vence início de palavra", score("ab", "abcd") > score("ab", "x ab")],
      ["início de palavra vence meio de palavra", score("ab", "x ab") > score("ab", "xxab")],
      ["sequência contínua vence com lacuna", score("ab", "xab") > score("ab", "xaxb")],
      ["lacuna menor vence lacuna maior", score("ab", "xa b") > score("ab", "xa     b")],
      ["recentes: mais novo primeiro, sem duplicata", pushRecent(["a", "b"], "b").join() === "b,a"],
      ["recentes: limite de 20 itens", pushRecent(Array.from({ length: 25 }, (_, i) => "k" + i), "novo").length === RECENT_MAX],
    ];
  }

  function selfTest() {
    const cases = selfCases();
    const failed = cases.filter((c) => !c[1]).map((c) => c[0]);
    return { total: cases.length, failed };
  }

  T.palette = { open, close, isOpen: () => !!el, _selfTest: selfTest };
})((window.T = window.T || {}));
