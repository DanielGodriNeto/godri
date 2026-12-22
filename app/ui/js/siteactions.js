(function (T) {
  "use strict";
  const S = T.store, U = T.util;
  const { h } = T.dom;
  const send = (c, f) => T.ipc.send(c, f);

  /* What the core says about the active tab's site: {host, zoom, images, scripts, neverHibernate, scriptsSupported, boost}. */
  const site = () => S.get().site || null;
  const custom = (s) => !!s && (s.zoom != null || !s.images || !s.scripts || !!s.neverHibernate || !!s.boost);
  let lastPaintKey = null;

  function paint(btn, internal) {
    const s = site();
    const c = custom(s);
    const key = (internal || !s ? "0" : "1") + "|" + (s ? s.host : "") + "|" + (c ? "1" : "0");
    if (key === lastPaintKey) return;
    lastPaintKey = key;
    btn.style.display = internal || !s ? "none" : "";
    btn.classList.toggle("on", c);
    btn.title = s ? (c ? "Ações de " + s.host + " (com ajustes)" : "Ações de " + s.host) : "Ações deste site";
  }

  function menu(anchor) {
    const s = site(), t = S.activeTab();
    if (!s || !t || U.isInternal(t.url)) return T.toast.show("Esta página não tem ações por site.");
    const dz = T.store.settings().defaultZoom || 1;
    const pct = Math.round((t.zoom || 1) * 100);
    T.menus.showAt(anchor, [
      { header: s.host },
      { label: "Zoom do site: " + pct + "%" + (s.zoom != null ? " (lembrado)" : ""), icon: "zoom", disabled: true },
      { label: "Redefinir zoom (" + Math.round(dz * 100) + "%)", icon: "zoom", disabled: Math.abs((t.zoom || 1) - dz) < 0.005 && s.zoom == null, onClick: () => T.actions.setZoom(dz) },
      { sep: true },
      { label: s.boost ? "Boost deste site (ativo)…" : "Boost deste site…", icon: "sliders", onClick: () => openBoost() },
      { sep: true },
      { label: "Carregar imagens", checked: s.images, onClick: () => send("site_pref", { images: !s.images }) },
      { label: s.scriptsSupported || !s.scripts ? "Executar scripts" : "Executar scripts (só em abas Chromium)", checked: s.scripts, disabled: s.scripts && !s.scriptsSupported, onClick: () => send("site_pref", { scripts: !s.scripts }) },
      { label: "Nunca hibernar", checked: !!s.neverHibernate, onClick: () => send("site_pref", { never_hibernate: !s.neverHibernate }) },
      { sep: true },
      { label: "Picture-in-Picture do vídeo", icon: "external", onClick: () => send("picture_in_picture") },
      { label: "Instalar site como app", icon: "window", onClick: () => send("pwa_install") },
      { sep: true },
      { label: "Redefinir tudo neste site", icon: "undo", disabled: !custom(s), onClick: () => send("site_pref", { reset: true }) },
    ], "right");
  }

  /* ---- Boosts: per-site color, font, dark mode, zapped selectors and custom CSS ---- */

  let panel = null;
  let opening = false;
  let saveTimer = 0;

  function defaultBoost(host) {
    return { host, tint: null, font: null, dark: false, zapped: [], css: null };
  }

  function hexToHsl(hex) {
    const m = /^#?([0-9a-f]{6})$/i.exec(hex || "") || /^#?([0-9a-f]{3})$/i.exec(hex || "");
    if (!m) return { h: 210, s: 60, l: 50 };
    const raw = m[1].length === 3 ? m[1].split("").map((c) => c + c).join("") : m[1];
    const r = parseInt(raw.slice(0, 2), 16) / 255, g = parseInt(raw.slice(2, 4), 16) / 255, b = parseInt(raw.slice(4, 6), 16) / 255;
    const max = Math.max(r, g, b), min = Math.min(r, g, b), l = (max + min) / 2;
    let h = 0, s = 0;
    if (max !== min) {
      const d = max - min;
      s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
      if (max === r) h = ((g - b) / d + (g < b ? 6 : 0)) * 60;
      else if (max === g) h = ((b - r) / d + 2) * 60;
      else h = ((r - g) / d + 4) * 60;
    }
    return { h: Math.round(h), s: Math.round(s * 100), l: Math.round(l * 100) };
  }

  function hslToHex(tint) {
    const h = ((Number(tint && tint.h) || 0) % 360 + 360) % 360;
    const s = Math.max(0, Math.min(100, Number(tint && tint.s) || 0)) / 100;
    const l = Math.max(0, Math.min(100, Number(tint && tint.l) || 0)) / 100;
    const c = (1 - Math.abs(2 * l - 1)) * s, x = c * (1 - Math.abs((h / 60) % 2 - 1)), m = l - c / 2;
    let r = 0, g = 0, b = 0;
    if (h < 60) [r, g, b] = [c, x, 0]; else if (h < 120) [r, g, b] = [x, c, 0]; else if (h < 180) [r, g, b] = [0, c, x];
    else if (h < 240) [r, g, b] = [0, x, c]; else if (h < 300) [r, g, b] = [x, 0, c]; else [r, g, b] = [c, 0, x];
    const hex = (v) => Math.round((v + m) * 255).toString(16).padStart(2, "0");
    return "#" + hex(r) + hex(g) + hex(b);
  }

  function closePanel() {
    clearTimeout(saveTimer);
    opening = false;
    if (!panel) return;
    const p = panel;
    panel = null;
    p.root.remove();
    p.back.remove();
    p.release();
  }

  function setMsg(p, text, error) {
    p.msg.textContent = text || "";
    p.msg.classList.toggle("err", !!error);
  }

  function collect(p) {
    const tint = p.tintOn.checked ? hexToHsl(p.tintColor.value) : null;
    const css = p.css.value.trim() ? p.css.value : null;
    return {
      host: p.host,
      tint,
      font: p.font.value.trim() || null,
      dark: p.dark.checked,
      zapped: p.boost.zapped.slice(),
      css,
    };
  }

  function queueSave(p, immediate) {
    clearTimeout(saveTimer);
    const fire = () => {
      if (panel !== p) return;
      send("boost_set", { boost: collect(p) });
    };
    if (immediate) fire();
    else saveTimer = setTimeout(fire, 140);
  }

  function syncZapped(p) {
    const zapped = p.boost.zapped || [];
    p.zapped.replaceChildren();
    if (!zapped.length) {
      p.zapped.appendChild(h("span", { class: "boost-empty" }, "Nenhum elemento escondido."));
      return;
    }
    zapped.forEach((sel) => {
      const btn = h("button", { type: "button", title: "Remover este seletor", "aria-label": "Remover " + sel, onClick: () => {
        p.boost.zapped = (p.boost.zapped || []).filter((x) => x !== sel);
        syncZapped(p);
        queueSave(p, true);
      } }, "×");
      p.zapped.appendChild(h("span", { class: "boost-chip" }, h("code", null, sel), btn));
    });
  }

  function syncAll(p) {
    const tint = p.boost.tint;
    p.tintOn.checked = !!tint;
    p.tintColor.disabled = !tint;
    p.tintColor.value = hslToHex(tint || { h: 210, s: 60, l: 50 });
    p.font.value = p.boost.font || "";
    p.dark.checked = !!p.boost.dark;
    p.css.value = p.boost.css || "";
    syncZapped(p);
  }

  function mountPanel(host, boost, supported) {
    const p = { host, boost: boost || defaultBoost(host), supported: !!supported, resetPending: false };
    const release = T.layout.hold();
    const back = h("div", { class: "backdrop dim", onPointerDown: (e) => { if (e.target === back) closePanel(); } });
    const msg = h("div", { class: "boost-msg", role: "status", "aria-live": "polite" });
    const tintOn = h("input", { type: "checkbox", checked: !!p.boost.tint, "aria-label": "Matiz de cor", onChange: () => {
      p.tintColor.disabled = !tintOn.checked;
      queueSave(p, true);
    } });
    const tintColor = h("input", { type: "color", value: hslToHex(p.boost.tint || { h: 210, s: 60, l: 50 }), disabled: !p.boost.tint, "aria-label": "Cor do matiz", onInput: () => queueSave(p, false) });
    const font = h("input", { class: "field boost-font", type: "text", value: p.boost.font || "", placeholder: "Ex.: Inter, Segoe UI", spellcheck: false, onInput: () => queueSave(p, false) });
    const dark = h("input", { type: "checkbox", checked: !!p.boost.dark, "aria-label": "Modo escuro", onChange: () => queueSave(p, true) });
    const zapped = h("div", { class: "boost-zapped" });
    const zap = h("button", { type: "button", class: "btn sm boost-zap", disabled: !p.supported,
      title: p.supported ? "Clique e depois escolha um elemento na página" : "O modo zap só funciona em abas Chromium na v1",
      onClick: () => { setMsg(p, "Escolha um elemento na página (Esc cancela).", false); send("boost_zap_start"); } }, "Escolher elemento (zap)");
    const css = h("textarea", { class: "field boost-css", rows: 6, placeholder: "Ex.: .banner { display: none; }", spellcheck: false, onInput: () => queueSave(p, false) });
    const remove = h("button", { type: "button", class: "btn danger boost-remove", onClick: () => {
      p.resetPending = true;
      p.boost.zapped = [];
      send("boost_set", { boost: defaultBoost(p.host) });
    } }, "Remover Boost");
    const closeBtn = h("button", { type: "button", class: "btn ghost boost-close", onClick: closePanel }, "Fechar");
    const root = h("div", { class: "dlg boost-panel", role: "dialog", "aria-modal": "true", "aria-label": "Boost de " + host, onKeyDown: (e) => { if (e.key === "Escape") closePanel(); } },
      h("h3", null, "Boost de " + host),
      p.supported ? null : h("p", { class: "boost-warn" }, "Servo: o Boost é salvo, mas só é aplicado em abas Chromium na v1."),
      h("div", { class: "boost-row" }, tintOn, h("span", null, "Matiz de cor"), tintColor),
      h("label", null, "Fonte", font),
      h("div", { class: "boost-row" }, dark, h("span", null, "Modo escuro automático")),
      h("div", { class: "boost-zapped-wrap" }, h("div", { class: "boost-label" }, "Elementos escondidos"), zapped, zap),
      h("label", null, "CSS próprio (até 16 KiB; sem @import, url() ou scripts)", css),
      msg,
      h("div", { class: "acts" }, remove, closeBtn));
    Object.assign(p, { release, back, root, msg, tintOn, tintColor, font, dark, zapped, css });
    document.getElementById("overlay-root").append(back, root);
    syncAll(p);
    panel = p;
    root.querySelector("button, input, textarea").focus();
  }

  function openBoost() {
    const s = site(), t = S.activeTab();
    if (!s || !t || U.isInternal(t.url)) return T.toast.show("Esta página não tem ações por site.");
    if (panel) return;
    opening = true;
    send("boost_get");
  }

  function onReply(r) {
    if (!r) return;
    if (r.status === "error") {
      if (opening) { opening = false; T.toast.show(r.message || "Não foi possível abrir o Boost."); return; }
      if (panel) setMsg(panel, r.message || "Não foi possível salvar o Boost.", true);
      return;
    }
    if (opening) {
      opening = false;
      if (r.boost) mountPanel(r.host || r.boost.host || "", r.boost, !!r.supported);
      return;
    }
    if (!panel) return;
    if (r.host && panel.host && r.host !== panel.host) return;
    if (r.supported != null) panel.supported = !!r.supported;
    if (r.boost) {
      panel.boost = Object.assign({ host: panel.host, tint: null, font: null, dark: false, zapped: [], css: null }, r.boost);
      if (panel.resetPending) { panel.resetPending = false; syncAll(panel); } else syncZapped(panel);
    }
    if (r.message) setMsg(panel, r.message, false);
    else if (panel.msg.classList.contains("err")) setMsg(panel, "", false);
  }

  T.boost = { open: openBoost, onReply, close: closePanel, isOpen: () => !!panel };
  T.siteActions = { paint, menu };
})((window.T = window.T || {}));
