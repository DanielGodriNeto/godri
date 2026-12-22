(function (T) {
  "use strict";
  const { h } = T.dom, S = T.store;
  const DELAY = 400;
  let card = null, timer = 0, leave = 0, release = null, curEl = null;

  function hide() {
    clearTimeout(timer);
    clearTimeout(leave);
    curEl = null;
    if (card) { card.remove(); card = null; }
    if (release) { release(); release = null; }
  }

  /* Card sits beside a side list (toward the page) or below/above a bar (toward the page). */
  function place(el, vertical) {
    const r = el.getBoundingClientRect();
    const w = card.offsetWidth, ht = card.offsetHeight;
    const right = S.settings().tabPosition === "right", bottom = S.settings().tabPosition === "bottom";
    let left = vertical ? (right ? r.left - w - 4 : r.right + 4) : r.left;
    let top = vertical ? r.top : (bottom ? r.top - ht - 4 : r.bottom + 4);
    left = Math.max(4, Math.min(left, innerWidth - w - 4));
    top = Math.max(4, Math.min(top, innerHeight - ht - 4));
    card.style.left = left + "px";
    card.style.top = top + "px";
  }

  function show(el) {
    const t = S.get().tabs.find((x) => String(x.id) === el.dataset.id);
    if (!t) return;
    const state = t.hibernated ? " (hibernada)" : "";
    const isNew = !card;
    if (card) card.remove();
    if (release) release();
    const shot = T.thumbs.get(t);
    card = h("div", { class: "hovercard", role: "tooltip" },
      shot ? h("img", { class: "hc-img", src: shot, alt: "" }) : null,
      h("div", { class: "hc-t" }, (t.title || t.url) + state),
      t.engine !== "internal" ? h("div", { class: "hc-u" }, t.url) : null);
    if (!isNew) card.style.animation = "none"; // moving between tabs: no replay
    document.getElementById("overlay-root").appendChild(card);
    place(el, !!el.closest("#vtabs"));
    release = T.layout.holdWhile(card);
    if (!shot && !t.private && !t.agent && t.engine === "chromium" && !t.hibernated) T.ipc.send("tab_thumbnail", { id: t.id });
  }

  function refresh(id) {
    if (!card || !curEl || !curEl.isConnected || String(id) !== curEl.dataset.id) return;
    show(curEl);
  }

  function onOver(e) {
    const el = e.target.closest && e.target.closest(".tab");
    if (!el || !el.dataset.id) return;
    clearTimeout(leave);
    if (el === curEl) return;
    clearTimeout(timer);
    curEl = el;
    if (card) show(el);
    else timer = setTimeout(() => { if (curEl === el && el.isConnected) show(el); }, DELAY);
  }

  function onOut(e) {
    const el = e.target.closest && e.target.closest(".tab");
    if (!el || (e.relatedTarget && el.contains(e.relatedTarget))) return;
    clearTimeout(timer);
    leave = setTimeout(hide, 60); // grace period so moving to a neighbour tab keeps the card
  }

  function init() {
    for (const id of ["tabbar", "stackbar", "vtabs"]) {
      const bar = document.getElementById(id);
      bar.addEventListener("pointerover", onOver);
      bar.addEventListener("pointerout", onOut);
      bar.addEventListener("pointerdown", hide);
      bar.addEventListener("dragstart", hide);
      bar.addEventListener("wheel", hide, { passive: true });
    }
    window.addEventListener("blur", hide);
    if (T.thumbs && T.thumbs.subscribe) T.thumbs.subscribe(refresh);
  }

  T.hovercard = { init, hide };
})((window.T = window.T || {}));
