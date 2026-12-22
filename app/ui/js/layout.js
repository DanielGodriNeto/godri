(function (T) {
  "use strict";
  let el = null, holds = 0, last = "", lastPanel = "", lastOverlay = "", raf = 0;
  const popups = new Set();

  function rect() {
    const r = el.getBoundingClientRect();
    return { x: Math.round(r.left), y: Math.round(r.top), width: Math.round(r.width), height: Math.round(r.height) };
  }

  const panelHost = () => document.querySelector("#panel .wp-host");

  /* The web panel body, or all zeros when none is open (the core then hides its view). */
  function panelRect() {
    const host = panelHost();
    if (!host) return { x: 0, y: 0, width: 0, height: 0 };
    const r = host.getBoundingClientRect();
    return { x: Math.round(r.left), y: Math.round(r.top), width: Math.round(r.width), height: Math.round(r.height) };
  }

  function syncPanel() {
    const r = panelRect();
    const key = [r.x, r.y, r.width, r.height].join(",");
    if (key === lastPanel) return;
    lastPanel = key;
    T.ipc.send("panel_layout", r);
  }

  /* Rects of the open popups: the core raises this layer above the page, clipped to them. */
  function popupRects() {
    return [...popups].filter((n) => n.isConnected).map((n) => {
      const r = n.getBoundingClientRect();
      return [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)];
    });
  }

  /* A full overlay (dialog, palette) makes the core hide the page views; popups leave the page visible. */
  function syncOverlay() {
    const msg = { open: holds > 0, popups: popupRects() };
    const key = JSON.stringify(msg);
    if (key === lastOverlay) return;
    lastOverlay = key;
    T.ipc.send("overlay", msg);
  }

  function sync() {
    if (!el) return;
    syncOverlay();
    syncPanel();
    const r = rect();
    const key = [r.x, r.y, r.width, r.height].join(",");
    if (key === last) return;
    last = key;
    T.ipc.send("layout", r);
  }

  function schedule() {
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(sync);
  }

  function init(content) {
    el = content;
    focus.init();
    new ResizeObserver(schedule).observe(el);
    new ResizeObserver(schedule).observe(document.getElementById("panel"));
    window.addEventListener("resize", schedule);
    schedule();
  }

  function hold() {
    holds++;
    schedule();
    let done = false;
    return () => { if (!done) { done = true; holds--; schedule(); } };
  }

  /* A popup over the page: the page stays visible and only the popup rect shows above it. */
  function holdWhile(node) {
    const c = el.getBoundingClientRect(), r = node.getBoundingClientRect();
    const over = (b) => r.left < b.right && r.right > b.left && r.top < b.bottom && r.bottom > b.top;
    const host = panelHost();
    if (!(over(c) || (host && over(host.getBoundingClientRect())))) return () => {};
    popups.add(node);
    const watch = new ResizeObserver(schedule);
    watch.observe(node);
    schedule();
    return () => { watch.disconnect(); popups.delete(node); schedule(); };
  }

  /* Focus mode: "shown" or "hidden". Hidden parks every bar, tab strip and panel; a pointer on the
     top 4 px edge, focus in the chrome, or the focus-mode shortcut brings the interface back. */
  const focus = (() => {
    let state = "shown", edge = null, hideTimer = 0;
    const active = () => !!(T.store && T.store.settings && T.store.settings().focusMode === true);
    const chrome = "#toolbar, #tabbar, #stackbar, #panel, #rail, #vtabs, #statusbar, #findbar, #agentbar";
    function ensureEdge() {
      if (edge) return edge;
      edge = document.createElement("div");
      edge.id = "focus-edge";
      edge.setAttribute("aria-hidden", "true");
      edge.addEventListener("mouseenter", () => set("shown"));
      document.body.appendChild(edge);
      return edge;
    }
    function paint() {
      const app = document.getElementById("app");
      if (!app) return;
      const on = active();
      if (!on) state = "shown";
      const hidden = on && state === "hidden";
      app.classList.toggle("focus-mode", on);
      app.classList.toggle("focus-hidden", hidden);
      app.dataset.focus = state;
      if (on) ensureEdge();
      if (edge) edge.classList.toggle("on", hidden);
      schedule();
    }
    function set(next) {
      state = next === "hidden" ? "hidden" : "shown";
      clearTimeout(hideTimer);
      paint();
    }
    function hideSoon() {
      clearTimeout(hideTimer);
      hideTimer = setTimeout(() => {
        const a = document.activeElement;
        if (!active() || !a || !a.closest || a.closest(chrome) || document.querySelector(".menu, .sugg.on")) return;
        set("hidden");
      }, 400);
    }
    function toggle() {
      if (!active()) {
        if (T.store) T.store.updateSettings((s) => { s.focusMode = true; });
        set("hidden");
        return;
      }
      set(state === "hidden" ? "shown" : "hidden");
    }
    function init() {
      ensureEdge();
      document.addEventListener("focusin", (e) => {
        const t = e.target;
        if (active() && state === "hidden" && t && t.closest && t.closest(chrome)) set("shown");
      });
      document.documentElement.addEventListener("mouseleave", () => { if (active() && state === "shown") hideSoon(); });
    }
    return { state: () => state, set, show: () => set("shown"), hide: () => set("hidden"), toggle, sync: paint, init };
  })();

  T.layout = { init, sync: schedule, hold, holdWhile, focus };
})((window.T = window.T || {}));
