(function (T) {
  "use strict";
  const U = T.util;
  const PANEL_IDS = ["bookmarks", "downloads", "history", "notes", "reading", "feeds", "window", "assistant", "research", "memory"];

  const DEFAULT_SETTINGS = {
    theme: "dark", themeStyle: "koi", accent: "#ef7d42", density: "comfortable", uiZoom: 1, defaultZoom: 1,
    appIcon: "koi-day", customAppIcon: "",
    tabPosition: "top", newTabAt: "end", closeTabTo: "neighbor", tabCycle: "recent", httpsOnly: false, clearOnClose: { enabled: false, cookies: false, cache: false, history: false, siteData: false, permissions: false, extensions: false }, stackStyle: "flat", panelSide: "left", themeSchedule: { enabled: false, light: "07:00", dark: "19:00", mode: "fixed", place: null }, showStatusBar: true, autoHideUi: false, toolbarOrder: [], toolbarHidden: [], commandChains: [], panels: PANEL_IDS.slice(), hiddenWebPanels: [],
    searchEngine: "duckduckgo", searchSuggest: false, customEngines: [], enginePolicy: "auto", hibernateMinutes: 10, memoryCeilingMb: 2048, proxyMode: "system", proxyServer: "", autoGroup: true, gestures: true, rocker: true, gestureMap: { L: "back", R: "forward", U: "new-tab", D: "none", DR: "close-tab", DL: "none", UL: "none", UR: "none" }, passwords: true, showTechDetails: false, remoteFavicons: false,
    restoreSession: true, aiSkills: [], automations: [], mcpServers: [], aiBoost: "", downloadDir: "", askDownloadLocation: false, revealDownloads: false, adblock: "off", adblockAllow: [], pdfOrientation: "portrait", pdfMargins: "normal", pdfBackgrounds: false, pdfPaper: "a4", pdfHeaderFooter: false, agentMode: false, agentMaxTabs: 8, homePage: "godri://start", showHomeButton: false, shortcuts: {},
    startPage: {
      speedDial: [
        { title: "YouTube", url: "https://youtube.com" },
        { title: "GitHub", url: "https://github.com" },
        { title: "Wikipédia", url: "https://pt.wikipedia.org" },
      ],
      groups: ["Início", "Compras", "Viagens"],
      columns: 5, showSearch: true, showClock: true, showWeather: true, showStats: true, showBookmarks: true, showHistory: true, city: "", background: "default",
    },
  };

  /* Persistence goes to the core (settings.json -> uiState) through IPC. */
  const persist = (k, v) => { T.uiState.set(k, v); };
  const typedFrom = (raw) => {
    const out = Object.create(null);
    if (raw && typeof raw === "object" && !Array.isArray(raw)) Object.keys(raw).forEach((k) => { if (Number.isInteger(raw[k]) && raw[k] > 0) out[k] = raw[k]; });
    return out;
  };
  const hasOwnTyped = (host) => Object.prototype.hasOwnProperty.call(ui.typed, host);

  const ui = {
    workspace: null, lastActiveId: null, lastActiveWs: null, lastActiveByWs: {}, known: new Set(), pendingWs: null, localWs: [],
    panel: null, panelW: 300, collapsed: new Set(), typed: Object.create(null), suggestDismissed: false, settingsCat: "geral", startGroup: null,
  };

  let state = emptyState(), hasState = false, uiHydrated = false;

  function syncUi(data) {
    ui.panel = data.panel;
    ui.panelW = data.panelW;
    ui.collapsed = new Set(data.collapsed || []);
    ui.typed = typedFrom(data.typed);
    ui.suggestDismissed = data.suggestDismissed === true;
    if (hasState && state.settings) state.settings.uiState = T.uiState.all();
  }
  T.uiState.subscribe(syncUi);
  syncUi(T.uiState.defaults());
  const subs = new Set();
  const closingIds = new Map(); // id -> expiry timestamp (ms) to ignore stale in-flight snapshots

  function filterClosing(tabs) {
    if (!closingIds.size || !Array.isArray(tabs)) return tabs;
    const now = performance.now();
    const present = new Set(tabs.map((t) => t.id));
    closingIds.forEach((exp, id) => {
      if (!present.has(id) || now >= exp) closingIds.delete(id);
    });
    if (!closingIds.size) return tabs;
    return tabs.filter((t) => !closingIds.has(t.id));
  }

  function emptyState() {
    return { tabs: [], closedCount: 0, workspaces: [], groups: [], bookmarks: [], history: [], notes: [], reading: [], downloads: [], sessions: [], memory: { appMB: 0, liveTabs: 0, hibernatedTabs: 0 }, agent: { enabled: false, active: false }, permissionPrompt: null, permissions: [], blocker: { mode: "off", ready: false }, webPanels: [], webPanel: null, panelUnread: {}, tile: null, tileLayouts: [], settings: U.clone(DEFAULT_SETTINGS) };
  }

  const allWorkspaces = () => Array.from(new Set(state.workspaces.concat(ui.localWs)));
  const defaultWs = () => allWorkspaces()[0] || "Geral";
  const tabWs = (t) => t.workspace || defaultWs();
  const activeTab = () => state.tabs.find((t) => t.active) || null;
  const wsTabs = (ws) => state.tabs.filter((t) => tabWs(t) === (ws || ui.workspace));
  const groupInfo = (name) => state.groups.find((g) => g.name === name) || { name, color: U.groupColor(name) };

  function reconcileWorkspace() {
    const list = allWorkspaces();
    const a = activeTab();
    const fresh = state.tabs.filter((t) => !ui.known.has(t.id));
    if (ui.pendingWs && fresh.length) {
      const target = fresh.find((t) => t.active) || fresh[0];
      if (tabWs(target) !== ui.pendingWs) T.ipc.send("set_workspace", { id: target.id, workspace: ui.pendingWs });
      ui.workspace = ui.pendingWs;
      ui.pendingWs = null;
      if (a) { ui.lastActiveId = a.id; ui.lastActiveWs = tabWs(a); }
    }
    if (!ui.workspace || !list.includes(ui.workspace)) ui.workspace = list[0] || "Geral";
    if (a && (a.id !== ui.lastActiveId || tabWs(a) !== ui.lastActiveWs)) {
      ui.lastActiveId = a.id;
      ui.lastActiveWs = tabWs(a);
      if (list.includes(tabWs(a))) ui.workspace = tabWs(a);
    }
    if (a) ui.lastActiveByWs[tabWs(a)] = a.id;
    ui.localWs = ui.localWs.filter((w) => !state.workspaces.includes(w));
    ui.known = new Set(state.tabs.map((t) => t.id));
  }

  function setState(raw) {
    const rawSettings = raw.settings || {};
    if (!uiHydrated && rawSettings.uiState !== undefined) {
      uiHydrated = true;
      T.uiState.hydrate(rawSettings.uiState);
    }
    const s = Object.assign(emptyState(), raw);
    s.settings = U.clone(U.deepMerge(DEFAULT_SETTINGS, rawSettings));
    s.settings.uiState = T.uiState.all();
    s.tabs = filterClosing(s.tabs);
    state = s;
    hasState = true;
    reconcileWorkspace();
    subs.forEach((fn) => fn(state, null));
  }

  function patchState(raw) {
    if (!hasState) return setState(raw);
    const next = Object.assign({}, state);
    const changed = {};
    for (const k in raw) {
      if (k === "tabUpdates") {
        const byId = new Map(raw.tabUpdates.map((t) => [t.id, t]));
        next.tabs = filterClosing(state.tabs.map((t) => byId.get(t.id) || t));
        changed.tabs = true;
      } else if (k === "tabs") {
        next.tabs = filterClosing(raw.tabs);
        changed.tabs = true;
      } else if (k === "settings") {
        const rawSettings = raw.settings || {};
        if (!uiHydrated && rawSettings.uiState !== undefined) {
          uiHydrated = true;
          T.uiState.hydrate(rawSettings.uiState);
        }
        next.settings = U.clone(U.deepMerge(DEFAULT_SETTINGS, rawSettings));
        next.settings.uiState = T.uiState.all();
        changed.settings = true;
      } else {
        next[k] = raw[k];
        changed[k] = true;
      }
    }
    state = next;
    reconcileWorkspace();
    subs.forEach((fn) => fn(state, changed));
  }

  function optimisticClose(id) {
    const idx = state.tabs.findIndex((t) => t.id === id);
    if (idx < 0 || state.tabs.length <= 1) return false;
    closingIds.set(id, performance.now() + 1000);
    const removed = state.tabs[idx];
    const nextTabs = state.tabs.filter((t) => t.id !== id).map((t) => Object.assign({}, t));
    if (removed.active && nextTabs.length) {
      const policy = (state.settings && state.settings.closeTabTo) || "neighbor";
      const ws = tabWs(removed);
      const sameWs = nextTabs.filter((t) => tabWs(t) === ws);
      let target = null;
      if (policy === "recent") {
        const lastId = ui.lastActiveByWs[ws];
        if (lastId && lastId !== id) target = sameWs.find((t) => t.id === lastId) || null;
      }
      if (!target) {
        const wsBefore = state.tabs.filter((t) => tabWs(t) === ws);
        const wsIdx = wsBefore.findIndex((t) => t.id === id);
        target = sameWs[Math.min(wsIdx, sameWs.length - 1)] || nextTabs[Math.min(idx, nextTabs.length - 1)];
      }
      if (target) target.active = true;
    }
    const closedCount = (state.closedCount || 0) + 1;
    state = Object.assign({}, state, { tabs: nextTabs, closedCount });
    reconcileWorkspace();
    subs.forEach((fn) => fn(state, { tabs: nextTabs, closedCount }));
    return true;
  }

  function updateSettings(mutator) {
    const next = U.clone(state.settings);
    mutator(next);
    state.settings = next;
    subs.forEach((fn) => fn(state));
    T.ipc.send("settings_set", { settings: next });
  }

  function setUi(patch, key) {
    Object.assign(ui, patch);
    if (key) persist(key, ui[key]);
  }
  function toggleCollapsed(name) {
    if (!ui.collapsed.delete(name)) ui.collapsed.add(name);
    persist("collapsed", Array.from(ui.collapsed));
  }

  /* How often each site was opened from the address bar; ranks suggestions. Kept on this device only. */
  const TYPED_MAX = 200;
  function bumpTyped(url) {
    const host = U.host(url);
    if (!host) return;
    ui.typed[host] = (hasOwnTyped(host) ? ui.typed[host] : 0) + 1;
    const keys = Object.keys(ui.typed);
    if (keys.length > TYPED_MAX) keys.sort((a, b) => ui.typed[a] - ui.typed[b]).slice(0, keys.length - TYPED_MAX).forEach((k) => delete ui.typed[k]);
    persist("typed", ui.typed);
  }
  const typedCount = (url) => { const h = U.host(url); return h && hasOwnTyped(h) ? ui.typed[h] : 0; };

  /* Applies a UI state received from the core (legacy migration reply or import). */
  function applyUiState(raw) {
    if (raw === undefined) return;
    uiHydrated = true;
    T.uiState.hydrate(raw);
    if (hasState && state.settings) state.settings.uiState = T.uiState.all();
    subs.forEach((fn) => fn(state, { settings: true }));
  }

  T.store = {
    ui, PANEL_IDS, DEFAULT_SETTINGS, persist, applyUiState,
    get: () => state,
    settings: () => state.settings,
    subscribe: (fn) => { subs.add(fn); },
    setState, patchState, optimisticClose, updateSettings, setUi, toggleCollapsed, bumpTyped, typedCount,
    allWorkspaces, defaultWs, tabWs, activeTab, wsTabs, groupInfo,
  };
})((window.T = window.T || {}));
