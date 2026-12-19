(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store, U = T.util;
  const el = {};
  let dragging = false, pending = 0, clockTimer = 0;

  const tipOf = (name, id) => T.actions.tip(name, id);
  const iconBtn = (title, icon, onClick) => h("button", { class: "ibtn", title, "aria-label": title, onClick }, T.icon(icon, 16));

  function captureMenu(e) {
    T.menus.showAt(e.currentTarget, [
      { label: "Capturar a página visível", icon: "camera", onClick: () => T.capture.page() },
      { label: "Capturar uma área", icon: "camera", onClick: () => T.capture.area() },
      { label: "Capturar a página inteira", icon: "camera", onClick: () => T.capture.full() },
    ], "right");
  }

  function tilingMenu(e) {
    T.menus.showAt(e.currentTarget, [
      { label: "Organizar abas lado a lado", icon: "layout", onClick: () => T.tiling.arrange() },
      { label: "Separar abas lado a lado", icon: "layout", onClick: () => T.tiling.untile() },
      { label: "Salvar este layout…", icon: "layout", onClick: () => T.tiling.saveLayout() },
    ], "right");
  }

  function buildZoom() {
    el.zoom = h("input", { type: "range", min: 25, max: 300, step: 5, value: 100, "aria-label": "Zoom da página" });
    el.pct = h("span", { class: "pct num" }, "100%");
    el.reset = h("button", { class: "btn ghost", title: tipOf("Voltar ao zoom padrão", "zoom-reset"), onClick: () => T.actions.setZoom(S.settings().defaultZoom || 1) }, "Redefinir");
    el.zoomBox = h("div", { class: "st-zoom" }, el.reset, el.zoom, el.pct);
  }

  function build() {
    const bar = document.getElementById("statusbar");
    el.toast = h("div", { class: "toast", id: "toast", role: "status", "aria-live": "polite" });
    el.info = h("div", { class: "st-info" });
    el.progress = h("div", { class: "st-progress", "aria-hidden": "true" });
    buildZoom();
    el.mem = h("button", { class: "mem-pill num", title: "Abrir painel de memória", onClick: () => T.actions.togglePanel("memory") });
    el.page = iconBtn("Ações da página", "sliders", (e) => T.siteActions.menu(e.currentTarget));
    el.clock = h("span", { class: "clock num", title: "Hora local" });
    mount(bar, el.toast, el.progress,
      iconBtn(tipOf("Configurações", "settings"), "sliders", () => T.actions.run("settings")),
      iconBtn("Mostrar ou esconder a barra lateral", "panel", () => T.actions.run("toggle-panel")),
      el.info,
      h("div", { class: "st-right" }, el.mem, iconBtn(tipOf("Captura de tela", "capture-page"), "camera", captureMenu),
        iconBtn("Lado a lado", "layout", tilingMenu), el.page, el.zoomBox, el.clock));
    wire();
    tick();
    scheduleClock();
    document.addEventListener("visibilitychange", () => { if (!document.hidden) { tick(); scheduleClock(); } });
  }

  /* Wakes only on the next minute boundary while the clock is on screen. */
  function scheduleClock() {
    clearTimeout(clockTimer);
    clockTimer = 0;
    if (document.hidden || !el.clock || !el.clock.isConnected) return;
    clockTimer = setTimeout(() => { tick(); scheduleClock(); }, 60000 - (Date.now() % 60000) + 5);
  }

  function wire() {
    el.zoom.addEventListener("pointerdown", () => { dragging = true; });
    window.addEventListener("pointerup", () => { dragging = false; });
    el.zoom.addEventListener("input", () => {
      paintZoom(Number(el.zoom.value) / 100);
      cancelAnimationFrame(pending);
      pending = requestAnimationFrame(() => T.actions.setZoom(Number(el.zoom.value) / 100));
    });
  }

  function paintZoom(z) {
    el.zoom.value = Math.round(z * 100);
    el.zoom.style.setProperty("--p", ((U.clamp(z * 100, 25, 300) - 25) / 275) * 100 + "%");
    el.pct.textContent = Math.round(z * 100) + "%";
    el.reset.style.visibility = Math.abs(z - (S.settings().defaultZoom || 1)) > 0.005 ? "visible" : "hidden";
  }

  function tick() {
    el.clock.textContent = new Date().toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
  }

  /* Link under the pointer. The core must send hoverUrl on the active tab; until then nothing shows. */
  function hoverSpan(t) {
    const url = t && typeof t.hoverUrl === "string" ? t.hoverUrl : "";
    return h("span", { class: "st-hover" + (url ? " on" : ""), title: url }, url);
  }

  const prev = { zoomOff: null, zoomVal: null, loading: null, info: null, page: null, memShow: null, memText: null };

  function render() {
    const t = S.activeTab(), st = S.get(), m = st.memory;
    const internal = !t || t.engine === "internal";
    if (internal !== prev.zoomOff) { el.zoomBox.classList.toggle("off", internal); prev.zoomOff = internal; }
    const zVal = internal ? (S.settings().defaultZoom || 1) : (t.zoom || 1);
    if (!dragging && zVal !== prev.zoomVal) { paintZoom(zVal); prev.zoomVal = zVal; }
    const loading = !!(t && t.loading);
    if (loading !== prev.loading) { el.progress.classList.toggle("on", loading); prev.loading = loading; }
    const tech = !!S.settings().showTechDetails;
    const hoverUrl = t && typeof t.hoverUrl === "string" ? t.hoverUrl : "";
    const infoKey = [hoverUrl, tech ? 1 : 0, internal ? 1 : 0, t ? t.engine : ""].join("|");
    if (infoKey !== prev.info) {
      prev.info = infoKey;
      mount(el.info, hoverSpan(t), tech ? engineLabel(t, internal) : null);
    }
    const hidePage = internal || !st.site;
    if (hidePage !== prev.page) { el.page.style.display = hidePage ? "none" : ""; prev.page = hidePage; }
    if (tech !== prev.memShow) { el.mem.style.display = tech ? "" : "none"; prev.memShow = tech; }
    const memText = m.appMB + " MB" + (m.hibernatedTabs ? " · " + m.hibernatedTabs + (m.hibernatedTabs === 1 ? " hibernada" : " hibernadas") : "");
    if (memText !== prev.memText) { el.mem.textContent = memText; prev.memText = memText; }
  }

  window.godri = window.godri || {};
  window.godri.onHover = function (url) {
    const t = S.activeTab();
    const clean = typeof url === "string" ? url : "";
    if (t) t.hoverUrl = clean;
    const internal = !t || t.engine === "internal";
    const tech = !!S.settings().showTechDetails;
    const infoKey = [clean, tech ? 1 : 0, internal ? 1 : 0, t ? t.engine : ""].join("|");
    if (infoKey !== prev.info) {
      prev.info = infoKey;
      mount(el.info, hoverSpan({ hoverUrl: clean }), tech ? engineLabel(t, internal) : null);
    }
  };

  function engineLabel(t, internal) {
    const eng = internal ? "Interno" : t.engine === "servo" ? "Servo" : "Chromium";
    return h("span", { style: { display: "inline-flex", alignItems: "center", gap: ".375rem" } }, h("span", { class: "dot " + (internal ? "" : t.engine) }), h("span", { style: { color: "var(--text-2)" } }, eng));
  }

  T.statusbar = { build, render };
})((window.T = window.T || {}));
