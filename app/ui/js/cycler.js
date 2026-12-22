/* Ctrl+Tab cycler: tabs in most-recently-used order, shown as a list while Ctrl is held. */
(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store, U = T.util;
  let mru = [], box = null, list = [], idx = 0, release = null;

  function track() {
    const a = S.activeTab();
    if (a && mru[0] !== a.id) mru = [a.id].concat(mru.filter((id) => id !== a.id));
  }

  function build() {
    const tabs = S.wsTabs();
    if (S.settings().tabCycle === "order") {
      const at = Math.max(0, tabs.findIndex((t) => t.active));
      return tabs.slice(at).concat(tabs.slice(0, at));
    }
    const byId = new Map(tabs.map((t) => [t.id, t]));
    const ordered = mru.filter((id) => byId.has(id)).map((id) => byId.get(id));
    return ordered.concat(tabs.filter((t) => !mru.includes(t.id)));
  }

  function row(t, i) {
    const sub = t.engine === "internal" ? "Godri" : U.host(t.url) + (t.hibernated ? " · hibernada" : "");
    const shot = T.thumbs.get(t);
    return h("div", { class: "cyc-i" + (i === idx ? " hot" : "") + (shot ? " has-shot" : ""), role: "option", "aria-selected": String(i === idx) },
      shot ? h("img", { class: "cyc-img", src: shot, alt: "" }) : null,
      T.favicon.make(t.url, t.title, 16, !!t.private), h("span", { class: "cyc-t ellipsis" }, t.title || t.url), h("span", { class: "cyc-s ellipsis" }, sub));
  }

  function paint() {
    mount(box, h("div", { class: "cyc-h" }, "Abas recentes"), list.map(row));
    const hot = box.querySelector(".hot");
    if (hot) hot.scrollIntoView({ block: "nearest" });
  }

  function open() {
    list = build();
    if (list.length < 2) return false;
    idx = 0;
    box = h("div", { class: "cyc", role: "listbox", "aria-label": "Alternar entre abas" });
    document.getElementById("overlay-root").appendChild(box);
    release = T.layout.hold();
    return true;
  }

  function step(dir) {
    if (!box && !open()) return;
    idx = (idx + dir + list.length) % list.length;
    paint();
  }

  function close() {
    if (!box) return false;
    box.remove();
    box = null;
    if (release) { release(); release = null; }
    return true;
  }

  function commit() {
    if (!box) return;
    const t = list[idx];
    close();
    if (t && !t.active) T.actions.selectTab(t.id);
  }

  function onKey(e) {
    if (e.key === "Tab" && e.ctrlKey && !e.altKey) { e.preventDefault(); e.stopImmediatePropagation(); step(e.shiftKey ? -1 : 1); return; }
    if (!box) return;
    if (e.key === "Escape") { e.preventDefault(); e.stopImmediatePropagation(); close(); }
    else if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); e.stopImmediatePropagation(); step(e.key === "ArrowDown" ? 1 : -1); }
  }

  function init() {
    S.subscribe(track);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("keyup", (e) => { if (e.key === "Control") commit(); }, true);
    window.addEventListener("blur", close);
  }

  T.cycler = { init, step, commit, close, isOpen: () => !!box };
})((window.T = window.T || {}));
