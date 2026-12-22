(function (T) {
  "use strict";
  const { h } = T.dom;
  const failed = new Set();

  function tile(title, url) {
    return h("span", { class: "fav", style: { background: T.util.tileColor(T.util.host(url) || title) } }, T.util.letter(title, url));
  }

  /* Favicon from DuckDuckGo (only when remoteFavicons is on), with a letter tile fallback. Internal pages get the Godri mark.
     Only an explicit priv === false may ask the icon service; a missing flag gets the letter tile (fails closed).
     So does any host open in a private tab, whatever list the caller took the address from. */
  function make(url, title, size, priv) {
    const px = ((size || 16) / 16) + "rem";
    let el;
    if (T.util.isInternal(url)) {
      el = h("span", { class: "fav", style: { background: "linear-gradient(135deg,var(--servo) 50%,var(--chromium) 50%)" } });
    } else {
      const host = T.util.host(url);
      const remote = (T.store.settings() || {}).remoteFavicons === true;
      const openInPrivate = () => T.store.get().tabs.some((t) => t.private && T.util.host(t.url) === host);
      if (!host || !remote || priv !== false || failed.has(host) || openInPrivate()) el = tile(title, url);
      else {
        el = h("span", { class: "fav", style: { background: "transparent" } });
        const img = h("img", { src: "https://icons.duckduckgo.com/ip3/" + host + ".ico", alt: "", loading: "lazy", draggable: false });
        img.addEventListener("error", () => { failed.add(host); el.replaceWith(restyle(tile(title, url), px)); });
        el.appendChild(img);
      }
    }
    return restyle(el, px);
  }

  function restyle(el, px) { el.style.width = px; el.style.height = px; return el; }

  T.favicon = { make };
})((window.T = window.T || {}));
