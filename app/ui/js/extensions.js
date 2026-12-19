(function (T) {
  "use strict";
  const { h } = T.dom;
  const send = (c, f) => T.ipc.send(c, f);
  const COLORS = ["#4fa3a5", "#6f9fd8", "#8fb36a", "#d9a441", "#c9788a", "#ef7d42"];
  let list = [];
  let group = null;

  function colorOf(id) {
    let sum = 0;
    for (const ch of String(id)) sum = (sum * 31 + ch.charCodeAt(0)) >>> 0;
    return COLORS[sum % COLORS.length];
  }

  function anchor(btn) {
    const r = btn.getBoundingClientRect();
    return { x: Math.round(r.left), y: Math.round(r.top), width: Math.round(r.width), height: Math.round(r.height) };
  }

  function glyphFor(ext, name) {
    if (typeof ext.icon === "string" && /^data:image\//.test(ext.icon)) {
      return h("img", { class: "ext-img", src: ext.icon, alt: "", width: 16, height: 16, draggable: false });
    }
    return h("span", { class: "ext-letter", "aria-hidden": "true", style: { background: colorOf(ext.id) } }, name.trim().charAt(0).toUpperCase() || "?");
  }

  function iconFor(ext) {
    const name = String(ext.name || ext.id || "Extensao");
    const enabled = ext.enabled !== false;
    const hasPopup = typeof ext.popup === "string" && ext.popup.startsWith("chrome-extension://");
    let btn = null;
    btn = h("button", {
      class: "ibtn ext-btn" + (enabled ? "" : " off"),
      type: "button",
      title: name,
      "aria-label": name,
      disabled: !enabled || !hasPopup,
      onClick: () => {
        if (!enabled || !hasPopup) return;
        send("ext_popup", Object.assign({ id: ext.id }, anchor(btn)));
      },
    }, glyphFor(ext, name));
    return btn;
  }

  function render() {
    if (!group) return;
    group.replaceChildren(...list.map(iconFor));
  }

  function setList(next) {
    list = Array.isArray(next) ? next.filter((e) => e && typeof e.id === "string") : [];
    render();
  }

  function build() {
    const tb = document.getElementById("toolbar");
    if (!tb) return;
    group = h("div", { class: "ext-group", role: "group", "aria-label": "Extensoes" });
    tb.insertBefore(group, tb.querySelector(".omni") || null);
    render();
  }

  function init() {
    if (!window.godri) {
      setTimeout(init, 0);
      return;
    }
    build();
    const previous = window.godri.onExtensions;
    window.godri.onExtensions = (next) => {
      if (typeof previous === "function") previous(next);
      setList(next);
    };
    send("ext_list");
  }

  T.extensions = { setList, render, list: () => list.slice() };
  document.addEventListener("DOMContentLoaded", init);
})((window.T = window.T || {}));
