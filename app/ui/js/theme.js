(function (T) {
  "use strict";
  const mq = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;
  let themeTimer = 0;

  /* Follows the light/dark schedule by waking at the next transition (or at midnight to
     refresh sun times), never by polling every minute. */
  function scheduleTheme(s) {
    clearTimeout(themeTimer);
    themeTimer = 0;
    const sch = s && s.themeSchedule;
    if (!sch || !sch.enabled) return;
    const now = new Date();
    const [light, dark] = scheduleMinutes(sch, now);
    if (light == null || dark == null || light === dark) return;
    const cur = now.getHours() * 3600000 + now.getMinutes() * 60000 + now.getSeconds() * 1000 + now.getMilliseconds();
    let wait = Infinity;
    for (const m of [light, dark]) {
      const target = Math.round(m) * 60000;
      let delta = ((target - cur) % 86400000 + 86400000) % 86400000;
      if (delta <= 0) delta += 86400000;
      wait = Math.min(wait, delta);
    }
    if (sch.mode === "sun") {
      const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 0, 0, 0, 5);
      wait = Math.min(wait, midnight - now);
    }
    themeTimer = setTimeout(() => { themeTimer = 0; apply(T.store.settings()); }, Math.max(1000, Math.ceil(wait) + 50));
  }

  function inkFor(hex) {
    const m = /^#?([0-9a-f]{6})$/i.exec(hex || "");
    if (!m) return "#1a120c";
    const n = parseInt(m[1], 16);
    const lin = (c) => { c /= 255; return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4); };
    const L = 0.2126 * lin(n >> 16) + 0.7152 * lin((n >> 8) & 255) + 0.0722 * lin(n & 255);
    return L > 0.32 ? "#1a120c" : "#fbf6ee";
  }

  const toMinutes = (hhmm) => {
    const m = /^(\d{1,2}):(\d{2})$/.exec(hhmm || "");
    return m ? Number(m[1]) * 60 + Number(m[2]) : null;
  };

  const wrapDay = (m) => ((Math.round(m) % 1440) + 1440) % 1440;

  /* Sunrise and sunset of `date` at (lat, lon), as minutes after local midnight (the machine's time zone).
     NOAA's general solar calculation: within a few minutes, up to about ten at high latitudes in winter. null when the sun does not rise or set that day. */
  function sunTimes(lat, lon, date) {
    if (!Number.isFinite(lat) || !Number.isFinite(lon) || Math.abs(lat) > 90 || Math.abs(lon) > 180) return null;
    const rad = Math.PI / 180;
    const day = Math.round((Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) - Date.UTC(date.getFullYear(), 0, 0)) / 864e5);
    const g = (2 * Math.PI / 365) * (day - 1);
    const eqt = 229.18 * (0.000075 + 0.001868 * Math.cos(g) - 0.032077 * Math.sin(g) - 0.014615 * Math.cos(2 * g) - 0.040849 * Math.sin(2 * g));
    const decl = 0.006918 - 0.399912 * Math.cos(g) + 0.070257 * Math.sin(g) - 0.006758 * Math.cos(2 * g) + 0.000907 * Math.sin(2 * g) - 0.002697 * Math.cos(3 * g) + 0.00148 * Math.sin(3 * g);
    const cosH = Math.cos(90.833 * rad) / (Math.cos(lat * rad) * Math.cos(decl)) - Math.tan(lat * rad) * Math.tan(decl);
    if (cosH > 1 || cosH < -1) return null;
    const ha = Math.acos(cosH) / rad;
    const offset = -date.getTimezoneOffset();
    return { rise: wrapDay(720 - 4 * (lon + ha) - eqt + offset), set: wrapDay(720 - 4 * (lon - ha) - eqt + offset) };
  }

  /* [light, dark] in minutes: the sun's times when the schedule follows the sun and the place is known, else the fixed times. */
  function scheduleMinutes(sch, now) {
    if (sch.mode === "sun" && sch.place) {
      const sun = sunTimes(Number(sch.place.lat), Number(sch.place.lon), now);
      if (sun) return [sun.rise, sun.set];
    }
    return [toMinutes(sch.light), toMinutes(sch.dark)];
  }

  /* Dark from `dark` until `light` (the window may cross midnight). null when the schedule is off or invalid. */
  function scheduledDark(sch, now) {
    if (!sch || !sch.enabled) return null;
    const [light, dark] = scheduleMinutes(sch, now);
    if (light == null || dark == null || light === dark) return null;
    const m = now.getHours() * 60 + now.getMinutes();
    return light < dark ? m >= dark || m < light : m >= dark && m < light;
  }

  function isDark(s, now) {
    const scheduled = scheduledDark(s.themeSchedule, now);
    if (scheduled != null) return scheduled;
    return s.theme === "system" ? !mq || mq.matches : s.theme !== "light";
  }

  const KOI_ACCENT = "#ef7d42", WARM_ACCENT = "#e8743b", VIVALDI_ACCENT = "#4d7cfe";

  function styleOf(s) {
    return s && s.themeStyle === "warm" ? "warm" : s && s.themeStyle === "vivaldi" ? "vivaldi" : "koi";
  }

  /* The old default orange follows the Vivaldi style; any other chosen accent is kept. */
  function accentFor(s) {
    const style = styleOf(s);
    const accent = s && s.accent;
    if (style === "vivaldi") return !accent || accent === WARM_ACCENT ? VIVALDI_ACCENT : accent;
    if (style === "warm") return accent || WARM_ACCENT;
    return accent || KOI_ACCENT;
  }

  function iconSrc(s) {
    const pick = s && s.appIcon;
    if (pick === "koi-night") return "assets/icon-koi-night.svg";
    if (pick === "custom" && s && typeof s.customAppIcon === "string" && s.customAppIcon.startsWith("data:image/")) {
      return s.customAppIcon;
    }
    return "assets/icon-koi-day.svg";
  }

  function applyIcon(s) {
    const src = iconSrc(s);
    const link = document.querySelector('link[rel="icon"]');
    if (link && link.getAttribute("href") !== src) link.setAttribute("href", src);
    document.querySelectorAll(".app-icon-img").forEach((img) => {
      if (img.getAttribute("src") !== src) img.setAttribute("src", src);
    });
  }

  let lastApplyKey = null;

  function apply(s) {
    scheduleTheme(s);
    const dark = isDark(s, new Date());
    const accent = accentFor(s);
    const style = styleOf(s);
    const density = s.density === "compact" ? "compact" : "comfortable";
    const zoom = String(s.uiZoom || 1);
    const tabpos = ["top", "bottom", "left", "right"].includes(s.tabPosition) ? s.tabPosition : "top";
    const panelside = s.panelSide === "right" ? "right" : "left";
    const noStatus = !s.showStatusBar;
    const autohide = s.autoHideUi === true;
    const focusMode = s.focusMode === true;
    const iconKey = `${(s && s.appIcon) || ""}|${(s && s.customAppIcon) || ""}`;
    const key = [dark, style, density, accent, zoom, tabpos, panelside, noStatus, autohide, focusMode, iconKey].join("|");
    if (key === lastApplyKey) return;
    lastApplyKey = key;
    const root = document.documentElement;
    root.dataset.theme = dark ? "dark" : "light";
    root.dataset.style = style;
    root.dataset.density = density;
    root.style.setProperty("--accent", accent);
    root.style.setProperty("--accent-ink", inkFor(accent));
    root.style.setProperty("--ui-zoom", zoom);
    const app = document.getElementById("app");
    app.dataset.tabpos = tabpos;
    app.dataset.panelside = panelside;
    app.classList.toggle("no-status", noStatus);
    app.classList.toggle("autohide", autohide);
    if (T.layout && T.layout.focus) T.layout.focus.sync();
    applyIcon(s);
  }

  function watchSystem() {
    if (mq) mq.addEventListener("change", () => apply(T.store.settings()));
  }

  T.theme = { apply, applyIcon, iconSrc, watchSystem, inkFor, scheduledDark, sunTimes };
})((window.T = window.T || {}));
