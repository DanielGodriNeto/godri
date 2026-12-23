(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store, U = T.util;
  const send = (c, f) => T.ipc.send(c, f);
  const el = {};
  let rows = [], sel = 0, release = null;
  let typed = "", seq = 0, noInline = false, inlined = false, coreItems = [];
  const prev = { tb: null, sec: null, view: undefined, badge: null, star: null, shield: null, reading: null, zoom: null, loading: null, home: null, panelTip: null, back: null, fwd: null };

  /* Buttons inside the address field that the user can hide or reorder. */
  const BUTTONS = { shield: "Bloqueador", site: "Ações do site", shot: "Captura", translate: "Traduzir", reader: "Modo leitura" };
  const DEFAULT_ORDER = Object.keys(BUTTONS);
  /* Navigation buttons left of the address field; the editor covers them too (#61). */
  const NAV_BUTTONS = { panel: "Painel lateral", back: "Voltar", forward: "Avançar", reload: "Recarregar" };
  const NAV_DEFAULT_ORDER = Object.keys(NAV_BUTTONS);
  function savedOrder(s, allowed) {
    return Array.isArray(s.toolbarOrder) ? s.toolbarOrder.filter((id, i, a) => allowed.includes(id) && a.indexOf(id) === i) : [];
  }
  function orderOf(s) {
    const saved = savedOrder(s, DEFAULT_ORDER);
    return saved.concat(DEFAULT_ORDER.filter((id) => !saved.includes(id)));
  }
  function navOrderOf(s) {
    const saved = savedOrder(s, NAV_DEFAULT_ORDER);
    return saved.concat(NAV_DEFAULT_ORDER.filter((id) => !saved.includes(id)));
  }
  function applyToolbar() {
    const s = S.settings(), hidden = Array.isArray(s.toolbarHidden) ? s.toolbarHidden : [];
    const order = orderOf(s), navOrder = navOrderOf(s);
    const key = navOrder.join(",") + "|" + order.join(",") + "|" + hidden.join(",");
    if (key === prev.tb) return;
    prev.tb = key;
    const navEl = { panel: el.panel, back: el.back, forward: el.fwd, reload: el.reload };
    navOrder.forEach((id) => { if (navEl[id]) el.tbGroup.insertBefore(navEl[id], el.home); });
    navOrder.forEach((id) => { if (navEl[id]) navEl[id].classList.toggle("tb-off", hidden.includes(id)); });
    order.forEach((id) => el.end.insertBefore(el[id], el.star));
    order.forEach((id) => el[id].classList.toggle("tb-off", hidden.includes(id)));
  }

  /* Auto-hide: the bar shrinks to a thin strip until the pointer is over it, focus is inside it, or a menu is open. */
  const PEEK_DELAY = 400;
  let peekTimer = 0;
  function peekToolbar(on) {
    const tb = document.getElementById("toolbar");
    clearTimeout(peekTimer);
    if (on) { tb.classList.add("peek"); return; }
    peekTimer = setTimeout(() => {
      if (tb.matches(":hover") || tb.contains(document.activeElement) || document.querySelector(".menu, .sugg.on")) return;
      tb.classList.remove("peek");
    }, PEEK_DELAY);
  }
  function wirePeek(tb) {
    tb.addEventListener("mouseenter", () => peekToolbar(true));
    tb.addEventListener("mouseleave", () => peekToolbar(false));
    tb.addEventListener("focusin", () => peekToolbar(true));
    tb.addEventListener("focusout", () => peekToolbar(false));
  }

  /* ---------- static structure (built once so focus survives state updates) ---------- */
  function build() {
    const tb = document.getElementById("toolbar");
    el.panel = ibtn("panel", "Painel lateral (F4)", () => T.actions.run("toggle-panel"));
    el.back = ibtn("back", "Voltar (Alt+←)", () => send("back"));
    el.fwd = ibtn("forward", "Avançar (Alt+→)", () => send("forward"));
    el.reload = ibtn("reload", "Recarregar (F5)", () => { const t = S.activeTab(); send(t && t.loading ? "stop" : "reload"); });
    el.home = ibtn("home", "Página inicial", () => T.actions.navigate(S.settings().homePage || "godri://start"));
    el.sec = h("button", { class: "sec", title: "Informações do site", "aria-label": "Informações do site", onClick: () => T.siteInfo.open(el.sec) });
    el.view = h("div", { class: "view", onMouseDown: (e) => { e.preventDefault(); focus(); } });
    el.input = h("input", { spellcheck: false, autocomplete: "off", "aria-label": "Endereço ou pesquisa", placeholder: "Pesquisar ou digitar um endereço" });
    el.zoom = h("button", { class: "zoom-pill", title: "Redefinir zoom da página", onClick: () => T.actions.setZoom(T.store.settings().defaultZoom || 1) });
    el.badge = h("button", { class: "eng-badge", onClick: () => T.actions.swapEngine() });
    el.shield = h("button", { class: "ibtn sm shield", title: "Bloqueador de anúncios e rastreadores", "aria-label": "Bloqueador de anúncios e rastreadores", onClick: () => shieldMenu() }, T.icon("shield", 16), h("span", { class: "count num" }));
    el.site = h("button", { class: "ibtn sm site-btn", title: "Ações deste site", "aria-label": "Ações deste site", onClick: () => T.siteActions.menu(el.site) }, T.icon("sliders", 16));
    el.shot = ibtn("camera", "Capturar (Ctrl+Shift+S)", () => shotMenu(), "sm");
    el.reader = ibtn("reader", "Modo leitura (F9)", () => T.reader.toggle(), "sm");
    el.translate = ibtn("globe", "Traduzir a página", () => T.translate.start(), "sm");
    el.star = ibtn("star", "Adicionar aos favoritos (Ctrl+D)", () => T.actions.toggleBookmark(), "sm");
    el.dd = h("div", { class: "sugg", role: "listbox", onMouseDown: (e) => e.preventDefault() });
    el.omni = h("div", { class: "omni" }, el.sec, el.view, el.input, el.end = h("div", { class: "omni-end" }, el.zoom, el.badge, el.shield, el.site, el.shot, el.translate, el.reader, el.star), el.dd);
    el.progress = h("div", { class: "progress" }, h("i"));
    wirePeek(tb);
    el.tbGroup = h("div", { class: "tb-group" }, el.panel, el.back, el.fwd, el.reload, el.home);
    mount(tb, el.tbGroup, el.omni, el.progress);
    T.suggest.setOnChange(repaintSuggestions);
    wire();
  }

  /* Toolbar buttons draw 20px glyphs (Vivaldi's are larger than 16px, 1.3px strokes); the small ones inside the address field stay at 16. */
  const NAV_ICON = 20;
  function ibtn(name, title, onClick, extra) {
    return h("button", { class: "ibtn " + (extra || ""), title, "aria-label": title, onClick }, T.icon(name, extra === "sm" ? 16 : NAV_ICON));
  }

  function wire() {
    el.input.addEventListener("focus", () => { el.omni.classList.add("focus"); const t = S.activeTab(); el.input.value = t && t.url !== "godri://start" ? t.url : ""; el.input.select(); if (!el.input.value) update(); });
    el.input.addEventListener("blur", () => { el.omni.classList.remove("focus"); closeDD(); render(); });
    el.input.addEventListener("input", (e) => { noInline = /^delete/.test(e.inputType || ""); update(); });
    el.input.addEventListener("keydown", onKey);
  }

  function focus() {
    el.omni.classList.add("focus"); /* the input is display:none until .focus, so reveal it first */
    el.input.focus();
    el.input.select();
  }

  /* ---------- keyboard ---------- */
  function onKey(e) {
    if (e.key === "ArrowLeft" || e.key === "ArrowDown" || e.key === "ArrowUp") dropInline();
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (!rows.length) update();
      const down = e.key === "ArrowDown";
      sel = sel < 0 ? (down ? 0 : rows.length - 1) : (sel + (down ? 1 : -1) + rows.length) % Math.max(rows.length, 1);
      paintSel();
      e.preventDefault();
    } else if (e.key === "Delete" && e.shiftKey && rows[sel] && rows[sel].hid != null) {
      removeRow(sel);
      e.preventDefault();
    } else if (e.key === "Enter") {
      commit(e.altKey);
    } else if (e.key === "Escape") {
      if (inlined) dropInline();
      else if (el.dd.classList.contains("on")) closeDD();
      else el.input.blur();
      e.stopPropagation();
    }
  }

  function commit(newTab) {
    const row = rows[sel];
    const text = el.input.value.trim();
    el.input.blur();
    if (row && row.tab != null) return T.actions.selectTab(row.tab);
    if (row && row.copy != null) return U.copyText(row.copy).then(() => T.toast.show("Resultado copiado"), () => T.toast.show("Não foi possível copiar"));
    const target = row && row.url ? row.url : text;
    if (row && row.site) S.bumpTyped(row.url);
    else if (U.looksLikeUrl(target)) S.bumpTyped(/^[a-z][a-z0-9+.-]*:\/\//i.test(target) ? target : "https://" + target);
    if (row && row.url && (row.site || U.looksLikeUrl(target))) reportTyped(row);
    if (target) T.actions.navigate(target, newTab);
  }

  /* ---------- suggestions ---------- */
  /* The first row is what Enter does with the typed text; the core adds bookmarks and history (omnibox_query). */
  function firstRow(q, inline) {
    const nick = U.nickname(q, U.customEngines(S.settings()));
    if (nick) return { icon: "search", title: nick.query, sub: "Pesquisar com " + nick.name + " (" + nick.nick + ")", url: nick.url };
    if (inline) return { icon: "globe", title: inline, sub: "Abrir endereço", url: inline };
    if (U.looksLikeUrl(q)) return { icon: "globe", title: q, sub: "Abrir endereço", url: q };
    return { icon: "search", title: q, sub: "Pesquisar com " + U.engineName(S.settings()), url: q };
  }

  function tabRows(q) {
    const open = S.get().tabs.filter((t) => !t.active && t.engine !== "internal");
    return open.map((t) => ({ t, f: Math.max(U.fuzzy(q, t.title || ""), U.fuzzy(q, t.url || "")) })).filter((r) => r.f >= 0)
      .sort((a, b) => b.f - a.f).slice(0, 2).map((r) => ({ icon: "tabs", title: r.t.title, sub: "Mudar para esta aba", tab: r.t.id }));
  }

  const shortUrl = (u) => u.replace(/^https?:\/\//i, "").replace(/\/$/, "");

  function siteRows(items, first) {
    return items.filter((i) => i.url !== first.url).map((i) => ({ icon: i.bookmark ? "star" : "history", title: i.title, sub: shortUrl(i.url), url: i.url, site: true, bookmark: i.bookmark, hid: i.historyId }));
  }

  /* A calculation goes on top; Enter copies its result. The normal first row follows it. */
  function calcRows(q) {
    const result = T.calc.evaluate(q);
    return result === null ? [] : [{ icon: "bolt", title: "= " + result, sub: "Calculadora · Enter copia o resultado", copy: result }];
  }

  const buildRows = (q, inline) => { const first = firstRow(q, inline); return calcRows(q).concat([first], tabRows(q), T.suggest.rows(q, first), siteRows(coreItems, first)); };

  /* Counts the pick for the core's ranking: the row's address, or the site the completed host belongs to. */
  function reportTyped(row) {
    const host = (u) => U.host(u).replace(/^www\./, "");
    const hit = row.site ? row : coreItems.find((i) => host(i.url) === host(row.url));
    if (hit) send("omnibox_typed", { url: hit.url });
  }

  /* Empty field: the sites opened most from this bar, then the latest pages. Nothing is selected so Enter does not navigate by accident. */
  function recent() {
    const hist = S.get().history;
    const seen = new Set();
    const top = hist.filter((x) => S.typedCount(x.url) >= 2).sort((a, b) => S.typedCount(b.url) - S.typedCount(a.url))
      .filter((x) => { const k = U.host(x.url); if (seen.has(k)) return false; seen.add(k); return true; }).slice(0, 3)
      .map((x) => ({ icon: "star", title: x.title || x.url, sub: x.url, url: x.url, site: true }));
    const latest = hist.filter((x) => !top.includes(x) && !seen.has(U.host(x.url))).slice(0, 6 - top.length)
      .map((x) => ({ icon: "history", title: x.title || x.url, sub: x.url, url: x.url, site: true }));
    return top.concat(latest);
  }

  function update() {
    typed = el.input.value;
    inlined = false;
    const q = typed.trim();
    if (!q) { coreItems = []; T.suggest.cancel(); rows = recent(); sel = -1; return rows.length ? paintDD() : closeDD(); }
    send("omnibox_query", { text: typed, seq: ++seq });
    T.suggest.ask(typed);
    rows = buildRows(q, null);
    sel = 0;
    paintDD();
  }

  /* The core's answer: its rows, and the rest of the host written after the typed text, selected. */
  function onAnswer(n, answer) {
    if (n !== seq || document.activeElement !== el.input || el.input.value !== typed) return;
    coreItems = answer.items || [];
    const inline = noInline ? null : answer.inline;
    rows = buildRows(typed.trim(), inline);
    sel = 0;
    paintDD();
    if (inline && inline.startsWith(typed)) {
      el.input.value = inline;
      el.input.setSelectionRange(typed.length, inline.length);
      inlined = true;
    }
  }

  /* Search suggestions arrived: show them without moving the selection. */
  function repaintSuggestions() {
    if (document.activeElement !== el.input || !typed.trim()) return;
    rows = buildRows(typed.trim(), inlined ? el.input.value : null);
    sel = Math.min(sel, rows.length - 1);
    paintDD();
  }

  /* Esc or an arrow key gives up the completion: only the typed text stays. */
  function dropInline() {
    if (!inlined) return;
    inlined = false;
    el.input.value = typed;
    el.input.setSelectionRange(typed.length, typed.length);
  }

  /* Title, a dash, the address in blue; a pill for bookmarks and an x for history suggestions. */
  function rowNode(r, i) {
    const pill = r.bookmark ? h("span", { class: "sg-pill" }, "Favorito") : null;
    const del = r.hid != null ? h("button", { class: "sg-x", title: "Remover do histórico (Shift+Del)", "aria-label": "Remover do histórico", onClick: (e) => { e.stopPropagation(); removeRow(i); } }, T.icon("close", 12)) : null;
    return h("div", { class: "sg" + (i === sel ? " hot" : ""), role: "option", onClick: () => { sel = i; commit(false); } },
      T.icon(r.icon, 16), h("span", { class: "sg-t ellipsis" }, r.title), h("span", { class: "sg-d" }, "–"), h("span", { class: "sg-u ellipsis" }, r.sub), pill, del);
  }

  /* Forgets the history of a suggested address; a bookmark stays listed without its x. */
  function removeRow(i) {
    const row = rows[i];
    if (!row || row.hid == null) return;
    send("history_remove_url", { url: row.url });
    coreItems = coreItems.flatMap((it) => (it.url !== row.url ? [it] : it.bookmark ? [Object.assign({}, it, { historyId: null })] : []));
    rows = buildRows(typed.trim(), inlined ? el.input.value : null);
    sel = Math.min(sel, rows.length - 1);
    paintDD();
  }

  function paintDD() {
    mount(el.dd, [rows.map(rowNode), T.suggest.card(typed)]);
    if (!el.dd.classList.contains("on")) {
      el.dd.classList.add("on");
      release = T.layout.holdWhile(el.dd);
    }
  }

  function paintSel() {
    el.dd.querySelectorAll(".sg").forEach((n, i) => { n.classList.toggle("hot", i === sel); if (i === sel) n.scrollIntoView({ block: "nearest" }); });
  }

  function closeDD() {
    rows = [];
    T.suggest.cancel();
    el.dd.classList.remove("on");
    if (release) { release(); release = null; }
  }

  /* ---------- render ---------- */
  function viewNodes(t) {
    if (!t || t.url === "godri://start") return h("span", { class: "ph" }, "Pesquisar ou digitar um endereço");
    const p = U.splitUrl(t.url);
    if (!p) return t.url;
    return [p.secure ? "" : p.scheme, h("b", null, p.host), p.rest];
  }

  /* Same cleanup as the Rust side: C0 controls and spaces at the ends, tab/CR/LF removed, backslash read as slash. */
  function cleanUrl(url) {
    return String(url || "").replace(/^[\x00-\x20]+|[\x00-\x20]+$/g, "").replace(/[\t\r\n]/g, "").replace(/\\/g, "/");
  }

  function isHttpUrl(url) {
    return /^http:\/\//i.test(cleanUrl(url));
  }

  function isLocalHost(url) {
    try {
      const h = new URL(cleanUrl(url)).hostname;
      return h === "localhost" || /^127\.(\d{1,3}\.){2}\d{1,3}$/.test(h) || h === "[::1]";
    } catch (_) {
      return false;
    }
  }

  function secIcon(t) {
    const internal = !t || U.isInternal(t.url);
    const secure = t && /^https:/i.test(cleanUrl(t.url));
    const local = !internal && !secure && t && isLocalHost(t.url);
    const warn = !internal && !secure && !local && t && isHttpUrl(t.url);
    const key = internal ? "int" : secure ? "sec" : local ? "loc" : warn ? "warn" : "neu";
    if (key === prev.sec) return;
    prev.sec = key;
    el.sec.className = "sec" + (warn ? " warn" : internal || local || key === "neu" ? " int" : "");
    el.sec.replaceChildren(T.icon(warn ? "warn" : secure ? "lock" : "info", 14));
    if (warn) el.sec.appendChild(h("span", { class: "sec-text" }, "Não seguro"));
    el.sec.title = internal ? "Página interna do Godri" : secure ? "Conexão segura (HTTPS)" : local ? "Endereço local" : warn ? "Conexão não segura" : "Sem aviso de conexão";
  }

  function engineBadge(t) {
    const e = t ? t.engine : "internal";
    const show = S.settings().showTechDetails ? "1" : "0";
    const key = e + "|" + show;
    if (key === prev.badge) return;
    prev.badge = key;
    el.badge.style.display = show === "1" ? "" : "none";
    const name = e === "servo" ? "SERVO" : e === "chromium" ? "CHROMIUM" : "INTERNO";
    el.badge.replaceChildren(h("span", { class: "dot " + (e === "internal" ? "" : e) }), name);
    el.badge.disabled = e === "internal";
    el.badge.title = e === "internal" ? "Página interna: sem motor" : "Motor: " + name + ". Clique para trocar para " + (e === "servo" ? "Chromium" : "Servo");
  }

  /* The core says whether the page has history in each direction; no answer keeps both on. */
  function historyButtons(t) {
    const back = !!t && t.canBack === false;
    const fwd = !!t && t.canForward === false;
    if (back !== prev.back) { el.back.disabled = back; prev.back = back; }
    if (fwd !== prev.fwd) { el.fwd.disabled = fwd; prev.fwd = fwd; }
  }

  function render() {
    const t = S.activeTab(), s = S.settings();
    historyButtons(t);
    secIcon(t);
    if (document.activeElement !== el.input) {
      const viewKey = !t || t.url === "godri://start" ? "" : t.url;
      if (viewKey !== prev.view) {
        prev.view = viewKey;
        el.view.replaceChildren(...[].concat(viewNodes(t)).map((n) => (n instanceof Node ? n : document.createTextNode(n))));
      }
    }
    engineBadge(t);
    const internal = !t || U.isInternal(t.url);
    const bm = !!(t && S.get().bookmarks.find((b) => b.url === t.url));
    const starKey = (internal ? "1" : "0") + "|" + (bm ? "1" : "0");
    if (starKey !== prev.star) {
      prev.star = starKey;
      el.star.classList.toggle("on", bm);
      el.star.firstChild.classList.toggle("filled", bm);
      el.star.title = bm ? "Remover dos favoritos (Ctrl+D)" : "Adicionar aos favoritos (Ctrl+D)";
      el.star.style.display = internal ? "none" : "";
    }
    paintShield(t, internal);
    T.siteActions.paint(el.site, internal);
    const reading = !!(t && t.reader);
    const readKey = (internal ? "1" : "0") + "|" + (reading ? "1" : "0");
    if (readKey !== prev.reading) {
      prev.reading = readKey;
      el.shot.style.display = internal ? "none" : "";
      el.reader.style.display = internal ? "none" : "";
      el.translate.style.display = internal ? "none" : "";
      el.reader.classList.toggle("on", reading);
      el.reader.title = reading ? "Sair do modo leitura (F9)" : "Modo leitura (F9)";
    }
    const z = t ? t.zoom || 1 : 1;
    const showZoom = !internal && Math.abs(z - (s.defaultZoom || 1)) > 0.005;
    const zoomPct = Math.round(z * 100);
    const zoomKey = (showZoom ? "1" : "0") + "|" + zoomPct;
    if (zoomKey !== prev.zoom) {
      prev.zoom = zoomKey;
      el.zoom.style.display = showZoom ? "" : "none";
      el.zoom.textContent = zoomPct + "%";
    }
    const loading = !!(t && t.loading);
    if (loading !== prev.loading) {
      prev.loading = loading;
      el.reload.replaceChildren(T.icon(loading ? "close" : "reload", NAV_ICON));
      el.reload.title = loading ? "Parar" : "Recarregar (F5)";
      el.progress.classList.toggle("on", loading);
    }
    applyToolbar();
    const showHome = !!s.showHomeButton;
    if (showHome !== prev.home) {
      prev.home = showHome;
      el.home.style.display = showHome ? "" : "none";
    }
    const panelTip = T.actions.tip("Painel lateral", "toggle-panel");
    if (panelTip !== prev.panelTip) {
      prev.panelTip = panelTip;
      el.panel.title = panelTip;
      el.panel.setAttribute("aria-label", panelTip);
    }
  }

  /* ---------- blocker shield ---------- */
  const MODES = [["off", "Desligado"], ["trackers", "Só rastreadores"], ["ads", "Rastreadores e anúncios"]];
  const siteAllowed = (t) => { const host = U.host(t.url); return !!host && (S.settings().adblockAllow || []).some((a) => host === a || host.endsWith("." + a)); };

  function paintShield(t, internal) {
    const mode = S.settings().adblock || "off";
    const on = mode !== "off" && !internal;
    const n = on ? (t.blocked || 0) : 0, allowed = on && siteAllowed(t);
    const key = (on ? "1" : "0") + "|" + (allowed ? "1" : "0") + "|" + n;
    if (key === prev.shield) return;
    prev.shield = key;
    el.shield.style.display = on ? "" : "none";
    if (!on) return;
    el.shield.classList.toggle("on", n > 0 && !allowed);
    el.shield.classList.toggle("off", allowed);
    el.shield.querySelector(".count").textContent = !allowed && n > 0 ? (n > 99 ? "99+" : String(n)) : "";
    el.shield.title = allowed ? "Bloqueador desligado neste site" : n + " bloqueados nesta página";
  }

  function shieldMenu() {
    const t = S.activeTab();
    if (!t) return;
    const host = U.host(t.url), allowed = siteAllowed(t), mode = S.settings().adblock || "off";
    const ready = S.get().blocker && S.get().blocker.ready;
    const toggleSite = () => S.updateSettings((s) => {
      const list = (s.adblockAllow || []).filter((a) => host !== a && !host.endsWith("." + a));
      s.adblockAllow = allowed ? list : list.concat(host);
    });
    T.menus.showAt(el.shield, [
      { header: ready ? (t.blocked || 0) + " bloqueados nesta página" : "Carregando listas de bloqueio…" },
      { label: allowed ? "Bloquear neste site" : "Permitir anúncios neste site", icon: "shield", disabled: !host, onClick: () => { toggleSite(); T.toast.show(allowed ? "Bloqueio ligado em " + host : "Bloqueio desligado em " + host + ". Recarregue a página."); } },
      { sep: true },
      ...MODES.map(([v, l]) => ({ label: l, checked: mode === v, onClick: () => S.updateSettings((s) => { s.adblock = v; }) })),
      { sep: true },
      { label: "Configurações de privacidade", icon: "sliders", onClick: () => T.actions.openInternal("godri://settings", "privacidade") },
    ], "right");
  }

  function shotMenu() {
    T.menus.showAt(el.shot, [
      { label: "Capturar a página", icon: "camera", kbd: T.actions.keyLabel({ id: "capture-page", kbd: "Ctrl+Shift+S" }), onClick: () => T.capture.page() },
      { label: "Capturar uma área", icon: "camera", kbd: T.actions.keyLabel({ id: "capture-area", kbd: "Ctrl+Shift+A" }), onClick: () => T.capture.area() },
      { label: "Capturar a página inteira", icon: "camera", kbd: "", onClick: () => T.capture.full() },
      { label: "Copiar a página visível", icon: "camera", kbd: "", onClick: () => T.capture.copy() },
      { label: "Copiar a página inteira", icon: "camera", kbd: "", onClick: () => T.capture.copyFull() },
    ], "right");
  }

  const mainMenu = (anchor) => T.mainmenu.open(anchor);

  T.addressbar = { BUTTONS, NAV_BUTTONS, orderOf, navOrderOf, peekToolbar, build, render, focus, mainMenu, onAnswer, isFocused: () => document.activeElement === el.input, closeSuggestions: closeDD, isOpen: () => el.dd.classList.contains("on") };
})((window.T = window.T || {}));
