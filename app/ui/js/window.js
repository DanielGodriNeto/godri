(function (T) {
  "use strict";
  const { h } = T.dom;
  const EDGES = ["n", "s", "e", "w", "ne", "nw", "se", "sw"];
  const BAR_PARTS = ["tabbar", "tabs-wrap", "tabs-scroll", "tabs-spacer", "toolbar"];
  let maximized = false, toggle = null;

  const isTopTabs = () => document.getElementById("app").dataset.tabpos === "top";

  /* True when the pointer is on the bar background itself, not on a tab or a button. */
  function isEmptyBar(node) {
    const part = BAR_PARTS.find((p) => node.id === p || node.classList.contains(p));
    if (!part) return false;
    return part !== "toolbar" || !isTopTabs();
  }

  function onPointerDown(e) {
    if (e.button !== 0 || !isEmptyBar(e.target)) return;
    T.ipc.send("window_drag");
  }

  function onDoubleClick(e) {
    if (e.button === 0 && isEmptyBar(e.target)) T.ipc.send("window_toggle_maximize");
  }

  function ctlButton(name, label, icon, onClick) {
    return h("button", { class: "winbtn " + name, title: label, "aria-label": label, onClick }, T.icon(icon, 10));
  }

  function buildControls() {
    toggle = ctlButton("max", "Maximizar", "winMax", () => T.ipc.send("window_toggle_maximize"));
    return h("div", { id: "winctl" },
      ctlButton("min", "Minimizar", "winMin", () => T.ipc.send("window_minimize")),
      toggle,
      ctlButton("close", "Fechar", "winClose", () => T.ipc.send("window_close")));
  }

  function tabUnderEdge(edge, e) {
    const prev = edge.style.pointerEvents;
    edge.style.pointerEvents = "none";
    const hit = document.elementFromPoint(e.clientX, e.clientY);
    edge.style.pointerEvents = prev;
    return hit ? hit.closest("#tabbar .tab") : null;
  }

  function buildEdges() {
    return EDGES.map((dir) => {
      const edge = h("div", { class: "wedge " + dir });
      edge.addEventListener("pointerdown", (e) => {
        if (e.button === 0) T.ipc.send("window_resize", { direction: dir });
      });
      edge.addEventListener("mousedown", (e) => {
        if (e.button === 1) e.preventDefault();
      });
      edge.addEventListener("auxclick", (e) => {
        if (e.button !== 1) return;
        const tab = tabUnderEdge(edge, e);
        if (tab && tab.dataset.id) {
          e.preventDefault();
          T.actions.closeTab(Number(tab.dataset.id));
        }
      });
      return edge;
    });
  }

  /* Called by the core whenever the window size changes. */
  function onWindowState(state) {
    maximized = !!state.maximized;
    document.documentElement.dataset.maximized = String(maximized);
    if (!toggle) return;
    const label = maximized ? "Restaurar" : "Maximizar";
    toggle.title = label;
    toggle.setAttribute("aria-label", label);
    toggle.replaceChildren(T.icon(maximized ? "winRestore" : "winMax", 10));
  }

  function init() {
    if (T.ipc.isMock) return;
    document.body.append(buildControls(), ...buildEdges());
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("dblclick", onDoubleClick);
  }

  T.windowFrame = { init, onWindowState };
})((window.T = window.T || {}));
