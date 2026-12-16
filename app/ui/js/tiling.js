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
  let picked = [];
  let layer = null, drag = null, raf = 0;

  const isPicked = (id) => picked.includes(id);
  const isTiled = () => S.get().tabs.some((t) => t.tiled);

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

  T.tiling = { toggle, arrange, untile, isPicked, isTiled, prune, render, rects, saveLayout, applyLayout, deleteLayout };
})((window.T = window.T || {}));
