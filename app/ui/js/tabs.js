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
  let remoteFavKey = "0";

  const isVertical = () => /^(left|right)$/.test(S.settings().tabPosition);
  const twoLevel = () => S.settings().stackStyle === "two";
  const openStacks = new Set(); /* accordion: stacks the user opened by hand */
  const lastInStack = new Map(); /* stack name -> last active tab id */
  const makePool = () => ({ tabs: new Map(), stacks: new Map(), heads: new Map() });
  const pools = { top: makePool(), side: makePool(), sub: makePool() };

  /* ---------- tab element ---------- */
  function favFor(t) {
    if (t.loading) return h("span", { class: "fav load" }, h("span", { class: "spinner" }));
    return T.favicon.make(t.url, t.title, 16);
  }

  function createTabNode(t, vertical) {
    const fav = favFor(t);
    const tt = h("span", { class: "tt" });
    const x = h("button", { class: "x", tabindex: -1, title: "Fechar aba (Ctrl+W)", "aria-label": "Fechar aba", onClick: (e) => { e.stopPropagation(); T.actions.closeTab(el._r.tab.id); } }, T.icon("close", 12));
    const el = h("div", { class: "tab", draggable: true, role: "tab", tabindex: -1, dataset: { id: t.id } }, fav, tt, x);
    el._r = { tab: t, vertical, cls: "", sel: "", label: "", title: null, favKey: "", url: null, host: null, fav, tt, sndKey: "", snd: null, aiKey: "", ai: null, x };
    wireTab(el);
    syncTabNode(el, t, vertical);
    return el;
  }

  function syncTabNode(el, t, vertical) {
    const r = el._r;
    r.tab = t;
    r.vertical = vertical;
    const isClosing = el.classList.contains("closing");
    const isAnim = el.classList.contains("anim");
    const isDrag = el.classList.contains("dragging");
    const picked = T.tiling.isPicked(t.id);
    const cls = ["tab", t.engine, t.active && !isClosing && "active", t.pinned && "pinned", t.hibernated && "hib", t.agent && "agent", t.agentWaiting && "waiting", t.private && "private", t.tiled && "tiled", picked && "picked", isClosing && "closing", isAnim && "anim", isDrag && "dragging"].filter(Boolean).join(" ");
    if (cls !== r.cls) { el.className = cls; r.cls = cls; }
    const sel = String(!!t.active && !isClosing);
    if (sel !== r.sel) { el.setAttribute("aria-selected", sel); r.sel = sel; }
    const titleText = t.title || t.url;
    const label = titleText + (t.private ? " (aba privada)" : "") + (t.hibernated ? " (hibernada)" : "");
    if (label !== r.label) { el.setAttribute("aria-label", label); r.label = label; }
    if (titleText !== r.title) { r.tt.textContent = titleText; r.title = titleText; }

    if (t.url !== r.url) {
      r.url = t.url;
      r.host = U.host(t.url);
    }
    const favKey = t.loading ? "load" : ("fav|" + t.url + "|" + (r.host ? "" : t.title) + "|" + remoteFavKey);
    if (favKey !== r.favKey) {
      const nextFav = favFor(t);
      r.fav.replaceWith(nextFav);
      r.fav = nextFav;
      r.favKey = favKey;
    }

    const sndKey = !t.audible && !t.muted ? "" : (t.muted ? "muted" : "sound");
    if (sndKey !== r.sndKey) {
      if (!sndKey) {
        if (r.snd) { r.snd.remove(); r.snd = null; }
      } else {
        const sndLabel = t.muted ? "Reativar o som da aba" : "Silenciar aba";
        if (!r.snd) {
          r.snd = h("button", { class: "snd", tabindex: -1, onClick: (e) => { e.stopPropagation(); const cur = el._r.tab; send("mute", { id: cur.id, muted: !cur.muted }); } });
          el.insertBefore(r.snd, r.ai || r.x);
        }
        r.snd.className = "snd" + (t.muted ? " off" : "");
        r.snd.title = sndLabel;
        r.snd.setAttribute("aria-label", sndLabel);
        r.snd.replaceChildren(T.icon(t.muted ? "muted" : "sound", 12));
      }
      r.sndKey = sndKey;
    }

    const privKey = t.private ? "priv" : "";
    if (privKey !== r.privKey) {
      if (!privKey) {
        if (r.priv) { r.priv.remove(); r.priv = null; }
      } else {
        if (!r.priv) {
          r.priv = h("span", { class: "priv-badge", role: "img", title: "Aba privada", "aria-label": "Aba privada" }, T.icon("lock", 11));
          el.insertBefore(r.priv, r.ai || r.x);
        }
      }
      r.privKey = privKey;
    }

    const aiKey = t.agent ? (t.agentWaiting ? "wait" : "ai") : "";
    if (aiKey !== r.aiKey) {
      if (!aiKey) {
        if (r.ai) { r.ai.remove(); r.ai = null; }
      } else {
        if (!r.ai) {
          r.ai = h("span", { class: "ai-badge" }, "IA");
          el.insertBefore(r.ai, r.x);
        }
        r.ai.title = t.agentWaiting ? "IA aguardando você" : "Aba da IA";
      }
      r.aiKey = aiKey;
    }
  }

  function tabEl(t, vertical, pool) {
    if (!pool) return createTabNode(t, vertical);
    let el = pool.tabs.get(t.id);
    if (!el) {
      el = createTabNode(t, vertical);
      pool.tabs.set(t.id, el);
    } else {
      syncTabNode(el, t, vertical);
    }
    return el;
  }

  function wireTab(el) {
    el.addEventListener("click", (e) => {
      const t = el._r.tab;
      if (e.ctrlKey && !t.agent && t.engine !== "internal") T.tiling.toggle(t.id);
      else T.actions.selectTab(t.id);
    });
    el.addEventListener("keydown", (e) => onTabKey(e, el, el._r.tab));
    el.addEventListener("mousedown", (e) => { if (e.button === 1) e.preventDefault(); });
    el.addEventListener("auxclick", (e) => { if (e.button === 1) { e.preventDefault(); T.actions.closeTab(el._r.tab.id); } });
    el.addEventListener("contextmenu", (e) => { e.preventDefault(); tabMenu(el._r.tab, e.clientX, e.clientY); });
    el.addEventListener("dragstart", (e) => { const t = el._r.tab; drag = { id: t.id }; e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", String(t.id)); requestAnimationFrame(() => el.classList.add("dragging")); });
    el.addEventListener("dragend", () => { drag = null; clearMarks(); el.classList.remove("dragging"); });
    el.addEventListener("dragover", (e) => {
      const t = el._r.tab, vertical = el._r.vertical;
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
      const t = el._r.tab;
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

  const tabsIn = (list) => Array.from(list.querySelectorAll('[role="tab"]:not(.closing)'));
  const tablistOf = (el) => el.closest('[role="tablist"]');

  function setStop(tabs, stop) {
    for (const n of tabs) { const v = n === stop ? 0 : -1; if (n.tabIndex !== v) n.tabIndex = v; }
  }

  function rove(list) {
    const tabs = tabsIn(list);
    if (!tabs.length) return;
    setStop(tabs, tabs.find((n) => n.getAttribute("aria-selected") === "true") || tabs[0]);
  }

  function roveAll() {
    document.querySelectorAll(TABLISTS).forEach(rove);
  }

  function focusTab(node) {
    setStop(tabsIn(tablistOf(node)), node);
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

  function reconcileChildren(parent, desired, keepClosing) {
    let cur = parent.firstElementChild;
    for (const node of desired) {
      while (keepClosing && cur && cur.classList && cur.classList.contains("closing")) cur = cur.nextElementSibling;
      if (cur === node) { cur = cur.nextElementSibling; continue; }
      parent.insertBefore(node, cur);
    }
    while (cur) {
      const next = cur.nextElementSibling;
      if (!(keepClosing && cur.classList && cur.classList.contains("closing"))) cur.remove();
      cur = next;
    }
  }

  function prunePool(pool, tabs, items) {
    const liveIds = new Set(tabs.map((t) => t.id));
    pool.tabs.forEach((el, id) => { if (!liveIds.has(id) && !el.classList.contains("closing")) pool.tabs.delete(id); });
    const liveGroups = new Set();
    for (const it of items) if (it.group) liveGroups.add(it.group.name);
    pool.stacks.forEach((_, name) => { if (!liveGroups.has(name)) pool.stacks.delete(name); });
    pool.heads.forEach((_, name) => { if (!liveGroups.has(name)) pool.heads.delete(name); });
  }

  /* Side bar: a name chip heads the stack. Top strip: the stack is one tab slot under a colour line; the
     active tab shows its title, the others shrink to their icon. Rename, collapse and ungroup live in the tab menu. */
  function stackEl(g, vertical, pool) {
    if (twoLevel() && !vertical) return stackHead(g, pool);
    const color = S.groupInfo(g.name).color;
    const collapsed = stackCollapsed(g, vertical);
    const active = hasActive(g);
    let box = pool ? pool.stacks.get(g.name) : null;
    if (!box || box._vertical !== vertical) {
      const tabsWrap = h("div", { class: "stack-tabs" });
      box = h("div", { class: "stack", dataset: { group: g.name } });
      box._vertical = vertical;
      box._tabs = tabsWrap;
      box._state = {};
      if (!vertical) {
        box.addEventListener("contextmenu", (e) => { if (e.target === box) { e.preventDefault(); groupMenu(box._gName, e.clientX, e.clientY); } });
        mount(box, tabsWrap);
      } else {
        const chipName = h("span", { class: "ellipsis" }, g.name);
        const chip = h("button", { class: "gchip",
          onClick: () => toggleStack({ name: box._gName }, true),
          onContextMenu: (e) => { e.preventDefault(); groupMenu(box._gName, e.clientX, e.clientY); } },
          chipName);
        wireChipDrop(chip, g.name);
        box._chip = chip;
        box._chipName = chipName;
        box._chipN = null;
        mount(box, chip, tabsWrap);
      }
      if (pool) pool.stacks.set(g.name, box);
    }
    box._gName = g.name;
    const st = box._state;
    const cls = "stack" + (collapsed ? " collapsed" : "") + (active ? " has-active" : "");
    if (st.cls !== cls) { box.className = cls; st.cls = cls; }
    if (st.gc !== color) { box.style.setProperty("--gc", color); st.gc = color; }
    const title = vertical ? null : "Grupo: " + g.name;
    if (st.title !== title) {
      if (title == null) box.removeAttribute("title");
      else box.title = title;
      st.title = title;
    }
    if (vertical && box._chip) {
      const exp = String(!collapsed);
      if (st.exp !== exp) { box._chip.setAttribute("aria-expanded", exp); st.exp = exp; }
      const cTitle = "Grupo: " + g.name + " · clique para " + (collapsed ? "expandir" : "recolher");
      if (st.cTitle !== cTitle) { box._chip.title = cTitle; st.cTitle = cTitle; }
      if (st.cName !== g.name) { box._chipName.textContent = g.name; st.cName = g.name; }
      if (collapsed) {
        if (!box._chipN) { box._chipN = h("span", { class: "n" }); box._chip.appendChild(box._chipN); }
        const cnt = String(g.tabs.length);
        if (st.cnt !== cnt) { box._chipN.textContent = cnt; st.cnt = cnt; }
      } else if (box._chipN) {
        box._chipN.remove();
        box._chipN = null;
        st.cnt = null;
      }
    }
    reconcileChildren(box._tabs, g.tabs.map((t) => tabEl(t, vertical, pool)), true);
    return box;
  }

  /* Two-level bar, level 1: one tab stands for the whole stack; its tabs show in the second row. */
  function stackHead(g, pool) {
    const color = S.groupInfo(g.name).color;
    const on = hasActive(g);
    let el = pool ? pool.heads.get(g.name) : null;
    if (!el) {
      const tt = h("span", { class: "tt" }, g.name);
      const cnt = h("span", { class: "n" }, g.tabs.length);
      el = h("div", { class: "tab stack-head", role: "tab", tabindex: 0, dataset: { group: g.name } },
        h("span", { class: "sh-dot" }), tt, cnt);
      el._tt = tt;
      el._cnt = cnt;
      el._st = {};
      const open = () => {
        const cur = el._g;
        const last = cur.tabs.find((t) => t.id === lastInStack.get(cur.name)) || cur.tabs[0];
        if (!hasActive(cur) && last) T.actions.selectTab(last.id);
      };
      el.addEventListener("click", open);
      el.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); open(); } else moveFocus(e, el); });
      el.addEventListener("contextmenu", (e) => { e.preventDefault(); groupMenu(el._g.name, e.clientX, e.clientY); });
      wireChipDrop(el, g.name);
      if (pool) pool.heads.set(g.name, el);
    }
    el._g = g;
    const st = el._st;
    const cls = "tab stack-head" + (on ? " active" : "");
    if (st.cls !== cls) { el.className = cls; st.cls = cls; }
    const sel = String(on);
    if (st.sel !== sel) { el.setAttribute("aria-selected", sel); st.sel = sel; }
    const lbl = "Grupo " + g.name + ", " + g.tabs.length + " abas";
    if (st.lbl !== lbl) { el.setAttribute("aria-label", lbl); st.lbl = lbl; }
    if (st.gc !== color) { el.style.setProperty("--gc", color); st.gc = color; }
    if (st.name !== g.name) { el._tt.textContent = g.name; st.name = g.name; }
    const cnt = String(g.tabs.length);
    if (st.cnt !== cnt) { el._cnt.textContent = cnt; st.cnt = cnt; }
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
      let sh = bar._shell;
      if (!sh || !bar.contains(sh.tabs)) {
        const chipName = h("span", { class: "ellipsis" });
        const chipCnt = h("span", { class: "cnt" });
        const chip = h("button", { class: "gchip", onClick: () => T.actions.renameGroup(sh.gName), onContextMenu: (e) => { e.preventDefault(); groupMenu(sh.gName, e.clientX, e.clientY); } }, chipName, chipCnt);
        chip.addEventListener("dragover", (e) => { if (!drag) return; e.preventDefault(); clearMarks(); chip.classList.add("dropt"); });
        chip.addEventListener("dragleave", () => chip.classList.remove("dropt"));
        chip.addEventListener("drop", (e) => { e.preventDefault(); if (drag) send("set_group", { id: drag.id, group: sh.gName }); clearMarks(); });
        const sbTabs = h("div", { class: "stack-tabs sb-tabs", role: "tablist", "aria-label": "Abas da pilha" });
        const sbRow = h("div", { class: "sb-row" }, chip, sbTabs);
        const sbIn = h("div", { class: "sb-in" }, sbRow);
        sh = { in: sbIn, row: sbRow, chip, chipName, chipCnt, tabs: sbTabs, gName: "", color: "", count: -1 };
        bar._shell = sh;
        mount(bar, sbIn);
      }
      if (sh.gName !== g.name) {
        sh.gName = g.name;
        sh.chipName.textContent = g.name;
        sh.chip.title = "Grupo: " + g.name + ". Clique para renomear";
      }
      if (sh.count !== g.tabs.length) {
        sh.count = g.tabs.length;
        sh.chipCnt.textContent = g.tabs.length;
      }
      const color = S.groupInfo(g.name).color;
      if (sh.color !== color) {
        sh.color = color;
        sh.row.style.setProperty("--gc", color);
      }
      reconcileChildren(sh.tabs, g.tabs.map((t) => tabEl(t, false, pools.sub)), true);
      prunePool(pools.sub, g.tabs, []);
    }
    if (bar.classList.contains("open") !== open) {
      bar.classList.toggle("open", open);
      bar.setAttribute("aria-hidden", String(!open));
    }
    if (!open && bar.childElementCount && !bar.classList.contains("closing")) {
      bar.classList.add("closing");
      setTimeout(() => { if (!bar.classList.contains("open")) { bar.classList.remove("closing"); bar.textContent = ""; bar._shell = null; pools.sub.tabs.clear(); } }, 80);
    }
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

  const itemNodes = (items, v, pool) => items.map((it) => (it.group ? stackEl(it.group, v, pool) : tabEl(it.tab, v, pool)));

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
    /* Site rule: which workspace opens links/tabs of this tab's host. Private/agent tabs ignore rules. */
    const host = !internal && !t.agent && !t.private ? U.host(t.url) : "";
    const rule = host ? S.workspaceRuleFor(t.url) : null;
    const saveRule = (target) => {
      const list = S.workspaceRules();
      if (!list.some((r) => r.hostSuffix === host) && list.length >= S.WORKSPACE_RULE_MAX) return T.toast.show("Limite de " + S.WORKSPACE_RULE_MAX + " regras de espaço.");
      S.updateSettings((s) => { s.workspaceRules = S.sanitizeWorkspaceRules(list.filter((r) => r.hostSuffix !== host).concat([{ hostSuffix: host, workspace: target }])); });
    };
    const removeRule = (suffix) => S.updateSettings((s) => { s.workspaceRules = S.workspaceRules().filter((r) => r.hostSuffix !== suffix); });
    const ruleSub = host ? ws.filter((w) => w !== "Agentes").map((w) => ({ label: w, icon: "layers", checked: !!rule && rule.workspace === w, onClick: () => saveRule(w) })) : [];
    if (host && rule) ruleSub.push({ sep: true }, { label: "Remover regra de " + rule.hostSuffix, icon: "close", onClick: () => removeRule(rule.hostSuffix) });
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
      { label: "Sempre abrir este site em…", icon: "layers", disabled: !host, sub: ruleSub.length ? ruleSub : [{ label: "Nenhum espaço disponível", disabled: true }] },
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
    const nameSpan = h("span", { class: "ws-name" });
    const btn = h("button", { class: "ws-btn", "aria-haspopup": "menu", onClick: (e) => workspaceMenu(e.currentTarget) },
      T.icon("layers", 18), nameSpan, T.icon("chevD", 10));
    btn._name = nameSpan;
    btn._ws = null;
    syncWorkspaceButton(btn);
    return btn;
  }

  function syncWorkspaceButton(btn) {
    const ws = S.ui.workspace || "Geral";
    if (btn._ws === ws) return;
    btn._ws = ws;
    btn.className = "ws-btn" + (ws === "Agentes" ? " agent" : "");
    btn.title = "Espaço de trabalho: " + ws;
    btn.setAttribute("aria-label", "Espaços de trabalho, atual " + ws);
    btn._name.textContent = ws;
  }

  /* Godri logo at the far left; the only way into the main menu. */
  function logoButton() {
    const src = T.theme && T.theme.iconSrc ? T.theme.iconSrc(S.settings()) : "assets/icon-koi-day.svg";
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
    return a;
  }

  function animateStrip(scroll, vertical) {
    const now = performance.now();
    const ids = S.get().tabs.map((t) => t.id);
    const fresh = known.size ? ids.filter((id) => !known.has(id)) : [];
    known = new Set(ids);
    if (U.reducedMotion()) return;
    if (fresh.length <= 2) fresh.forEach((id) => entering.set(id, now));
    if (!entering.size && !closing.size) return;
    const dur = growMs();
    entering.forEach((t, id) => { if (now - t >= dur) entering.delete(id); });
    if (!entering.size && !closing.size) return;
    scroll.querySelectorAll(".tab:not(.pinned)").forEach((el) => {
      const id = Number(el.dataset.id);
      const c = closing.get(id), e = entering.get(id);
      if (c != null && el._closeAt !== c) {
        el._closeAt = c;
        runWidth(el, true, Math.min(now - c, dur), vertical);
      } else if (e != null && now - e < dur && el._enterAt !== e) {
        el._enterAt = e;
        runWidth(el, false, now - e, vertical);
      }
    });
  }

  /* Shrink the tab, then resolve true so the caller can close it. Resolves false for a close already underway. */
  function animateClose(id) {
    if (closing.has(id)) return Promise.resolve(false);
    const vertical = isVertical();
    const el = document.querySelector((vertical ? "#vtabs .vt-list" : "#tabbar .tabs-scroll") + ' .tab[data-id="' + id + '"]:not(.pinned)');
    if (!el || U.reducedMotion()) return Promise.resolve(true);
    const started = performance.now();
    closing.set(id, started);
    el._closeAt = started;
    el.classList.add("closing");
    el.classList.remove("active");
    el.setAttribute("aria-selected", "false");
    runWidth(el, true, 0, vertical);
    return new Promise((res) => setTimeout(() => {
      closing.delete(id);
      if (el.isConnected && !S.get().tabs.some((t) => t.id === id)) {
        el.remove();
        pools.top.tabs.delete(id);
        pools.side.tabs.delete(id);
      }
      res(true);
    }, growMs()));
  }

  /* ---------- bars ---------- */
  const newBtn = () => h("button", { class: "ibtn", title: "Nova aba (Ctrl+T)", "aria-label": "Nova aba", onClick: () => T.actions.newTab() }, T.icon("plus", 16));

  function ensureTopShell(bar) {
    let sh = bar._shell;
    if (sh && bar.contains(sh.scroll)) return sh;
    pools.top = makePool();
    const wsBtn = workspaceButton();
    const pins = h("div", { class: "tabs-pins", role: "tablist", "aria-label": "Abas fixadas" });
    const scroll = h("div", { class: "tabs-scroll", role: "tablist", "aria-label": "Abas" });
    const wrap = h("div", { class: "tabs-wrap" },
      h("button", { class: "ibtn sm scroll-btn l", title: "Rolar abas para a esquerda", "aria-label": "Rolar abas para a esquerda", onClick: () => scroll.scrollBy({ left: -260, behavior: "smooth" }) }, T.icon("chevL", 14)),
      scroll,
      h("button", { class: "ibtn sm scroll-btn r", title: "Rolar abas para a direita", "aria-label": "Rolar abas para a direita", onClick: () => scroll.scrollBy({ left: 260, behavior: "smooth" }) }, T.icon("chevR", 14)));
    const spacer = h("div", { class: "tabs-spacer" });
    wireStripDrop(spacer);
    const listBtn = h("button", { class: "ibtn tab-search", title: "Todas as abas", "aria-label": "Todas as abas", onClick: () => T.palette.open({ scope: "tabs" }) }, T.icon("chevD", 20));
    const endRight = h("div", { class: "tabs-end" }, listBtn);
    mount(bar, logoButton(), wsBtn, pins, wrap, h("div", { class: "tabs-end" }, newBtn()), spacer, endRight);
    scroll.addEventListener("scroll", () => updateOverflow(wrap, scroll), { passive: true });
    scroll.addEventListener("wheel", (e) => { if (e.deltaY && !e.shiftKey) { scroll.scrollLeft += e.deltaY; e.preventDefault(); } }, { passive: false });
    sh = { wsBtn, pins, scroll, wrap, endRight, listBtn, suggestKey: "", suggestEl: null };
    bar._shell = sh;
    return sh;
  }

  function syncSuggestNote(sh, tabs) {
    const by = suggestions(tabs);
    const key = by.size ? [...by.entries()].map(([n, l]) => n + ":" + l.map((t) => t.id).join(",")).join("|") : "";
    if (key === sh.suggestKey) return;
    sh.suggestKey = key;
    if (sh.suggestEl) { sh.suggestEl.remove(); sh.suggestEl = null; }
    if (by.size) {
      sh.suggestEl = suggestNote(tabs);
      if (sh.suggestEl) sh.endRight.insertBefore(sh.suggestEl, sh.listBtn);
    }
  }

  function renderTop() {
    const bar = document.getElementById("tabbar");
    const tabs = S.wsTabs();
    const sh = ensureTopShell(bar);
    syncWorkspaceButton(sh.wsBtn);
    const pinnedTabs = tabs.filter((t) => t.pinned);
    const items = layoutItems(tabs);
    reconcileChildren(sh.pins, pinnedTabs.map((t) => tabEl(t, false, pools.top)), true);
    reconcileChildren(sh.scroll, itemNodes(items, false, pools.top), true);
    prunePool(pools.top, tabs, items);
    syncSuggestNote(sh, tabs);
    renderSubstrip(tabs);
    revealActive(sh.scroll);
    updateOverflow(sh.wrap, sh.scroll);
    animateStrip(sh.scroll, false);
  }

  function wireStripDrop(node) {
    node.addEventListener("dragover", (e) => { if (drag) e.preventDefault(); });
    node.addEventListener("drop", (e) => { e.preventDefault(); dropOnEnd(); });
  }

  function updateOverflow(wrap, scroll) {
    const f = [];
    if (scroll.scrollLeft > 2) f.push("l");
    if (scroll.scrollLeft + scroll.clientWidth < scroll.scrollWidth - 2) f.push("r");
    const next = f.join(" ");
    if (wrap.dataset.ovl !== next) wrap.dataset.ovl = next;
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

  function ensureSideShell(box) {
    let sh = box._shell;
    if (sh && box.contains(sh.list)) return sh;
    pools.side = makePool();
    const wsBtn = workspaceButton();
    const head = h("div", { class: "vt-head" }, logoButton(), wsBtn, h("span", { class: "grow", style: { flex: 1 } }),
      h("button", { class: "ibtn", title: "Todas as abas", "aria-label": "Todas as abas", onClick: () => T.palette.open({ scope: "tabs" }) }, T.icon("chevD", 16)));
    const pins = h("div", { class: "vt-pins", role: "tablist", "aria-label": "Abas fixadas", hidden: true });
    const list = h("div", { class: "vt-list", role: "tablist", "aria-label": "Abas" });
    wireStripDrop(list);
    list.addEventListener("dblclick", (e) => { if (e.target === list) T.actions.newTab(); });
    const foot = h("div", { class: "vt-foot" }, h("button", { class: "btn ghost", onClick: () => T.actions.newTab() }, T.icon("plus", 14), "Nova aba"));
    mount(box, head, pins, list, foot);
    sh = { wsBtn, pins, list };
    box._shell = sh;
    return sh;
  }

  function renderSide() {
    const box = document.getElementById("vtabs");
    const tabs = S.wsTabs();
    const sh = ensureSideShell(box);
    syncWorkspaceButton(sh.wsBtn);
    const pinned = tabs.filter((t) => t.pinned);
    const hasPins = pinned.length > 0;
    if (sh.pins.hidden === hasPins) sh.pins.hidden = !hasPins;
    reconcileChildren(sh.pins, pinned.map((t) => tabEl(t, true, pools.side)), true);
    const items = layoutItems(tabs);
    reconcileChildren(sh.list, itemNodes(items, true, pools.side), true);
    prunePool(pools.side, tabs, items);
    const aTab = S.activeTab();
    if (aTab && aTab.id !== lastActive) {
      lastActive = aTab.id;
      const a = sh.list.querySelector(".tab.active");
      if (a) a.scrollIntoView({ block: "nearest" });
    }
    animateStrip(sh.list, true);
  }

  function render() {
    const app = document.getElementById("app");
    const active = S.activeTab();
    if (app) app.dataset.private = active && active.private ? "1" : "0";
    const keep = focusAfter || focusedId();
    focusAfter = null;
    remoteFavKey = (S.settings() || {}).remoteFavicons === true ? "1" : "0";
    T.tiling.prune();
    if (isVertical()) { renderSubstrip([]); renderSide(); } else renderTop();
    roveAll();
    restoreFocus(keep);
  }

  T.tabs = { render, animateClose, isClosing: (id) => closing.has(id) };
})((window.T = window.T || {}));
