/* UI configuration that used to live in the old browser storage. It is stored in the profile's
   settings.json under settings.uiState (versioned schema) and read/written via IPC. */
(function (T) {
  "use strict";
  const VERSION = 1;
  const DEFAULTS = {
    panel: null,
    panelW: 300,
    collapsed: [],
    typed: {},
    suggestDismissed: false,
    startBg: null,
    themes: [],
    activeTheme: null,
    reader: { size: 3, serif: true },
    paletteRecent: [],
    mods: { enabled: [], custom: [] },
  };
  const KEYS = Object.keys(DEFAULTS);
  const BAD = new Set(["__proto__", "constructor", "prototype"]);
  const isObj = (v) => v !== null && typeof v === "object" && !Array.isArray(v);
  const strings = (v, maxItems, maxLen) => {
    const out = [];
    if (!Array.isArray(v)) return out;
    for (const x of v) {
      if (out.length >= maxItems) break;
      if (typeof x === "string" && x.length <= maxLen && !out.includes(x)) out.push(x);
    }
    return out;
  };

  function sanitize(raw) {
    const o = isObj(raw) ? raw : {};
    const typed = Object.create(null);
    if (isObj(o.typed)) {
      for (const k of Object.keys(o.typed)) {
        if (Object.keys(typed).length >= 200) break;
        if (!k || k.length > 253) continue;
        const n = o.typed[k];
        if (Number.isInteger(n) && n > 0) typed[k] = n;
      }
    }
    const reader = isObj(o.reader)
      ? {
          size: Number.isInteger(o.reader.size) ? Math.min(4, Math.max(0, o.reader.size)) : 3,
          serif: typeof o.reader.serif === "boolean" ? o.reader.serif : true,
        }
      : { size: 3, serif: true };
    const mods = isObj(o.mods) ? o.mods : {};
    return {
      version: VERSION,
      panel: typeof o.panel === "string" && o.panel ? o.panel.slice(0, 64) : null,
      panelW: typeof o.panelW === "number" && Number.isFinite(o.panelW) ? Math.min(1200, Math.max(120, o.panelW)) : 300,
      collapsed: strings(o.collapsed, 64, 64),
      typed,
      suggestDismissed: o.suggestDismissed === true,
      startBg: typeof o.startBg === "string" && o.startBg.startsWith("data:image/") && o.startBg.length <= 4000000 ? o.startBg : null,
      themes: Array.isArray(o.themes) ? o.themes.filter((t) => isObj(t) && typeof t.name === "string" && isObj(t.tokens)).slice(0, 100) : [],
      activeTheme: typeof o.activeTheme === "string" && o.activeTheme ? o.activeTheme.slice(0, 40) : null,
      reader,
      paletteRecent: strings(o.paletteRecent, 20, 200),
      mods: {
        enabled: strings(mods.enabled, 100, 48),
        custom: Array.isArray(mods.custom) ? mods.custom.filter(isObj).slice(0, 100) : [],
      },
    };
  }

  let data = sanitize({});
  const subs = new Set();
  const all = () => JSON.parse(JSON.stringify(data));

  function hydrate(raw) {
    data = sanitize(raw);
    subs.forEach((fn) => fn(data));
    return all();
  }

  function set(key, value) {
    if (!KEYS.includes(key)) return false;
    data = sanitize(Object.assign({}, data, { [key]: value }));
    if (T.ipc && typeof T.ipc.send === "function") T.ipc.send("ui_state_set", { key, value: data[key] });
    subs.forEach((fn) => fn(data));
    return true;
  }

  T.uiState = {
    VERSION,
    KEYS,
    sanitize,
    all,
    get: (key, fallback) => (key in data ? data[key] : fallback),
    set,
    hydrate,
    replace: hydrate,
    subscribe: (fn) => { subs.add(fn); },
    defaults: () => sanitize({}),
  };
})((window.T = window.T || {}));
