(function (T) {
  "use strict";
  const U = T.util;
  const PANEL_IDS = ["bookmarks", "downloads", "history", "notes", "reading", "feeds", "window", "assistant", "research", "memory"];

  const DEFAULT_SETTINGS = {
    theme: "dark", themeStyle: "koi", accent: "#ef7d42", density: "comfortable", uiZoom: 1, defaultZoom: 1,
    appIcon: "koi-day", customAppIcon: "",
    tabPosition: "top", newTabAt: "end", closeTabTo: "neighbor", tabCycle: "recent", httpsOnly: false, clearOnClose: { enabled: false, cookies: false, cache: false, history: false, siteData: false, permissions: false, extensions: false }, stackStyle: "flat", panelSide: "left", themeSchedule: { enabled: false, light: "07:00", dark: "19:00", mode: "fixed", place: null }, showStatusBar: true, autoHideUi: false, toolbarOrder: [], toolbarHidden: [], commandChains: [], panels: PANEL_IDS.slice(), hiddenWebPanels: [],
    searchEngine: "duckduckgo", searchSuggest: false, customEngines: [], enginePolicy: "auto", hibernateMinutes: 10, memoryCeilingMb: 2048, proxyMode: "system", proxyServer: "", autoGroup: true, gestures: true, rocker: true, gestureMap: { L: "back", R: "forward", U: "new-tab", D: "none", DR: "close-tab", DL: "none", UL: "none", UR: "none" }, passwords: true, showTechDetails: false, remoteFavicons: false,
    restoreSession: true, semanticHistory: false, aiSkills: [], automations: [], mcpServers: [], aiBoost: "", downloadDir: "", askDownloadLocation: false, revealDownloads: false, adblock: "off", adblockAllow: [], pdfOrientation: "portrait", pdfMargins: "normal", pdfBackgrounds: false, pdfPaper: "a4", pdfHeaderFooter: false, agentMode: false, agentMaxTabs: 8, homePage: "godri://start", showHomeButton: false, shortcuts: {},
    startPage: {
      speedDial: [
        { title: "YouTube", url: "https://youtube.com" },
        { title: "GitHub", url: "https://github.com" },
        { title: "Wikipédia", url: "https://pt.wikipedia.org" },
      ],
      groups: ["Início", "Compras", "Viagens"],
      columns: 5, showSearch: true, showClock: true, showWeather: true, showStats: true, showBookmarks: true, showHistory: true, city: "", background: "koi",
    },
  };

  const store = (() => { try { return window.localStorage; } catch (e) { return null; } })();
  /* The "tandem." key prefix is the product's old name, kept so saved UI preferences survive the rename. */
  const saved = (k, d) => { try { return JSON.parse(store.getItem("tandem." + k)) ?? d; } catch (e) { return d; } };

  /* PRIVACY, the one write point. While a private tab is active, only these raw keys (plain preferences) may be
     written or removed. Anything typed in a private tab (typed hosts, drafts, queries) stays out of storage. */
  const PRIVATE_WRITABLE = new Set(["tandem.panel", "tandem.panelW", "tandem.collapsed", "tandem.suggestDismissed",
    "tandem.mods.v1", "godri.reader", "godri.startBg", "godri.themes", "godri.themes.active"]);
  const activeIsPrivate = () => { const a = state.tabs.find((t) => t.active); return !!(a && a.private); };
  const canWrite = (rawKey) => !activeIsPrivate() || PRIVATE_WRITABLE.has(rawKey);
  function writeStorage(rawKey, value) {
    if (!canWrite(rawKey)) return false;
    try { store.setItem(rawKey, value); return true; } catch (e) { return false; /* storage unavailable */ }
  }
  function removeStorage(rawKey) {
    if (!canWrite(rawKey)) return false;
    try { store.removeItem(rawKey); return true; } catch (e) { return false; }
  }
  const persist = (k, v) => writeStorage("tandem." + k, JSON.stringify(v));

  /* PRIVACY, the one clear point. Each field tied to a tab registers a clear function here. When the active tab id
     changes, every clear runs synchronously, before any later state reaches the field. */
  const tabFields = [];
  const registerTabField = (clear) => { tabFields.push(clear); };
  let lastActiveId = null, haveActive = false;
  function emit(changed) {
    const a = state.tabs.find((t) => t.active) || null;
    const id = a ? a.id : null;
    if (!haveActive || id !== lastActiveId) {
      haveActive = true;
      lastActiveId = id;
      tabFields.forEach((clear) => clear(a));
    }
    subs.forEach((fn) => fn(state, changed));
  }
  const savedTyped = (() => {
    const raw = saved("typed", {}), out = Object.create(null);
    if (raw && typeof raw === "object" && !Array.isArray(raw)) Object.keys(raw).forEach((k) => { if (Number.isInteger(raw[k]) && raw[k] > 0) out[k] = raw[k]; });
    return out;
  })();
  const savedCollapsed = (() => { const raw = saved("collapsed", []); return Array.isArray(raw) ? raw.filter((x) => typeof x === "string") : []; })();

  const ui = {
    workspace: null, lastActiveId: null, lastActiveWs: null, lastActiveByWs: {}, known: new Set(), pendingWs: null, localWs: [],
    panel: saved("panel", null), panelW: saved("panelW", 300),
    collapsed: new Set(savedCollapsed), typed: savedTyped, suggestDismissed: saved("suggestDismissed", false), settingsCat: "geral", startGroup: null,
  };

  let state = emptyState(), hasState = false;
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
    const profile = { slug: "default", name: "Padrão", initials: "P", color: "#6f9fd8", isDefault: true, active: true };
    return { tabs: [], closedCount: 0, workspaces: [], groups: [], bookmarks: [], history: [], historyStats: { total: 0, days: [], sites: [] }, notes: [], reading: [], downloads: [], sessions: [], memory: { appMB: 0, liveTabs: 0, hibernatedTabs: 0 }, agent: { enabled: false, active: false }, permissionPrompt: null, permissions: [], blocker: { mode: "off", ready: false }, webPanels: [], webPanel: null, panelUnread: {}, tile: null, tileLayouts: [], profile, profiles: [U.clone(profile)], settings: U.clone(DEFAULT_SETTINGS) };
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
    const s = Object.assign(emptyState(), raw);
    s.settings = U.clone(U.deepMerge(DEFAULT_SETTINGS, raw.settings || {}));
    s.tabs = filterClosing(s.tabs);
    state = s;
    hasState = true;
    reconcileWorkspace();
    emit(null);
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
        next.settings = U.clone(U.deepMerge(DEFAULT_SETTINGS, raw.settings || {}));
        changed.settings = true;
      } else {
        next[k] = raw[k];
        changed[k] = true;
      }
    }
    state = next;
    reconcileWorkspace();
    emit(changed);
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
    emit({ tabs: nextTabs, closedCount });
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
    if (activeIsPrivate()) return;
    const host = U.host(url);
    if (!host) return;
    ui.typed[host] = (ui.typed[host] || 0) + 1;
    const keys = Object.keys(ui.typed);
    if (keys.length > TYPED_MAX) keys.sort((a, b) => ui.typed[a] - ui.typed[b]).slice(0, keys.length - TYPED_MAX).forEach((k) => delete ui.typed[k]);
    persist("typed", ui.typed);
  }
  const typedCount = (url) => ui.typed[U.host(url)] || 0;

  T.store = {
    ui, PANEL_IDS, DEFAULT_SETTINGS, persist,
    get: () => state,
    settings: () => state.settings,
    subscribe: (fn) => { subs.add(fn); },
    setState, patchState, optimisticClose, updateSettings, setUi, toggleCollapsed, bumpTyped, typedCount,
    writeStorage, removeStorage, activeIsPrivate, registerTabField,
    allWorkspaces, defaultWs, tabWs, activeTab, wsTabs, groupInfo,
  };
})((window.T = window.T || {}));
