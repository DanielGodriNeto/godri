/* Page thumbnails for the hover card and the Ctrl+Tab cycler. The core sends a
   page picture (onThumb); it is shrunk here and kept in memory only, capped. */
(function (T) {
  "use strict";
  const S = T.store, U = T.util;
  const MAX = 40, WIDTH = 288, MAX_HEIGHT = 200;
  const cache = new Map(); // tab id -> { host, url }  (Map order = least recently set first)

  function remember(id, host, url) {
    cache.delete(id);
    cache.set(id, { host, url });
    while (cache.size > MAX) cache.delete(cache.keys().next().value);
    subs.forEach((fn) => fn(id));
  }

  function shrink(img) {
    const scale = Math.min(1, WIDTH / img.naturalWidth);
    const c = document.createElement("canvas");
    c.width = Math.max(1, Math.round(img.naturalWidth * scale));
    c.height = Math.max(1, Math.min(MAX_HEIGHT, Math.round(img.naturalHeight * scale)));
    c.getContext("2d").drawImage(img, 0, 0, c.width, c.height);
    return c.toDataURL("image/jpeg", 0.6);
  }

  function onThumb(id, dataUrl) {
    const tab = S.get().tabs.find((t) => t.id === id);
    if (!tab || tab.private || tab.agent || typeof dataUrl !== "string" || !dataUrl.startsWith("data:image/")) return;
    const img = new Image();
    img.onload = () => { if (img.naturalWidth > 0) remember(id, U.host(tab.url), shrink(img)); };
    img.src = dataUrl;
  }

  /* The thumbnail of a tab, only while the tab is still on the same site. Private and agent tabs have none. */
  function get(tab) {
    if (!tab || tab.private || tab.agent) return null;
    const t = cache.get(tab.id);
    return t && t.host === U.host(tab.url) ? t.url : null;
  }

  const subs = new Set();
  function init() {
    S.subscribe((s) => {
      const live = new Set(s.tabs.filter((t) => !t.private && !t.agent).map((t) => t.id));
      for (const id of Array.from(cache.keys())) if (!live.has(id)) cache.delete(id);
    });
  }

  T.thumbs = { init, onThumb, get, size: () => cache.size, subscribe: (fn) => subs.add(fn), MAX };
})((window.T = window.T || {}));
