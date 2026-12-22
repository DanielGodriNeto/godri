/* Spatial keyboard navigation for Chromium pages: Shift+arrows focus the nearest element in
   that direction by geometry (getBoundingClientRect). Runs as an isolated IIFE over the DOM:
   no page globals are read or written for data, no messages leave the page, and synthetic
   events are ignored. Text fields (input, textarea, contenteditable and select) keep their
   own Shift+arrow behavior. Injected by app/src/spatial_nav.rs when the setting is on. */
(function () {
  "use strict";
  var G = "__godriSpatialNav";
  var existing = window[G];
  if (existing && typeof existing.off === "function") return;

  var FOCUSABLE = 'a[href],area[href],button,input,select,textarea,summary,iframe,[tabindex],[contenteditable],[role="link"],[role="button"],[role="checkbox"],[role="menuitem"]';
  var DIRS = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
  var active = true;

  function editable(el) {
    if (!el || el.nodeType !== 1) return false;
    if (el.isContentEditable) return true;
    var tag = el.tagName;
    if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
    var attr = el.getAttribute && el.getAttribute("contenteditable");
    return attr !== null && attr !== "false";
  }

  function visible(el) {
    if (el.disabled === true) return false;
    if (el.getAttribute("aria-disabled") === "true") return false;
    if (el.hidden) return false;
    if (el.getAttribute("aria-hidden") === "true") return false;
    if (el.hasAttribute && el.hasAttribute("inert")) return false;
    if (typeof el.closest === "function" && el.closest("[inert]")) return false;
    if (el.hasAttribute && el.hasAttribute("tabindex") && el.tabIndex < 0) return false;
    var r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  }

  function gap(pos, lo, hi) {
    if (pos < lo) return lo - pos;
    if (pos > hi) return pos - hi;
    return 0;
  }

  function findNeighbor(doc, current, dir) {
    var a = current.getBoundingClientRect();
    var acx = (a.left + a.right) / 2;
    var acy = (a.top + a.bottom) / 2;
    var list = doc.querySelectorAll(FOCUSABLE);
    var best = null;
    var bestScore = Infinity;
    for (var i = 0; i < list.length; i++) {
      var el = list[i];
      if (el === current || !visible(el)) continue;
      var r = el.getBoundingClientRect();
      var cx = (r.left + r.right) / 2;
      var cy = (r.top + r.bottom) / 2;
      var dx = cx - acx;
      var dy = cy - acy;
      var primary, perp;
      if (dir === "right") {
        if (dx <= 0.5) continue;
        primary = dx;
        perp = gap(acy, r.top, r.bottom);
      } else if (dir === "left") {
        if (dx >= -0.5) continue;
        primary = -dx;
        perp = gap(acy, r.top, r.bottom);
      } else if (dir === "down") {
        if (dy <= 0.5) continue;
        primary = dy;
        perp = gap(acx, r.left, r.right);
      } else if (dir === "up") {
        if (dy >= -0.5) continue;
        primary = -dy;
        perp = gap(acx, r.left, r.right);
      } else {
        continue;
      }
      var score = primary + perp * 2;
      if (score < bestScore) {
        bestScore = score;
        best = el;
      }
    }
    return best;
  }

  function handleKey(e) {
    if (!active || !e || e.isTrusted !== true) return false;
    if (!e.shiftKey || e.ctrlKey || e.altKey || e.metaKey) return false;
    var dir = DIRS[e.key];
    if (!dir) return false;
    var doc = document;
    if (editable(e.target) || editable(doc.activeElement)) return false;
    var cur = doc.activeElement;
    if (!cur || cur === doc.body || cur === doc.documentElement || typeof cur.getBoundingClientRect !== "function") return false;
    var target = findNeighbor(doc, cur, dir);
    if (!target) return false;
    if (typeof e.preventDefault === "function") e.preventDefault();
    target.focus();
    return true;
  }

  function off() {
    if (!active) return;
    active = false;
    document.removeEventListener("keydown", listener, true);
    try { delete window[G]; } catch (_) { window[G] = undefined; }
  }

  function listener(e) { handleKey(e); }

  document.addEventListener("keydown", listener, true);
  var api = { off: off };
  try {
    Object.defineProperty(window, G, { configurable: true, value: api });
  } catch (_) {
    window[G] = api;
  }
  if (window.__godriSpatialTestHook) {
    window.__godriSpatialTest = { handleKey: handleKey, findNeighbor: findNeighbor, editable: editable, off: off, isActive: function () { return active; } };
  }
})();
