/* Tiling: Ctrl+click tabs to pick them, then show them side by side (2 to 4 Chromium tabs).
   The core draws the pages; this file draws the draggable dividers and the frame of the
   focused tile in the gaps between them (same geometry as app/src/tile.rs). */
(function (T) {
  "use strict";
  const { h } = T.dom;
  const S = T.store;
  const MAX = 4;
  const GAP = 6;
  const MIN_SHARE = 0.15;
  const FRAME = 2;
  const ZONES = ["left", "right", "top", "bottom", "center"];
  const ZONE_NAMES = { left: "Esquerda", right: "Direita", top: "Topo", bottom: "Base", center: "Centro" };
  let picked = [];
  let layer = null, drag = null, raf = 0;
  let dropLayer = null;

  const isPicked = (id) => picked.includes(id);

  /* Same rule as tile::apply in the core: zone + tab id + visible panes -> new order, or null (cancel). */
  function apply(zone, tab, current) {
    if (!ZONES.includes(zone) || !Array.isArray(current) || !current.length || current.length > MAX) return null;
    if (new Set(current).size !== current.length) return null;
    const ids = current.filter((id) => id !== tab);
    const count = ids.length + 1;
    if (count < 2 || count > MAX) return null;
    const at = zone === "center" ? Math.floor(count / 2) : (zone === "left" || zone === "top") ? 0 : ids.length;
    ids.splice(at, 0, tab);
    return ids;
  }

  function toggle(id) {
    picked = isPicked(id) ? picked.filter((x) => x !== id) : picked.concat(id);
    T.tabs.render();
  }

  /* The picked tabs plus `extra` and the active tab, in tab-bar order. */
  function arrange(extra) {
    const want = new Set(picked.concat(extra == null ? [] : [extra]));
    const active = S.activeTab();
    if (active) want.add(active.id);
    const ids = S.wsTabs().filter((t) => want.has(t.id)).map((t) => t.id);
    if (ids.length < 2) return T.toast.show("Ctrl+clique em outra aba para escolher com quem ficar lado a lado");
    if (ids.length > MAX) return T.toast.show("O lado a lado aceita até " + MAX + " abas");
    picked = [];
    T.ipc.send("tile", { ids });
    T.tabs.render();
  }

  function untile() { T.ipc.send("untile"); }

  /* Visible panes, like the core: the tiled set when the active tab is in it, else the active tab. */
  function panes() {
    const tile = S.get().tile, active = S.activeTab();
    if (tile) return tile.ids.slice();
    return active ? [active.id] : [];
  }

  const dragId = () => (T.tabs && T.tabs.dragging ? T.tabs.dragging() : null);

  /* Pointer over the page area: left/right/top/bottom borders (25%) or the center. */
  function zoneAt(e, box) {
    const x = (e.clientX - box.left) / box.width, y = (e.clientY - box.top) / box.height;
    if (x < 0.25) return "left";
    if (x > 0.75) return "right";
    if (y < 0.25) return "top";
    if (y > 0.75) return "bottom";
    return "center";
  }

  function ensureDropLayer(content) {
    if (dropLayer && dropLayer.parentNode === content) return dropLayer;
    const zones = ZONES.map((z) => h("div", { class: "tile-zone " + z, dataset: { zone: z, label: ZONE_NAMES[z] } }));
    dropLayer = h("div", { id: "tile-drop", "aria-hidden": "true" }, zones, h("div", { class: "tile-panes" }));
    content.appendChild(dropLayer);
    return dropLayer;
  }

  function clearDrop() {
    if (!dropLayer) return;
    dropLayer.classList.remove("on");
    dropLayer.removeAttribute("data-zone");
    dropLayer.querySelectorAll(".tile-zone.active").forEach((n) => n.classList.remove("active"));
    const panesEl = dropLayer.querySelector(".tile-panes");
    if (panesEl) panesEl.replaceChildren();
  }

  function showDrop(content, zone, ids) {
    const layer = ensureDropLayer(content);
    layer.dataset.zone = zone;
    layer.classList.add("on");
    layer.querySelectorAll(".tile-zone").forEach((n) => n.classList.toggle("active", n.dataset.zone === zone));
    const n = ids.length, cols = gridOf(n).cols;
    const split = { ids, cols: Array(cols).fill(1 / cols), row: 0.5 };
    const w = content.clientWidth, hgt = content.clientHeight;
    layer.querySelector(".tile-panes").replaceChildren(...rects(split, w, hgt).map((r) => {
      const p = h("div", { class: "tile-pane", dataset: { id: String(r.id) } });
      place(p, r.x, r.y, r.w, r.h);
      return p;
    }));
  }

  /* Sends a zone drop to the core; false (nothing sent) when the zone or layout is invalid. */
  function drop(zone, tab) {
    const id = Number(tab);
    if (!Number.isInteger(id)) return false;
    const ids = apply(zone, id, panes());
    if (!ids) return false;
    T.ipc.send("tile_drop", { zone, id });
    return true;
  }

  let dropWired = false;
  function wireDrop(content) {
    if (dropWired) return;
    dropWired = true;
    content.addEventListener("dragover", (e) => {
      const id = dragId();
      if (id == null) return;
      const zone = zoneAt(e, content.getBoundingClientRect());
      const ids = apply(zone, id, panes());
      if (!ids) { clearDrop(); return; }
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
      showDrop(content, zone, ids);
    });
    content.addEventListener("dragleave", (e) => { if (!content.contains(e.relatedTarget)) clearDrop(); });
    content.addEventListener("drop", (e) => {
      if (dragId() == null) return;
      e.preventDefault();
      drop(zoneAt(e, content.getBoundingClientRect()), dragId());
      clearDrop();
    });
    document.addEventListener("dragend", clearDrop, true);
  }

  /* Keeps the tiles on screen as a named layout of the active workspace. */
  async function saveLayout() {
    if (!S.get().tile) return T.toast.show("Coloque abas lado a lado antes de salvar o layout.");
    const r = await T.dialog.ask({
      title: "Salvar layout lado a lado",
      text: "Guarda as páginas e o tamanho de cada coluna neste espaço. Um layout com o mesmo nome é substituído.",
      fields: [{ key: "name", label: "Nome do layout", placeholder: "Ex.: Estudo" }], ok: "Salvar",
    });
    if (r) T.ipc.send("tile_save", { name: r.name });
  }

  const applyLayout = (id) => T.ipc.send("tile_apply", { id });
  const deleteLayout = (id) => T.ipc.send("tile_delete", { id });

  /* Forgets picks for tabs that no longer exist. */
  function prune() {
    const live = new Set(S.get().tabs.map((t) => t.id));
    picked = picked.filter((id) => live.has(id));
  }

  const gridOf = (n) => (n === 4 ? { cols: 2, rows: 2 } : { cols: n, rows: 1 });

  /* Rects of the tiles inside a content box of w x h, like tile::layout in the core. */
  function rects(tile, w, h) {
    const { cols, rows } = gridOf(tile.ids.length);
    const aw = w - GAP * (cols - 1), ah = h - GAP * (rows - 1);
    const heights = rows === 2 ? [ah * tile.row, ah * (1 - tile.row)] : [ah];
    const lefts = [];
    let x = 0;
    tile.cols.forEach((share) => { lefts.push(x); x += aw * share + GAP; });
    return tile.ids.map((id, i) => {
      const col = i % cols, row = (i / cols) | 0;
      return { id, x: lefts[col], y: heights.slice(0, row).reduce((a, b) => a + b, 0) + GAP * row, w: aw * tile.cols[col], h: heights[row] };
    });
  }

  function place(el, x, y, w, hgt) {
    Object.assign(el.style, { left: x + "px", top: y + "px", width: w + "px", height: hgt + "px" });
  }

  /* Dividers sit in the gaps: one vertical per column boundary, one horizontal when there are two rows. */
  function dividers(tile, w, hgt) {
    const rs = rects(tile, w, hgt);
    const cols = gridOf(tile.ids.length).cols;
    const out = [];
    for (let i = 0; i < cols - 1; i++) out.push({ axis: "col", index: i, x: rs[i].x + rs[i].w, y: 0, w: GAP, h: hgt });
    if (tile.ids.length === 4) out.push({ axis: "row", index: 0, x: 0, y: rs[0].h, w: w, h: GAP });
    return out;
  }

  function send(tile) { T.ipc.send("tile_resize", { cols: tile.cols, row: tile.row }); }

  /* Moves divider `d` to the pointer; the two tiles it separates trade width (or height), never below MIN_SHARE. */
  function dragTo(tile, d, e, box) {
    if (d.axis === "row") {
      const ah = box.height - GAP;
      tile.row = T.util.clamp((e.clientY - box.top - GAP / 2) / ah, MIN_SHARE, 1 - MIN_SHARE);
      return;
    }
    const aw = box.width - GAP * (tile.cols.length - 1);
    const before = tile.cols.slice(0, d.index).reduce((a, b) => a + b, 0);
    const pair = tile.cols[d.index] + tile.cols[d.index + 1];
    const edge = (e.clientX - box.left - d.index * GAP - GAP / 2) / aw;
    const left = T.util.clamp(edge - before, MIN_SHARE, pair - MIN_SHARE);
    tile.cols[d.index] = left;
    tile.cols[d.index + 1] = pair - left;
  }

  function startDrag(e, d) {
    const tile = S.get().tile;
    if (!tile || e.button !== 0) return;
    e.preventDefault();
    const box = document.getElementById("content").getBoundingClientRect();
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    drag = { d, tile: JSON.parse(JSON.stringify(tile)), box, el, id: e.pointerId };
    el.classList.add("drag");
  }

  function moveDrag(e) {
    if (!drag || e.pointerId !== drag.id) return;
    dragTo(drag.tile, drag.d, e, drag.box);
    S.get().tile = drag.tile;
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(() => { render(); if (drag) send(drag.tile); });
  }

  function endDrag(e) {
    if (!drag || e.pointerId !== drag.id) return;
    cancelAnimationFrame(raf);
    send(drag.tile);
    drag.el.classList.remove("drag");
    drag = null;
    render();
  }

  function reset(d) {
    const tile = S.get().tile;
    if (!tile) return;
    const n = tile.cols.length;
    if (d.axis === "row") tile.row = 0.5;
    else tile.cols = tile.cols.map(() => 1 / n);
    send(tile);
    render();
  }

  function divider(d) {
    const el = h("div", { class: "tile-div " + d.axis, title: "Arraste para redimensionar. Duplo clique restaura." });
    el.addEventListener("pointerdown", (e) => startDrag(e, d));
    el.addEventListener("pointermove", moveDrag);
    el.addEventListener("pointerup", endDrag);
    el.addEventListener("pointercancel", endDrag);
    el.addEventListener("dblclick", () => reset(d));
    place(el, d.x, d.y, d.w, d.h);
    return el;
  }

  /* Draws the dividers and the focused tile's frame for the tile set on screen (none when not tiled). */
  function render() {
    const content = document.getElementById("content");
    if (!content) return;
    wireDrop(content);
    if (!layer) {
      layer = h("div", { id: "tile-layer", "aria-hidden": "true" });
      content.appendChild(layer);
      new ResizeObserver(() => render()).observe(content);
    }
    const tile = S.get().tile;
    if (drag && tile && tile !== drag.tile) return;
    if (!tile || tile.ids.length < 2) {
      if (layer.childElementCount) layer.replaceChildren();
      return;
    }
    layer.replaceChildren();
    const w = content.clientWidth, hgt = content.clientHeight;
    const active = S.activeTab();
    rects(tile, w, hgt).filter((r) => active && r.id === active.id).forEach((r) => {
      const f = h("div", { class: "tile-frame" });
      place(f, r.x - FRAME, r.y - FRAME, r.w + FRAME * 2, r.h + FRAME * 2);
      layer.appendChild(f);
    });
    dividers(tile, w, hgt).forEach((d) => layer.appendChild(divider(d)));
  }

  T.tiling = { toggle, arrange, untile, isPicked, prune, render, rects, saveLayout, applyLayout, deleteLayout, apply, drop };
})((window.T = window.T || {}));
