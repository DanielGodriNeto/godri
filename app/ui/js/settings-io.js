(function (T) {
  "use strict";
  const U = T.util;

  /* Import and export use an ALLOWLIST. Only display and behaviour options that cannot send the user
     elsewhere or weaken a protection are listed. Left out on purpose: search engines and their list,
     home page, HTTPS-only, ad blocker and its exceptions, clear-on-close, passwords, engine policy,
     favicons from the network, speed dial, download folder, city, location and the AI agent. A file
     pasted by the user must not be able to touch any of those. Each path has a type schema. */
  const bool = (v) => typeof v === "boolean";
  const oneOf = (...list) => (v) => list.includes(v);
  const range = (lo, hi) => (v) => typeof v === "number" && Number.isFinite(v) && v >= lo && v <= hi;
  const intRange = (lo, hi) => (v) => Number.isInteger(v) && v >= lo && v <= hi;
  const hex = (v) => typeof v === "string" && /^#[0-9a-f]{6}$/i.test(v);
  const clock = (v) => typeof v === "string" && /^([01]\d|2[0-3]):[0-5]\d$/.test(v);
  const GESTURE_ACTIONS = ["none", "back", "forward", "new-tab", "close-tab", "reload"];
  const GESTURE_KEYS = ["L", "R", "U", "D", "DR", "DL", "UL", "UR"];

  const SCHEMA = {
    theme: oneOf("dark", "light", "system"), themeStyle: oneOf("koi", "vivaldi", "warm"), accent: hex, density: oneOf("comfortable", "compact"),
    uiZoom: range(0.8, 1.5), defaultZoom: range(0.25, 5), tabPosition: oneOf("top", "bottom", "left", "right"), stackStyle: oneOf("flat", "two"),
    panelSide: oneOf("left", "right"), newTabAt: oneOf("end", "afterActive"), closeTabTo: oneOf("neighbor", "recent"), tabCycle: oneOf("recent", "order"),
    showStatusBar: bool, autoHideUi: bool, showTechDetails: bool, showHomeButton: bool, autoGroup: bool, restoreSession: bool, gestures: bool, rocker: bool,
    askDownloadLocation: bool, revealDownloads: bool,
    hibernateMinutes: intRange(0, 1440), memoryCeilingMb: intRange(0, 65536),
    pdfOrientation: oneOf("portrait", "landscape"), pdfMargins: oneOf("normal", "small", "none"), pdfPaper: oneOf("a4", "letter", "legal"), pdfBackgrounds: bool, pdfHeaderFooter: bool,
    "themeSchedule.enabled": bool, "themeSchedule.light": clock, "themeSchedule.dark": clock, "themeSchedule.mode": oneOf("fixed"),
    "startPage.columns": intRange(2, 8), "startPage.showSearch": bool, "startPage.showClock": bool, "startPage.showWeather": bool, "startPage.showStats": bool, "startPage.showBookmarks": bool, "startPage.showHistory": bool,
  };
  GESTURE_KEYS.forEach((k) => { SCHEMA["gestureMap." + k] = oneOf(...GESTURE_ACTIONS); });

  const getIn = (obj, path) => path.split(".").reduce((o, k) => (o !== null && typeof o === "object" ? o[k] : undefined), obj);
  function setIn(obj, path, v) {
    const keys = path.split(".");
    const last = keys.pop();
    keys.reduce((o, k) => (o[k] = o[k] || {}), obj)[last] = v;
  }

  /* Panels: known ids only, no repeats. */
  function panelList(v, ids) {
    if (!Array.isArray(v) || v.length > ids.length) return undefined;
    const out = v.filter((id, i) => typeof id === "string" && ids.includes(id) && v.indexOf(id) === i);
    return out.length === v.length ? out : undefined;
  }

  /* Shortcuts: only known action ids; a value is "" (unbound) or a short combination T.shortcuts.valid() accepts
     (at most two steps, so no huge or free-form text is stored). After the import every binding must still be
     unique, counting the defaults of actions the import does not touch and the defaults an action falls back to
     when its own value was dropped. The first of two clashing imports wins. */
  const SHORTCUT_STEP = /^(?:(?:Ctrl|Alt|Shift)\+)*\S{1,12}$/;
  const sane = (c) => c.length <= 40 && c.split(" ").length <= 2 && c.split(" ").every((s) => SHORTCUT_STEP.test(s)) && T.shortcuts.valid(c);
  const defaultKeys = (a) => [a.kbd].concat(a.alt || []).filter(Boolean);

  function clashes(out, id, actions) {
    const others = new Map();
    actions.forEach((a) => {
      if (a.id === id) return;
      const keys = Object.hasOwn(out, a.id) ? [out[a.id]].filter(Boolean) : defaultKeys(a);
      keys.forEach((k) => { if (!others.has(k)) others.set(k, a.id); });
    });
    return T.shortcuts.conflictOf(out[id], others) !== null;
  }

  function shortcutMap(v) {
    if (v === null || typeof v !== "object" || Array.isArray(v)) return undefined;
    const actions = T.actions.list();
    const ids = new Set(actions.map((a) => a.id));
    const out = {};
    Object.keys(v).forEach((id) => {
      const c = v[id];
      if (ids.has(id) && typeof c === "string" && (c === "" || sane(c))) out[id] = c;
    });
    for (let again = true; again;) {
      const loser = Object.keys(out).reverse().find((id) => out[id] !== "" && clashes(out, id, actions));
      again = loser !== undefined;
      if (again) delete out[loser];
    }
    return out;
  }
  /* The allowed, well-shaped part of `source`, as a new object. */
  function pick(source) {
    const out = {};
    Object.keys(SCHEMA).forEach((path) => {
      const v = getIn(source, path);
      if (v !== undefined && SCHEMA[path](v)) setIn(out, path, v);
    });
    const panels = panelList(source.panels, T.store.PANEL_IDS);
    if (panels) out.panels = panels;
    const keys = shortcutMap(source.shortcuts);
    if (keys) out.shortcuts = keys;
    if (isObject(source.uiState) && T.uiState) out.uiState = U.clone(T.uiState.sanitize(source.uiState));
    return out;
  }

  const isObject = (v) => v !== null && typeof v === "object" && !Array.isArray(v);

  /* The allowed settings as pretty JSON. */
  function exportText(settings) {
    return JSON.stringify(pick(U.clone(settings)), null, 2);
  }

  /* Reads pasted text. Returns { settings, count } with only allowed, well-shaped values, or { error }. */
  function parse(text) {
    let raw;
    try { raw = JSON.parse(text); } catch (e) { return { error: "O texto não é um JSON válido." }; }
    if (!isObject(raw)) return { error: "O JSON precisa ser um objeto de configurações." };
    const settings = pick(raw);
    const count = Object.keys(settings).length;
    return count ? { settings, count } : { error: "Nenhuma configuração permitida no texto." };
  }

  T.settingsIO = { exportText, parse, allowed: () => Object.keys(SCHEMA).concat(["panels", "shortcuts", "uiState"]) };
})((window.T = window.T || {}));
