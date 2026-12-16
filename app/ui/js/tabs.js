(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store, U = T.util;
  const send = (c, f) => T.ipc.send(c, f);
  let drag = null;
  let lastActive = null;
  /* Tab motion timing and easing come from tokens.css, read when an animation starts. */
  const tokenNum = (name) => parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name)) || 0;
  const tokenText = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  const growMs = () => tokenNum("--dur-slow");
  let known = new Set();
  const entering = new Map(); // id -> start time of the grow animation
  const closing = new Map(); // id -> start time of the shrink animation

  const isVertical = () => /^(left|right)$/.test(S.settings().tabPosition);
  const twoLevel = () => S.settings().stackStyle === "two";
  const openStacks = new Set(); /* accordion: stacks the user opened by hand */
  const lastInStack = new Map(); /* stack name -> last active tab id */

  /* ---------- tab element ---------- */
  function favFor(t) {
    if (t.loading) return h("span", { class: "fav load" }, h("span", { class: "spinner" }));
    return T.favicon.make(t.url, t.title, 16);
  }

  /* Sound indicator; a click mutes or unmutes the tab. */
  function soundButton(t) {
    if (!t.audible && !t.muted) return null;
    const label = t.muted ? "Reativar o som da aba" : "Silenciar aba";
    return h("button", { class: "snd" + (t.muted ? " off" : ""), tabindex: -1, title: label, "aria-label": label, onClick: (e) => { e.stopPropagation(); send("mute", { id: t.id, muted: !t.muted }); } }, T.icon(t.muted ? "muted" : "sound", 12));
  }

  function tabEl(t, vertical) {
    const cls = ["tab", t.engine, t.active && "active", t.pinned && "pinned", t.hibernated && "hib", t.agent && "agent", t.agentWaiting && "waiting", t.tiled && "tiled", T.tiling.isPicked(t.id) && "picked"].filter(Boolean).join(" ");
    const state = t.hibernated ? " (hibernada)" : "";
    const el = h("div", { class: cls, draggable: true, role: "tab", tabindex: -1, "aria-selected": String(!!t.active), "aria-label": (t.title || t.url) + state, dataset: { id: t.id } },
      favFor(t),
      h("span", { class: "tt" }, t.title || t.url),
      soundButton(t),
      t.agent ? h("span", { class: "ai-badge", title: t.agentWaiting ? "IA aguardando você" : "Aba da IA" }, "IA") : null,
      h("button", { class: "x", tabindex: -1, title: "Fechar aba (Ctrl+W)", "aria-label": "Fechar aba", onClick: (e) => { e.stopPropagation(); T.actions.closeTab(t.id); } }, T.icon("close", 12)));
    wireTab(el, t, vertical);
    return el;
  }

  function wireTab(el, t, vertical) {
    el.addEventListener("click", (e) => { if (e.ctrlKey && !t.agent && t.engine !== "internal") T.tiling.toggle(t.id); else T.actions.selectTab(t.id); });
    el.addEventListener("keydown", (e) => onTabKey(e, el, t));
    el.addEventListener("mousedown", (e) => { if (e.button === 1) e.preventDefault(); });
    el.addEventListener("auxclick", (e) => { if (e.button === 1) { e.preventDefault(); T.actions.closeTab(t.id); } });
    el.addEventListener("contextmenu", (e) => { e.preventDefault(); tabMenu(t, e.clientX, e.clientY); });
    el.addEventListener("dragstart", (e) => { drag = { id: t.id }; e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", String(t.id)); requestAnimationFrame(() => el.classList.add("dragging")); });
    el.addEventListener("dragend", () => { drag = null; clearMarks(); el.classList.remove("dragging"); });
    el.addEventListener("dragover", (e) => {
      if (!drag || drag.id === t.id) return;
      e.preventDefault();
      const r = el.getBoundingClientRect();
      const along = vertical && !t.pinned ? (e.clientY - r.top) / r.height : (e.clientX - r.left) / r.width;
      clearMarks();
      if (canStack(t) && along > 0.3 && along < 0.7) el.classList.add("drop-stack");
      else el.classList.add(along > 0.5 ? "drop-after" : "drop-before");
    });
    el.addEventListener("dragleave", () => el.classList.remove("drop-before", "drop-after", "drop-stack"));
    el.addEventListener("drop", (e) => {
      if (!drag) return;
      e.preventDefault();
      if (el.classList.contains("drop-stack")) makeStack(t);
      else dropOnTab(t, el.classList.contains("drop-after"));
      clearMarks();
    });
  }

  function clearMarks() {
    document.querySelectorAll(".drop-before,.drop-after,.drop-stack,.dropt").forEach((n) => n.classList.remove("drop-before", "drop-after", "drop-stack", "dropt"));
  }

  /* ---------- keyboard: one Tab stop per tablist (roving tabindex) ---------- */
  const TABLISTS = '#tabbar [role="tablist"], #vtabs [role="tablist"], #stackbar [role="tablist"]';
  const STEP = new Map([["ArrowRight", 1], ["ArrowDown", 1], ["ArrowLeft", -1], ["ArrowUp", -1]]);
  let focusAfter = null; /* id of the tab to focus after the next render (neighbour of a closed tab) */

  const tabsIn = (list) => Array.from(list.querySelectorAll('[role="tab"]'));
  const tablistOf = (el) => el.closest('[role="tablist"]');

  function setStop(list, stop) {
    if (list) tabsIn(list).forEach((n) => { n.tabIndex = n === stop ? 0 : -1; });
  }

  function rove(list) {
    const tabs = tabsIn(list);
    setStop(list, tabs.find((n) => n.getAttribute("aria-selected") === "true") || tabs[0]);
  }

  function roveAll() {
    document.querySelectorAll(TABLISTS).forEach(rove);
  }

  function focusTab(node) {
    setStop(tablistOf(node), node);
    node.focus();
  }

  function focusedId() {
    const a = document.activeElement;
    return a && a.getAttribute("role") === "tab" ? a.dataset.id || null : null;
  }

  function restoreFocus(id) {
    const node = id ? document.querySelector('[role="tab"][data-id="' + id + '"]') : null;
    if (node) focusTab(node);
  }

  /* Home and End jump; arrows step by one and stop at the ends. */
  function nextIndex(key, i, n) {
    if (key === "Home") return 0;
    if (key === "End") return n - 1;
    if (!STEP.has(key)) return null;
    return Math.min(Math.max(i + STEP.get(key), 0), n - 1);
  }

  function moveFocus(e, el) {
    const tabs = tabsIn(tablistOf(el));
    const to = nextIndex(e.key, tabs.indexOf(el), tabs.length);
    if (to == null) return;
    e.preventDefault();
    focusTab(tabs[to]);
  }

  function closeFocused(el, t) {
    const tabs = tabsIn(tablistOf(el));
    const i = tabs.indexOf(el);
    const next = tabs[i + 1] || tabs[i - 1];
    focusAfter = next ? next.dataset.id || null : null;
    T.actions.closeTab(t.id);
  }

  function onTabKey(e, el, t) {
    if (e.key === "Enter" || e.key === " ") { e.preventDefault(); T.actions.selectTab(t.id); return; }
    if (e.key === "Delete") { e.preventDefault(); closeFocused(el, t); return; }
    moveFocus(e, el);
  }

  /* Dropping the middle of a loose tab onto another loose tab joins both in a new stack. */
  function canStack(target) {
    const dragged = S.get().tabs.find((x) => x.id === drag.id);
    return !!dragged && !target.group && !target.pinned && !dragged.pinned;
  }

  function stackName(target) {
    const taken = new Set(S.get().groups.map((g) => g.name));
    const base = U.host(target.url) || target.title || "Pilha";
    let name = base, n = 2;
    while (taken.has(name)) name = base + " " + n++;
    return name;
  }

  function makeStack(target) {
    const name = stackName(target);
    send("set_group", { id: target.id, group: name });
    send("set_group", { id: drag.id, group: name });
  }

  function dropOnTab(target, after) {
    const tabs = S.get().tabs;
    const from = tabs.findIndex((x) => x.id === drag.id);
    const dragged = tabs[from];
    if (!dragged) return;
    let to = tabs.findIndex((x) => x.id === target.id) + (after ? 1 : 0);
    if (from < to) to--;
    if (!!dragged.pinned !== !!target.pinned) send("pin", { id: dragged.id, pinned: !!target.pinned });
    if ((dragged.group || null) !== (target.group || null)) send("set_group", { id: dragged.id, group: target.group || null });
    if (to !== from) send("move_tab", { id: dragged.id, index: to });
  }

  function dropOnEnd() {
    if (!drag) return;
    const tabs = S.get().tabs;
    const from = tabs.findIndex((x) => x.id === drag.id);
    if (from >= 0 && from !== tabs.length - 1) send("move_tab", { id: drag.id, index: tabs.length - 1 });
    clearMarks();
  }

  /* ---------- groups ---------- */
  function groupMenu(name, x, y) {
    const vertical = isVertical();
    const accordion = vertical && twoLevel();
    const collapsed = accordion ? !openStacks.has(name) && !S.wsTabs().some((t) => t.active && t.group === name) : S.ui.collapsed.has(name);
    const flat = twoLevel() && !vertical;
    T.menus.show([
      { label: collapsed ? "Expandir grupo" : "Recolher grupo", icon: collapsed ? "chevD" : "chevR", disabled: flat, onClick: () => toggleStack({ name }, vertical) },
      { label: "Renomear grupo…", icon: "edit", onClick: () => T.actions.renameGroup(name) },
      { sep: true },
      { label: "Desagrupar abas", icon: "close", onClick: () => T.actions.ungroup(name) },
    ], x, y);
  }

  const hasActive = (g) => g.tabs.some((t) => t.active);

  /* Accordion (vertical, two-level): only the stack holding the active tab, or one the user opened, is expanded. */
  function stackCollapsed(g, vertical) {
    if (vertical && twoLevel()) return !hasActive(g) && !openStacks.has(g.name);
    return S.ui.collapsed.has(g.name);
  }

  function toggleStack(g, vertical) {
    if (vertical && twoLevel()) { if (!openStacks.delete(g.name)) openStacks.add(g.name); } else S.toggleCollapsed(g.name);
    render();
  }

  /* Side bar: a name chip heads the stack. Top strip: the stack is one tab slot under a colour line; the
     active tab shows its title, the others shrink to their icon. Rename, collapse and ungroup live in the tab menu. */
  function stackEl(g, vertical) {
    if (twoLevel() && !vertical) return stackHead(g);
    const color = S.groupInfo(g.name).color;
    const collapsed = stackCollapsed(g, vertical);
    const tabs = h("div", { class: "stack-tabs" }, g.tabs.map((t) => tabEl(t, vertical)));
    const box = h("div", { class: "stack" + (collapsed ? " collapsed" : "") + (hasActive(g) ? " has-active" : ""), style: { "--gc": color }, title: vertical ? null : "Grupo: " + g.name, dataset: { group: g.name } });
    if (!vertical) {
      box.addEventListener("contextmenu", (e) => { if (e.target === box) { e.preventDefault(); groupMenu(g.name, e.clientX, e.clientY); } });
      return mount(box, tabs);
    }
    const chip = h("button", { class: "gchip", "aria-expanded": String(!collapsed), title: "Grupo: " + g.name + " · clique para " + (collapsed ? "expandir" : "recolher"),
      onClick: () => toggleStack(g, vertical),
      onContextMenu: (e) => { e.preventDefault(); groupMenu(g.name, e.clientX, e.clientY); } },
      h("span", { class: "ellipsis" }, g.name), collapsed ? h("span", { class: "n" }, g.tabs.length) : null);
    wireChipDrop(chip, g.name);
    return mount(box, chip, tabs);
  }

  /* Two-level bar, level 1: one tab stands for the whole stack; its tabs show in the second row. */
  function stackHead(g) {
    const color = S.groupInfo(g.name).color;
    const on = hasActive(g);
    const el = h("div", { class: "tab stack-head" + (on ? " active" : ""), role: "tab", tabindex: 0, "aria-selected": String(on), "aria-label": "Grupo " + g.name + ", " + g.tabs.length + " abas", style: { "--gc": color }, dataset: { group: g.name } },
      h("span", { class: "sh-dot" }), h("span", { class: "tt" }, g.name), h("span", { class: "n" }, g.tabs.length));
    const open = () => {
      const last = g.tabs.find((t) => t.id === lastInStack.get(g.name)) || g.tabs[0];
      if (!on) T.actions.selectTab(last.id);
    };
    el.addEventListener("click", open);
    el.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); open(); } else moveFocus(e, el); });
    el.addEventListener("contextmenu", (e) => { e.preventDefault(); groupMenu(g.name, e.clientX, e.clientY); });
    wireChipDrop(el, g.name);
    return el;
  }

  /* Level 2: the tabs of the stack that holds the active tab. */
  function renderSubstrip(tabs) {
    const bar = document.getElementById("stackbar");
    const act = tabs.find((t) => t.active);
    const name = twoLevel() && !isVertical() && act && !act.pinned ? act.group : null;
    const g = name ? { name, tabs: tabs.filter((t) => !t.pinned && t.group === name) } : null;
    if (g) lastInStack.set(name, act.id);
    const open = !!g;
    if (g) {
      const chip = h("button", { class: "gchip", title: "Grupo: " + g.name + ". Clique para renomear", onClick: () => T.actions.renameGroup(g.name), onContextMenu: (e) => { e.preventDefault(); groupMenu(g.name, e.clientX, e.clientY); } }, h("span", { class: "ellipsis" }, g.name), h("span", { class: "cnt" }, g.tabs.length));
      wireChipDrop(chip, g.name);
      const inner = h("div", { class: "sb-in" }, h("div", { class: "sb-row", style: { "--gc": S.groupInfo(g.name).color } }, chip, h("div", { class: "stack-tabs sb-tabs", role: "tablist", "aria-label": "Abas da pilha" }, g.tabs.map((t) => tabEl(t, false)))));
      mount(bar, inner);
    }
    bar.classList.toggle("open", open);
    bar.setAttribute("aria-hidden", String(!open));
    if (!open && !bar.classList.contains("closing")) { bar.classList.add("closing"); setTimeout(() => { if (!bar.classList.contains("open")) { bar.classList.remove("closing"); bar.textContent = ""; } }, 80); }
  }
  function wireChipDrop(chip, name) {
    chip.addEventListener("dragover", (e) => { if (!drag) return; e.preventDefault(); clearMarks(); chip.classList.add("dropt"); });
    chip.addEventListener("dragleave", () => chip.classList.remove("dropt"));
    chip.addEventListener("drop", (e) => { e.preventDefault(); if (drag) send("set_group", { id: drag.id, group: name }); clearMarks(); });
  }

  function layoutItems(tabs) {
    const seen = new Set(), out = [];
    for (const t of tabs) {
      if (t.pinned) continue;
      if (!t.group) { out.push({ tab: t }); continue; }
      if (seen.has(t.group)) continue;
      seen.add(t.group);
      out.push({ group: { name: t.group, tabs: tabs.filter((x) => !x.pinned && x.group === t.group) } });
    }
    return out;
  }

  const itemNodes = (items, v) => items.map((it) => (it.group ? stackEl(it.group, v) : tabEl(it.tab, v)));

  /* Stack actions for a tab inside a stack (the strip shows no name chip, so they live here). */
  function stackItems(t) {
    if (!t.group) return [];
    const name = t.group, collapsed = S.ui.collapsed.has(name);
    const items = [
      { label: "Renomear pilha…", icon: "edit", onClick: () => T.actions.renameGroup(name) },
      { label: "Desfazer pilha", icon: "close", onClick: () => T.actions.ungroup(name) },
    ];
    if (!twoLevel() && !isVertical()) items.unshift({ label: collapsed ? "Expandir pilha" : "Recolher pilha", icon: collapsed ? "chevD" : "chevR", onClick: () => toggleStack({ name }, false) });
    return items;
  }

  /* ---------- context menu ---------- */
  /* For a tab the model grouped: why, and a one-click undo (this also teaches the model). */
  function suggestionItems(t) {
    if (!t.group || !t.groupSuggested) return [];
    const why = whyText([t]);
    return [
      ...(why ? [{ label: why, disabled: true }] : []),
      { label: "Desfazer sugestão", icon: "close", onClick: () => send("set_group", { id: t.id, group: null }) },
      { sep: true },
    ];
  }

  function tabMenu(t, x, y) {
    const st = S.get(), ws = S.allWorkspaces();
    const groupSub = st.groups.map((g) => ({ label: g.name, color: g.color, onClick: () => send("set_group", { id: t.id, group: g.name }) }))
      .concat([{ sep: true }, { label: "Sem grupo", icon: "close", disabled: !t.group, onClick: () => send("set_group", { id: t.id, group: null }) }, { label: "Novo grupo…", icon: "plus", onClick: () => T.actions.newGroupFor(t.id) }]);
    const wsSub = ws.filter((w) => w !== S.tabWs(t)).map((w) => ({ label: w, icon: "layers", onClick: () => send("set_workspace", { id: t.id, workspace: w }) }));
    const internal = t.engine === "internal";
    T.menus.show([
      ...suggestionItems(t),
      { label: t.pinned ? "Desafixar aba" : "Fixar aba", icon: "pin", onClick: () => send("pin", { id: t.id, pinned: !t.pinned }) },
      { label: t.muted ? "Reativar o som da aba" : "Silenciar aba", icon: t.muted ? "sound" : "muted", disabled: !t.audible && !t.muted, onClick: () => send("mute", { id: t.id, muted: !t.muted }) },
      t.tiled
        ? { label: "Separar abas lado a lado", icon: "layout", onClick: () => T.tiling.untile() }
        : { label: "Organizar lado a lado", icon: "layout", disabled: internal || !!t.agent, onClick: () => T.tiling.arrange(t.id) },
      { label: "Hibernar aba", icon: "moon", disabled: t.hibernated || internal || t.active, onClick: () => T.actions.hibernate(t.id) },
      { label: "Trocar para " + (t.engine === "servo" ? "Chromium" : "Servo"), icon: "swap", disabled: internal, onClick: () => T.actions.swapEngine(t.id) },
      { sep: true },
      { label: "Mover para grupo", icon: "tabs", sub: groupSub },
      ...stackItems(t),
      { label: "Mover para espaço", icon: "layers", sub: wsSub.length ? wsSub : [{ label: "Nenhum outro espaço", disabled: true }] },
      { label: "Copiar endereço", icon: "copy", disabled: internal, onClick: () => U.copyText(t.url).then(() => T.toast.show("Endereço copiado"), () => T.toast.show("Não foi possível copiar")) },
      { label: "Duplicar aba", icon: "copy", disabled: internal, onClick: () => T.actions.duplicateTab(t.id) },
      { sep: true },
      { label: "Fechar aba", icon: "close", kbd: "Ctrl+W", onClick: () => T.actions.closeTab(t.id) },
      { label: "Fechar outras abas", icon: "close", onClick: () => T.actions.closeOthers(t.id) },
      { label: "Fechar abas à direita", icon: "close", disabled: S.wsTabs().slice(S.wsTabs().findIndex((x) => x.id === t.id) + 1).every((x) => x.pinned), onClick: () => T.actions.closeRightOf(t.id) },
      { label: "Fechar abas duplicadas", icon: "close", disabled: !T.actions.duplicates().length, onClick: () => T.actions.closeDuplicates() },
      { label: "Reabrir aba fechada" + (st.closedCount ? " (" + st.closedCount + ")" : ""), icon: "undo", kbd: "Ctrl+Shift+T", disabled: !st.closedCount, onClick: () => send("reopen_closed") },
    ], x, y);
  }

  /* ---------- workspace switcher ---------- */
  function workspaceMenu(btn) {
    const counts = {};
    S.get().tabs.forEach((t) => { const w = S.tabWs(t); counts[w] = (counts[w] || 0) + 1; });
    const items = [{ header: "Espaços de trabalho" }].concat(S.allWorkspaces().map((w) => ({
      label: w, checked: w === S.ui.workspace, kbd: (counts[w] || 0) + (counts[w] === 1 ? " aba" : " abas"), onClick: () => T.actions.switchWorkspace(w),
    })), [{ sep: true }, { label: "Novo espaço de trabalho…", icon: "plus", onClick: () => T.actions.newWorkspace() }]);
    T.menus.showAt(btn, items);
  }

  function workspaceButton() {
    const ws = S.ui.workspace || "Geral";
    return h("button", { class: "ws-btn" + (ws === "Agentes" ? " agent" : ""), title: "Espaço de trabalho: " + ws, "aria-label": "Espaços de trabalho, atual " + ws, "aria-haspopup": "menu", onClick: (e) => workspaceMenu(e.currentTarget) },
      T.icon("layers", 18), h("span", { class: "ws-name" }, ws), T.icon("chevD", 10));
  }

  /* Godri logo at the far left; the only way into the main menu. */
  function logoButton() {
    const src = T.theme && T.theme.iconSrc ? T.theme.iconSrc(S.settings()) : "assets/icon-koi-day.png";
    return h("button", { class: "logo-btn", title: "Menu do Godri", "aria-label": "Menu do Godri", "aria-haspopup": "menu", onClick: (e) => T.addressbar.mainMenu(e.currentTarget) },
      h("img", { class: "app-icon-img logo-icon-img", src, alt: "Godri" }),
      T.icon("chevD", 10));
  }

  /* ---------- group suggestion: a dot beside the tab list, a menu with accept / decline per group ---------- */
  function suggestions(tabs) {
    const by = new Map();
    tabs.filter((t) => t.group && t.groupSuggested).forEach((t) => by.set(t.group, (by.get(t.group) || []).concat(t)));
    return by;
  }

  /* "Sugerido por: github, rust" from the words the model reported for these tabs; null when it reported none. */
  function whyText(list) {
    const words = [...new Set(list.flatMap((t) => t.groupWhy || []))];
    return words.length ? "Sugerido por: " + words.join(", ") : null;
  }

  function suggestMenu(btn, by) {
    const items = [{ header: "Sugestão de grupos" }];
    by.forEach((list, name) => {
      const n = list.length + (list.length === 1 ? " aba" : " abas");
      items.push({ label: "Agrupar em “" + name + "” (" + n + ")", icon: "check", onClick: () => list.forEach((t) => send("set_group", { id: t.id, group: name })) });
      items.push({ label: "Não agrupar", icon: "close", onClick: () => list.forEach((t) => send("set_group", { id: t.id, group: null })) });
      const why = whyText(list);
      if (why) items.push({ label: why, disabled: true });
    });
    T.menus.showAt(btn, items);
  }

  function suggestNote(tabs) {
    const by = suggestions(tabs);
    if (!by.size) return null;
    const total = [...by.values()].reduce((n, l) => n + l.length, 0);
    const label = "Sugestão de grupo para " + total + (total === 1 ? " aba" : " abas");
    return h("button", { class: "ibtn grp-note", title: label, "aria-label": label, "aria-haspopup": "menu", onClick: (e) => suggestMenu(e.currentTarget, by) }, T.icon("tabs", 16), h("i", { class: "dot-note" }));
  }

  /* ---------- tab width animation (new tab grows, closing tab shrinks) ---------- */
  const COLLAPSED = { flexBasis: "0px", minWidth: "0px", maxWidth: "0px", opacity: 0 };
  /* In the side bar a row grows and shrinks in height instead. */
  const COLLAPSED_ROW = { height: "0px", minHeight: "0px", opacity: 0 };

  function runWidth(el, closingTab, elapsed, vertical) {
    el.classList.add("anim");
    const collapsed = vertical ? COLLAPSED_ROW : COLLAPSED;
    const frames = closingTab ? [collapsed] : [Object.assign({ offset: 0 }, collapsed)];
    const a = el.animate(frames, { duration: growMs(), delay: -elapsed, easing: tokenText("--ease-out"), fill: closingTab ? "forwards" : "none" });
    a.onfinish = () => el.classList.remove("anim");
    a.oncancel = () => el.classList.remove("anim");
  }

  function animateStrip(scroll, vertical) {
    const now = performance.now();
    const dur = growMs();
    const ids = S.get().tabs.map((t) => t.id);
    const fresh = known.size ? ids.filter((id) => !known.has(id)) : [];
    known = new Set(ids);
    if (fresh.length <= 2) fresh.forEach((id) => entering.set(id, now));
    if (U.reducedMotion()) return;
    scroll.querySelectorAll(".tab:not(.pinned)").forEach((el) => {
      const id = Number(el.dataset.id);
      const c = closing.get(id), e = entering.get(id);
      if (c != null) runWidth(el, true, Math.min(now - c, dur), vertical);
      else if (e != null && now - e < dur) runWidth(el, false, now - e, vertical);
    });
    entering.forEach((t, id) => { if (now - t >= dur) entering.delete(id); });
  }

  /* Shrink the tab, then resolve true so the caller can close it. Resolves false for a close already underway. */
  function animateClose(id) {
    if (closing.has(id)) return Promise.resolve(false);
    const vertical = isVertical();
    const el = document.querySelector((vertical ? "#vtabs .vt-list" : "#tabbar .tabs-scroll") + ' .tab[data-id="' + id + '"]:not(.pinned)');
    if (!el || U.reducedMotion()) return Promise.resolve(true);
    closing.set(id, performance.now());
    runWidth(el, true, 0, vertical);
    return new Promise((res) => setTimeout(() => { closing.delete(id); res(true); }, growMs()));
  }

  /* ---------- bars ---------- */
  const newBtn = () => h("button", { class: "ibtn", title: "Nova aba (Ctrl+T)", "aria-label": "Nova aba", onClick: () => T.actions.newTab() }, T.icon("plus", 16));

  function renderTop() {
    const bar = document.getElementById("tabbar");
    const tabs = S.wsTabs();
    const prev = bar.querySelector(".tabs-scroll");
    const keep = prev ? prev.scrollLeft : 0;
    const pins = h("div", { class: "tabs-pins", role: "tablist", "aria-label": "Abas fixadas" }, tabs.filter((t) => t.pinned).map((t) => tabEl(t, false)));
    const scroll = h("div", { class: "tabs-scroll", role: "tablist", "aria-label": "Abas" }, itemNodes(layoutItems(tabs), false));
    const wrap = h("div", { class: "tabs-wrap" },
      h("button", { class: "ibtn sm scroll-btn l", title: "Rolar abas para a esquerda", "aria-label": "Rolar abas para a esquerda", onClick: () => scroll.scrollBy({ left: -260, behavior: "smooth" }) }, T.icon("chevL", 14)),
      scroll,
      h("button", { class: "ibtn sm scroll-btn r", title: "Rolar abas para a direita", "aria-label": "Rolar abas para a direita", onClick: () => scroll.scrollBy({ left: 260, behavior: "smooth" }) }, T.icon("chevR", 14)));
    const spacer = h("div", { class: "tabs-spacer" });
    wireStripDrop(spacer);
    const listBtn = h("button", { class: "ibtn tab-search", title: "Todas as abas", "aria-label": "Todas as abas", onClick: () => T.palette.open({ scope: "tabs" }) }, T.icon("chevD", 20));
    renderSubstrip(tabs);
    mount(bar, logoButton(), workspaceButton(), pins, wrap, h("div", { class: "tabs-end" }, newBtn()), spacer, h("div", { class: "tabs-end" }, suggestNote(tabs), listBtn));
    scroll.scrollLeft = keep;
    scroll.addEventListener("scroll", () => updateOverflow(wrap, scroll), { passive: true });
    scroll.addEventListener("wheel", (e) => { if (e.deltaY && !e.shiftKey) { scroll.scrollLeft += e.deltaY; e.preventDefault(); } }, { passive: false });
    revealActive(scroll);
    updateOverflow(wrap, scroll);
    animateStrip(scroll, false);
  }

  function wireStripDrop(node) {
    node.addEventListener("dragover", (e) => { if (drag) e.preventDefault(); });
    node.addEventListener("drop", (e) => { e.preventDefault(); dropOnEnd(); });
  }

  function updateOverflow(wrap, scroll) {
    const f = [];
    if (scroll.scrollLeft > 2) f.push("l");
    if (scroll.scrollLeft + scroll.clientWidth < scroll.scrollWidth - 2) f.push("r");
    wrap.dataset.ovl = f.join(" ");
  }

  function revealActive(scroll) {
    const a = S.activeTab();
    const id = a ? a.id : null;
    if (id === lastActive) return;
    lastActive = id;
    const el = scroll.querySelector(".tab.active");
    if (!el) return;
    const sr = scroll.getBoundingClientRect(), er = el.getBoundingClientRect();
    if (er.left < sr.left) scroll.scrollLeft -= sr.left - er.left + 8;
    else if (er.right > sr.right) scroll.scrollLeft += er.right - sr.right + 8;
  }

  function renderSide() {
    const box = document.getElementById("vtabs");
    const tabs = S.wsTabs();
    const prev = box.querySelector(".vt-list");
    const keep = prev ? prev.scrollTop : 0;
    const pinned = tabs.filter((t) => t.pinned);
    const list = h("div", { class: "vt-list", role: "tablist", "aria-label": "Abas" }, itemNodes(layoutItems(tabs), true));
    wireStripDrop(list);
    mount(box,
      h("div", { class: "vt-head" }, logoButton(), workspaceButton(), h("span", { class: "grow", style: { flex: 1 } }),
        h("button", { class: "ibtn", title: "Todas as abas", "aria-label": "Todas as abas", onClick: () => T.palette.open({ scope: "tabs" }) }, T.icon("chevD", 16))),
      pinned.length ? h("div", { class: "vt-pins", role: "tablist", "aria-label": "Abas fixadas" }, pinned.map((t) => tabEl(t, true))) : null,
      list,
      h("div", { class: "vt-foot" }, h("button", { class: "btn ghost", onClick: () => T.actions.newTab() }, T.icon("plus", 14), "Nova aba")));
    list.scrollTop = keep;
    list.addEventListener("dblclick", (e) => { if (e.target === list) T.actions.newTab(); });
    const a = list.querySelector(".tab.active");
    if (a && S.activeTab() && S.activeTab().id !== lastActive) { lastActive = S.activeTab().id; a.scrollIntoView({ block: "nearest" }); }
    animateStrip(list, true);
  }

  function render() {
    const keep = focusAfter || focusedId();
    focusAfter = null;
    T.tiling.prune();
    if (isVertical()) { renderSubstrip([]); renderSide(); } else renderTop();
    T.layout.sync();
    roveAll();
    restoreFocus(keep);
  }

  T.tabs = { render, animateClose };
})((window.T = window.T || {}));
