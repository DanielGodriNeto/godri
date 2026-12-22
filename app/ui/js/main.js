(function (T) {
  "use strict";
  const S = T.store;
  let raf = 0, pendingFull = false, pending = {};

  function renderAll() {
    const full = pendingFull;
    const ch = pending;
    pendingFull = false;
    pending = {};
    if (full || ch.settings) T.theme.apply(S.settings());
    if (full || ch.tabs || ch.groups || ch.workspaces || ch.closedCount || ch.settings || ch.tile) T.tabs.render();
    if (full || ch.tabs || ch.site || ch.bookmarks || ch.blocker || ch.settings) T.addressbar.render();
    if (full || S.ui.panel || S.get().webPanel != null || ch.webPanels || ch.webPanel || ch.settings) T.panels.render();
    if (full || ch.tabs || ch.memory || ch.site || ch.settings) T.statusbar.render();
    if (full || ch.tabs || ch.agent || ch.permissionPrompt) T.agentbar.render();
    if (full || T.findbar.isOpen() || ch.tabs) T.findbar.render();
    if (full || ch.tabs || ch.settings) T.content.render();
    if (full || ch.tile || ch.tabs) T.tiling.render();
  }

  function schedule(_, changed) {
    if (!changed) pendingFull = true;
    else if (!pendingFull) Object.assign(pending, changed);
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(renderAll);
  }

  function boot() {
    window.godri = {
      onState: (s) => S.setState(s),
      onStatePatch: (p) => S.patchState(p),
      onToast: (t) => T.toast.show(String(t)),
      onPictureInPicture: (r) => { if (r && r.message) T.toast.show(String(r.message)); },
      onPwa: (r) => { if (r && r.message) T.toast.show(String(r.message)); },
      onExtensions: (list) => T.settingsPage.setExtensions(Array.isArray(list) ? list : []),
      onFind: (r) => T.findbar.onFind(r),
      onSuggest: (n, list) => T.suggest.onSuggest(n, list),
      onOmnibox: (n, answer) => T.addressbar.onAnswer(n, answer),
      onThumb: (id, url) => T.thumbs.onThumb(id, url),
      onReader: (id, article) => T.reader.onReader(id, article),
      onAssistant: (res) => T.assistant.onAssistant(res),
      onObscura: (res) => T.obscura.onObscura(res),
      onTranslate: (res) => T.translate.onTranslate(res),
      onAiTest: (res) => T.aiSettings.onAiTest(res),
      onDefaultBrowser: (res) => T.settingsPage.setDefaultBrowser(res),
      onImport: (res) => T.settingsPage.setImport(res),
      onSettingsLegacy: (res) => {
        if (!res || !res.ok) return;
        if (res.uiState) S.applyUiState(res.uiState);
        if (T.legacy) T.legacy.clear();
      },
      onNlCommand: (res) => T.aiTools.onNlCommand(res),
      onMcpTest: (res) => T.aiTools.onMcpTest(res),
      onFeeds: (d) => T.feeds.onFeeds(d),
      onFeedCandidates: (d) => T.feeds.onCandidates(d),
      onCapture: (url, mode) => T.capture.onCapture(url, mode),
      onWindowState: (s) => T.windowFrame.onWindowState(s),
      onPopupDismiss: () => { T.menus.close(); T.addressbar.closeSuggestions(); },
      onKey: (info) => T.shortcuts.replay(info),
      onPageMenu: (m) => T.menus.show(m.items.map((it, i) => (it.sep ? { sep: true } : { label: it.label, disabled: !it.enabled, onClick: () => T.ipc.send("page_menu_pick", { index: i }) })), m.x, m.y, () => setTimeout(() => T.ipc.send("page_menu_close"), 0)),
      onPageMenuProbe: () => {},
    };
    T.thumbs.init();
    T.hovercard.init();
    T.addressbar.build();
    T.statusbar.build();
    T.content.init();
    T.layout.init(document.getElementById("content"));
    T.cycler.init();
    T.shortcuts.init();
    T.windowFrame.init();
    T.theme.watchSystem();
    T.themeEditor.applySaved();
    if (T.mods) T.mods.apply();
    T.uiState.subscribe(() => {
      if (T.themeEditor) T.themeEditor.applySaved();
      if (T.mods) T.mods.apply();
    });
    S.subscribe(schedule);
    /* One-time migration: the core writes settings.json before we clear the old keys. */
    if (T.legacy) T.legacy.migrate();
    T.ipc.send("ready");
    T.ipc.send("feeds_get");
    if (T.ipc.isMock) window.godri.onState(T.mock.initial());
  }

  document.addEventListener("DOMContentLoaded", boot);
})((window.T = window.T || {}));
