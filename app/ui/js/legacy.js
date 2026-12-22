/* One-time migration of the UI's old localStorage keys into settings.json.
   Reads/removes the old keys only after the core confirms the write. This is the
   only UI script allowed to touch localStorage. */
(function (T) {
  "use strict";
  const KEYS = [
    "tandem.panel",
    "tandem.panelW",
    "tandem.collapsed",
    "tandem.typed",
    "tandem.suggestDismissed",
    "godri.startBg",
    "godri.themes",
    "godri.themes.active",
    "godri.reader",
    "godri.paletteRecent",
    "tandem.mods.v1",
  ];
  const storage = () => { try { return window.localStorage; } catch (e) { return null; } };

  function collect() {
    const s = storage();
    const out = {};
    if (!s) return out;
    for (const k of KEYS) {
      try {
        const v = s.getItem(k);
        if (v !== null) out[k] = v;
      } catch (e) { /* storage unavailable */ }
    }
    return out;
  }

  /* Called by main.js from onSettingsLegacy({ok:true}) only. */
  function clear() {
    const s = storage();
    if (!s) return;
    for (const k of KEYS) {
      try { s.removeItem(k); } catch (e) { /* storage unavailable */ }
    }
  }

  function migrate() {
    const data = collect();
    if (!Object.keys(data).length) return false;
    T.ipc.send("settings_import_legacy", { data });
    return true;
  }

  T.legacy = { KEYS, collect, clear, migrate };
})((window.T = window.T || {}));
