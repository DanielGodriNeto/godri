(function (T) {
  "use strict";
  const { h } = T.dom;
  let open = null; // {root, menus:[], releases:[]}

  const root = () => document.getElementById("overlay-root");

  function itemEl(it, ctx) {
    if (it.sep) return h("div", { class: "m-sep" });
    if (it.header) return h("div", { class: "m-head" }, it.header);
    const lead = it.color ? h("span", { class: "dotc", style: { background: it.color } }) : it.checked != null ? h("span", { class: "chk" }, it.checked ? T.icon("check", 14) : null) : it.icon ? T.icon(it.icon, 16) : h("span", { class: "gut", "aria-hidden": "true" });
    const el = h("button", { class: "mi" + (it.danger ? " danger" : ""), disabled: !!it.disabled, role: "menuitem" },
      lead, h("span", { class: "lbl" }, it.label),
      it.kbd ? h("span", { class: "kbd" }, it.kbd) : null,
      it.sub ? T.icon("chevR", 14) : null);
    if (it.sub) el.dataset.sub = "1";
    el.addEventListener("pointerenter", () => { ctx.hot(el); ctx.sub(el, it); });
    el.addEventListener("click", (e) => {
      e.stopPropagation();
      if (it.sub) return ctx.sub(el, it);
      close();
      if (it.onClick) it.onClick();
    });
    return el;
  }

  function place(menu, x, y, anchorRight) {
    menu.style.left = "0px"; menu.style.top = "0px";
    const w = menu.offsetWidth, hgt = menu.offsetHeight;
    let left = x, top = y;
    if (left + w > innerWidth - 4) left = anchorRight != null ? anchorRight - w : Math.max(4, innerWidth - w - 4);
    if (top + hgt > innerHeight - 4) top = Math.max(4, innerHeight - hgt - 4);
    menu.style.left = left + "px"; menu.style.top = top + "px";
  }

  function build(items, x, y, level, anchorRight) {
    const menu = h("div", { class: "menu", role: "menu", tabindex: -1 });
    const ctx = {
      hot(el) { menu.querySelectorAll(".hot").forEach((n) => n.classList.remove("hot")); el.classList.add("hot"); },
      sub(el, it) {
        if (open.menus[level + 1] && open.owner[level] === el) return;
        while (open.menus.length > level + 1) removeLast();
        if (!it.sub) return;
        open.owner[level] = el;
        const r = el.getBoundingClientRect();
        build(it.sub, r.right + 2, r.top - 4, level + 1, r.left - 2);
      },
    };
    items.forEach((it) => menu.appendChild(itemEl(it, ctx)));
    root().appendChild(menu);
    place(menu, x, y, anchorRight);
    open.menus.push(menu);
    open.releases.push(T.layout.holdWhile(menu));
    return menu;
  }

  function removeLast() {
    open.menus.pop().remove();
    open.releases.pop()();
  }

  // onClose, when given, runs after the menu is closed by any means, a click on an entry included.
  function show(items, x, y, onClose) {
    close();
    open = { menus: [], releases: [], owner: [], onClose, back: h("div", { class: "backdrop", onPointerDown: close, onContextMenu: (e) => { e.preventDefault(); close(); } }) };
    root().appendChild(open.back);
    const menu = build(items, x, y, 0);
    menu.focus();
    menu.addEventListener("keydown", onKey);
  }

  function onKey(e) {
    if (!open) return;
    const last = open.menus[open.menus.length - 1];
    const els = Array.from(last.querySelectorAll(".mi:not([disabled])"));
    const i = els.findIndex((n) => n.classList.contains("hot"));
    const move = (d) => { const n = els[(i + d + els.length) % els.length]; if (n) { last.querySelectorAll(".hot").forEach((x) => x.classList.remove("hot")); n.classList.add("hot"); n.scrollIntoView({ block: "nearest" }); } };
    if (e.key === "ArrowDown") move(1);
    else if (e.key === "ArrowUp") move(-1);
    else if (e.key === "Enter" && i >= 0) els[i].click();
    else if (e.key === "ArrowRight" && i >= 0 && els[i].dataset.sub) enterSub(els[i]);
    else if (e.key === "ArrowLeft" && open.menus.length > 1) removeLast();
    else return;
    e.preventDefault(); e.stopPropagation();
  }

  // Opens the submenu of a row and puts the first entry under the keyboard cursor.
  function enterSub(el) {
    el.click();
    const sub = open.menus[open.menus.length - 1];
    const first = sub.querySelector(".mi:not([disabled])");
    if (first) first.classList.add("hot");
  }

  // Esc: closes the innermost submenu, or the whole menu when none is open. True when a menu was open.
  function closeLevel() {
    if (!open) return false;
    if (open.menus.length > 1) removeLast();
    else close();
    return true;
  }

  function close() {
    if (!open) return false;
    const o = open;
    open = null;
    o.menus.forEach((m) => m.remove());
    o.releases.forEach((r) => r());
    o.back.remove();
    if (o.onClose) o.onClose();
    return true;
  }

  function showAt(el, items, align) {
    const r = el.getBoundingClientRect();
    show(items, align === "right" ? r.right : r.left, r.bottom + 4);
    if (align === "right") { const m = open.menus[0]; m.style.left = Math.max(4, r.right - m.offsetWidth) + "px"; }
  }

  /* #106: per-engine capability table sent by the core (`state.capabilities.chromium|servo`).
     Internal tabs and a state without the table count as supported, so Chromium stays unchanged. */
  function capsOf(t) {
    const table = T.store && T.store.get().capabilities;
    return t && table && table[t.engine] ? table[t.engine] : null;
  }
  function can(t, cap) {
    const c = capsOf(t);
    return !c || c[cap] !== false;
  }
  /* Menu item for a capability: on an engine that lacks it, disabled with the short reason,
     the same way site_actions labels scripts ("só em abas Chromium"). */
  function capItem(t, cap, it) {
    return can(t, cap) ? it : Object.assign({}, it, { label: it.label + " (só em abas Chromium)", disabled: true });
  }
  /* The way out: the same tab reopened in Chromium (works for a background tab too). */
  function openInChromium(t) {
    return { label: "Abrir no Chromium", icon: "swap", onClick: () => T.actions.swapEngine(t.id) };
  }

  T.caps = { can, item: capItem, openInChromium };
  T.menus = { show, showAt, close, closeLevel, isOpen: () => !!open };
})((window.T = window.T || {}));
