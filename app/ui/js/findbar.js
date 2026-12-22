/* Find in page (Ctrl+F). A bar below the toolbar, outside the page rectangle, so the web view stays visible. */
(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store;
  const bar = () => document.getElementById("findbar");
  let input = null, label = null, openState = false, lastTab = null, count = null;
  let timer = 0;

  const canFind = (t) => !!t && (t.engine === "chromium" || t.engine === "servo") && !t.hibernated;

  function send(text, opts) {
    T.ipc.send("find", Object.assign({ text }, opts || {}));
  }

  function setLabel() {
    const t = S.activeTab();
    if (!openState) return;
    if (!canFind(t)) label.textContent = t && t.hibernated ? "Aba hibernada" : "Aba sem página";
    else if (!input.value) label.textContent = "";
    else if (count == null) label.textContent = "…";
    else label.textContent = count ? (count === 1 ? "1 resultado" : count + " resultados") : "Sem resultados";
    label.classList.toggle("none", !!input.value && count === 0 && canFind(t));
  }

  function run(backwards) {
    const t = S.activeTab();
    if (!canFind(t) || !input.value) { count = null; return setLabel(); }
    send(input.value, backwards ? { backwards: true } : {});
  }

  function build() {
    input = h("input", { class: "fb-input", spellcheck: false, autocomplete: "off", "aria-label": "Localizar na página", placeholder: "Localizar na página" });
    S.registerTabField(() => { input.value = ""; count = null; setLabel(); });
    label = h("span", { class: "fb-count", "aria-live": "polite" });
    input.addEventListener("input", () => { count = null; setLabel(); clearTimeout(timer); timer = setTimeout(() => run(false), 120); });
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") { e.preventDefault(); run(e.shiftKey); }
      else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); close(); }
    });
    const btn = (title, icon, cls, fn) => h("button", { class: "ibtn sm " + cls, title, "aria-label": title, onClick: fn }, T.icon(icon, 14));
    mount(bar(), h("div", { class: "fb-in" }, h("div", { class: "fb-row" }, T.icon("search", 14), input, label,
      btn("Anterior (Shift+Enter)", "chevD", "up", () => run(true)), btn("Próxima (Enter)", "chevD", "", () => run(false)), btn("Fechar (Esc)", "close", "", close))));
  }

  function open() {
    if (!input) build();
    const el = bar();
    el.classList.add("open");
    el.removeAttribute("inert");
    el.setAttribute("aria-hidden", "false");
    openState = true;
    input.focus();
    input.select();
    setLabel();
    if (input.value) run(false);
  }

  function close() {
    if (!openState) return false;
    const el = bar();
    openState = false;
    el.classList.remove("open");
    el.setAttribute("inert", "");
    el.setAttribute("aria-hidden", "true");
    if (canFind(S.activeTab())) send("", { clear: true });
    count = null;
    return true;
  }

  function onFind(r) {
    if (!openState || !r || typeof r.n !== "number") return;
    count = r.n;
    setLabel();
  }

  /* A different tab has its own page: search again there, or clear the stale count. */
  function onState() {
    const a = S.activeTab(), id = a ? a.id : null;
    if (id === lastTab) return setLabel();
    lastTab = id;
    count = null;
    if (openState) run(false);
    setLabel();
  }

  function render() { onState(); }

  T.findbar = { open, close, onFind, render, isOpen: () => openState };
})((window.T = window.T || {}));
