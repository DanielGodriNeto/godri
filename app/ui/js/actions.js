/* Single registry of user commands: used by shortcuts, palette, menus and the settings page. */
(function (T) {
  "use strict";
  const S = T.store, send = (c, f) => T.ipc.send(c, f);
  const active = () => S.activeTab();

  function newTab(url) {
    S.ui.pendingWs = S.ui.workspace;
    send("new_tab", url ? { url } : {});
  }
  function newPrivateTab(url) {
    S.ui.pendingWs = S.ui.workspace;
    send("new_private_tab", url ? { url } : {});
  }
  const selectTab = (id) => send("select", { id });
  function closeTab(id) {
    if (T.tabs.isClosing && T.tabs.isClosing(id)) return Promise.resolve(false);
    const p = T.tabs.animateClose(id);
    S.optimisticClose(id);
    send("close", { id });
    return p;
  }

  function openInternal(url, cat) {
    if (cat) S.setUi({ settingsCat: cat });
    const have = S.get().tabs.find((t) => t.url === url);
    if (have) { selectTab(have.id); T.settingsPage && T.settingsPage.render(true); return; }
    newTab(url);
  }

  /* The core acts only if the tab named here is still the active one: a switch in flight drops the text. */
  function navigate(text, inNewTab) {
    const t = text.trim();
    const custom = !T.util.isInternal(t) && !T.util.looksLikeUrl(t) ? T.util.customSearchUrl(S.settings(), t) : null;
    const target = custom || text;
    const cur = S.activeTab();
    if (inNewTab) return cur && cur.private ? newPrivateTab(target) : newTab(target);
    send("navigate", { text: target, tab: cur ? cur.id : null });
  }

  function cycle(dir) {
    const list = S.wsTabs();
    if (list.length < 2) return;
    const i = list.findIndex((t) => t.active);
    selectTab(list[(i + dir + list.length) % list.length].id);
  }

  function gotoIndex(n) {
    const list = S.wsTabs();
    const t = n === 9 ? list[list.length - 1] : list[n - 1];
    if (t) selectTab(t.id);
  }

  function toggleBookmark() {
    const t = active();
    if (!t || T.util.isInternal(t.url)) return T.toast.show("Páginas internas não podem ser favoritas");
    const b = S.get().bookmarks.find((x) => x.url === t.url);
    if (b) send("bookmark_remove", { id: b.id });
    else send("bookmark_add", { url: t.url, title: t.title });
  }

  function togglePanel(id) {
    const next = S.ui.panel === id ? null : id;
    S.setUi({ panel: next }, "panel");
    T.panels.render();
  }

  /* The panel opens even when the user hid its rail button earlier (it was added after their settings were saved). */
  function openFeeds(detect) {
    if (!S.settings().panels.includes("feeds")) S.updateSettings((s) => { s.panels = S.PANEL_IDS.filter((p) => p === "feeds" || s.panels.includes(p)); });
    if (S.ui.panel !== "feeds") { S.setUi({ panel: "feeds" }, "panel"); T.panels.render(); }
    if (detect) T.feeds.detect();
  }

  function swapEngine(id) {
    const t = id != null ? S.get().tabs.find((x) => x.id === id) : active();
    if (!t || t.engine === "internal") return T.toast.show("Páginas internas não têm motor");
    if (!t.active) selectTab(t.id);
    send("swap");
  }

  function hibernate(id) {
    const t = S.get().tabs.find((x) => x.id === id);
    if (!t || t.engine === "internal") return;
    if (t.active) return T.toast.show("A aba ativa não pode hibernar");
    send("hibernate", { id });
  }

  function setZoom(level) { send("zoom", { level: T.util.clamp(Math.round(level * 100) / 100, 0.25, 5) }); }
  function zoomBy(step) { const t = active(); if (t) setZoom((t.zoom || 1) + step); }

  function toggleStatus() { S.updateSettings((s) => { s.showStatusBar = !s.showStatusBar; }); }

  /* Local natural-language command: asks for one line in the standard dialog and sends it to the core. */
  async function runNlCommand() {
    const r = await T.dialog.ask({
      title: "Comando em linguagem natural",
      text: "Exemplos: nova aba, fechar aba, recarregar, voltar, zoom 125%, modo leitura, localizar texto, silenciar aba, abrir example.com. O comando roda no computador e não chama nenhuma IA.",
      fields: [{ key: "text", label: "Comando", placeholder: "nova aba" }],
      ok: "Executar",
    });
    if (!r || !r.text) return;
    send("nl_command", { text: r.text });
  }

  async function newWorkspace() {
    const r = await T.dialog.ask({ title: "Novo espaço de trabalho", fields: [{ key: "name", label: "Nome", placeholder: "Ex.: Estudos" }], ok: "Criar" });
    if (!r) return;
    if (!S.allWorkspaces().includes(r.name)) S.ui.localWs.push(r.name);
    S.ui.workspace = r.name;
    S.ui.pendingWs = r.name;
    send("new_tab", {});
  }

  function switchWorkspace(name) {
    S.ui.workspace = name;
    const id = S.ui.lastActiveByWs[name];
    const tabs = S.wsTabs(name);
    const target = tabs.find((t) => t.id === id) || tabs[0];
    if (target) selectTab(target.id);
    else newTab();
    T.tabs.render();
  }

  async function newGroupFor(id) {
    const r = await T.dialog.ask({ title: "Novo grupo", fields: [{ key: "name", label: "Nome do grupo", placeholder: "Ex.: Pesquisa" }], ok: "Criar" });
    if (r) send("set_group", { id, group: r.name });
  }

  async function renameGroup(from) {
    const r = await T.dialog.ask({ title: "Renomear grupo", fields: [{ key: "name", label: "Nome", value: from }], ok: "Renomear" });
    if (r && r.name !== from) send("group_rename", { from, to: r.name });
  }

  function ungroup(name) {
    S.get().tabs.filter((t) => t.group === name).forEach((t) => send("set_group", { id: t.id, group: null }));
  }

  function closeOthers(id) {
    const keep = S.get().tabs.find((t) => t.id === id);
    if (!keep) return;
    S.wsTabs().filter((t) => t.id !== id && !t.pinned).forEach((t) => closeTab(t.id));
  }

  /* Defaults live in kbd/alt; settings.shortcuts[id] overrides them ("" = unbound). */
  function keysOf(a) {
    const o = S.settings().shortcuts || {};
    if (a.id in o) return o[a.id] ? [o[a.id]] : [];
    return [a.kbd].concat(a.alt || []).filter(Boolean);
  }
  const keyLabel = (a) => keysOf(a)[0] || "";

  /* "Name (Shortcut)": the tooltip every icon button carries. */
  function tip(name, id) {
    const a = A.find((x) => x.id === id);
    const key = a ? keyLabel(a) : "";
    return key ? name + " (" + key + ")" : name;
  }

  function bindings() {
    const map = new Map();
    A.forEach((a) => keysOf(a).forEach((k) => { if (!map.has(k)) map.set(k, a.id); }));
    return map;
  }

  function setShortcut(id, combo) {
    S.updateSettings((s) => { s.shortcuts = Object.assign({}, s.shortcuts); if (combo == null) delete s.shortcuts[id]; else s.shortcuts[id] = combo; });
  }

  function duplicateTab(id) {
    const t = S.get().tabs.find((x) => x.id === id);
    if (t && !T.util.isInternal(t.url)) newTab(t.url);
  }

  function closeRightOf(id) {
    const list = S.wsTabs();
    const i = list.findIndex((t) => t.id === id);
    list.slice(i + 1).filter((t) => !t.pinned).forEach((t) => closeTab(t.id));
  }

  /* Extra tabs that share an address: per address, keep the active tab or else the first one. */
  function duplicates() {
    const byUrl = new Map();
    S.wsTabs().filter((t) => !T.util.isInternal(t.url) && !t.pinned).forEach((t) => byUrl.set(t.url, (byUrl.get(t.url) || []).concat(t)));
    const extra = [];
    byUrl.forEach((tabs) => {
      const keep = tabs.find((t) => t.active) || tabs[0];
      tabs.forEach((t) => { if (t !== keep) extra.push(t); });
    });
    return extra;
  }
  const closeDuplicates = () => duplicates().forEach((t) => closeTab(t.id));

  const A = [
    { id: "new-tab", label: "Nova aba", icon: "plus", kbd: "Ctrl+T", run: () => newTab() },
    { id: "new-private-tab", label: "Nova aba privada", icon: "lock", kbd: "Ctrl+Shift+N", run: newPrivateTab },
    { id: "close-duplicates", label: "Fechar abas duplicadas", icon: "close", run: closeDuplicates },
    { id: "close-tab", label: "Fechar aba", icon: "close", kbd: "Ctrl+W", run: () => { const t = active(); if (t) closeTab(t.id); } },
    { id: "reopen", label: "Reabrir aba fechada", icon: "undo", kbd: "Ctrl+Shift+T", run: () => send("reopen_closed") },
    { id: "focus-address", label: "Focar barra de endereço", icon: "globe", kbd: "Ctrl+L", run: () => T.addressbar.focus() },
    { id: "next-tab", label: "Próxima aba (ordem da barra)", icon: "chevR", kbd: "Ctrl+PageDown", run: () => cycle(1) },
    { id: "prev-tab", label: "Aba anterior (ordem da barra)", icon: "chevL", kbd: "Ctrl+PageUp", run: () => cycle(-1) },
    { id: "bookmark", label: "Adicionar/remover favorito", icon: "star", kbd: "Ctrl+D", run: toggleBookmark },
    { id: "reload", label: "Recarregar", icon: "reload", kbd: "F5", alt: ["Ctrl+R", "Ctrl+Shift+R"], run: () => send("reload") },
    { id: "back", label: "Voltar", icon: "back", kbd: "Alt+←", run: () => send("back") },
    { id: "forward", label: "Avançar", icon: "forward", kbd: "Alt+→", run: () => send("forward") },
    { id: "find", label: "Localizar na página", icon: "search", kbd: "Ctrl+F", alt: ["F3"], run: () => T.findbar.open() },
    { id: "print", label: "Imprimir", icon: "download", kbd: "Ctrl+P", run: () => send("print") },
    { id: "save-pdf", label: "Salvar página como PDF", icon: "download", run: () => send("save_pdf") },
    { id: "picture-in-picture", label: "Picture-in-Picture do vídeo", icon: "external", run: () => send("picture_in_picture") },
    { id: "install-pwa", label: "Instalar site como app", icon: "window", run: () => send("pwa_install") },
    { id: "reader", label: "Modo leitura", icon: "reader", kbd: "F9", run: () => T.reader.toggle() },
    { id: "capture-page", label: "Capturar a página", icon: "camera", kbd: "Ctrl+Shift+S", run: () => T.capture.page() },
    { id: "capture-area", label: "Capturar uma área", icon: "camera", kbd: "Ctrl+Shift+A", run: () => T.capture.area() },
    { id: "capture-full", label: "Capturar a página inteira", icon: "camera", run: () => T.capture.full() },
    { id: "capture-copy", label: "Copiar a captura da página", icon: "camera", run: () => T.capture.copy() },
    { id: "capture-copy-full", label: "Copiar a captura da página inteira", icon: "camera", run: () => T.capture.copyFull() },
    { id: "tile", label: "Organizar abas lado a lado (Ctrl+clique nas abas)", icon: "layout", run: () => T.tiling.arrange() },
    { id: "untile", label: "Separar abas lado a lado", icon: "layout", run: () => T.tiling.untile() },
    { id: "tile-save", label: "Salvar layout lado a lado…", icon: "layout", run: () => T.tiling.saveLayout() },
    { id: "palette", label: "Comandos rápidos", icon: "cmd", kbd: "Ctrl+K", alt: ["F2"], run: () => T.palette.open() },
    { id: "nl-command", label: "Comando em linguagem natural", icon: "cmd", kw: "comando linguagem natural nl texto", run: runNlCommand },
    { id: "panel-assistant", label: "Assistente de IA", icon: "sparkle", run: () => togglePanel("assistant") },
    { id: "summarize-tabs", label: "Resumir abas abertas…", icon: "sparkle", run: () => { S.setUi({ panel: "assistant" }, "panel"); T.assistant.startMulti(); T.panels.render(); } },
    { id: "translate", label: "Traduzir a página", icon: "globe", run: () => T.translate.start() },
    { id: "panel-feeds", label: "Feeds (RSS e Atom)", icon: "rss", run: () => openFeeds(false) },
    { id: "feed-subscribe", label: "Assinar o feed desta página", icon: "rss", run: () => openFeeds(true) },
    { id: "feed-refresh", label: "Atualizar os feeds", icon: "reload", run: () => T.feeds.refresh() },
    { id: "panel-bookmarks", label: "Painel de favoritos", icon: "bookmark", kbd: "Ctrl+B", run: () => togglePanel("bookmarks") },
    { id: "panel-history", label: "Painel de histórico", icon: "history", kbd: "Ctrl+H", run: () => togglePanel("history") },
    { id: "panel-downloads", label: "Painel de downloads", icon: "download", kbd: "Ctrl+J", run: () => togglePanel("downloads") },
    { id: "panel-notes", label: "Painel de notas", icon: "note", kbd: "Ctrl+Shift+O", run: () => togglePanel("notes") },
    { id: "panel-reading", label: "Lista de leitura", icon: "reading", kbd: "Ctrl+Shift+L", run: () => togglePanel("reading") },
    { id: "panel-window", label: "Janelas e abas", icon: "window", kbd: "Ctrl+Shift+Y", run: () => togglePanel("window") },
    { id: "panel-memory", label: "Painel de memória", icon: "memory", run: () => togglePanel("memory") },
    { id: "toggle-panel", label: "Mostrar/ocultar painel lateral", icon: "panel", kbd: "F4", run: () => togglePanel(S.ui.panel ? S.ui.panel : S.settings().panels[0] || "bookmarks") },
    { id: "swap", label: "Trocar motor da aba (Servo/Chromium)", icon: "swap", run: () => swapEngine() },
    { id: "hibernate", label: "Hibernar aba atual", icon: "moon", run: () => { const t = active(); if (t) hibernate(t.id); } },
    { id: "settings", label: "Abrir configurações", icon: "sliders", kbd: "Ctrl+,", run: () => openInternal("godri://settings") },
    { id: "start", label: "Abrir página inicial", icon: "home", run: () => openInternal("godri://start") },
    { id: "status", label: "Mostrar/ocultar barra de status", icon: "layout", run: toggleStatus },
    { id: "site-actions", label: "Ações deste site (zoom, imagens, scripts)", icon: "sliders", run: () => T.siteActions.menu(document.querySelector(".site-btn")) },
    { id: "zoom-in", label: "Aumentar zoom", icon: "zoom", kbd: "Ctrl++", alt: ["Ctrl+="], run: () => zoomBy(0.1) },
    { id: "zoom-out", label: "Diminuir zoom", icon: "zoom", kbd: "Ctrl+-", run: () => zoomBy(-0.1) },
    { id: "zoom-reset", label: "Zoom padrão", icon: "zoom", kbd: "Ctrl+0", run: () => setZoom(S.settings().defaultZoom || 1) },
    { id: "new-workspace", label: "Novo espaço de trabalho", icon: "layers", run: newWorkspace },
    { id: "history-clear", label: "Limpar histórico", icon: "trash", run: () => T.panels.clearHistory() },
  ];
  T.presets.list.forEach((p) => A.push({ id: "layout-" + p.id, label: "Layout: " + p.label, icon: "layout", run: () => T.presets.apply(p.id) }));
  if (T.ipc.isMock) A.push({ id: "mock-flood", label: "[mock] Criar 40 abas", icon: "tabs", run: () => T.mock.flood(40) });

  T.actions = {
    list: () => A, bindings, keysOf, keyLabel, tip, setShortcut,
    run: (id) => { const a = A.find((x) => x.id === id); if (a) a.run(); },
    newTab, newPrivateTab, selectTab, closeTab, openInternal, navigate, cycle, gotoIndex, toggleBookmark, togglePanel,
    swapEngine, hibernate, setZoom, zoomBy, newWorkspace, switchWorkspace, newGroupFor, renameGroup, ungroup, closeOthers, toggleStatus, duplicateTab, closeRightOf, closeDuplicates, duplicates,
  };
})((window.T = window.T || {}));
