/* Reader view: draws the article the core extracted (docs/IPC.md, onReader). Everything is built
   with textContent; the only URLs used are https images the core already checked. */
(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store;
  const SIZES = [0.9375, 1, 1.125, 1.25, 1.4375];
  const articles = new Map();
  let root, drawn = null;
  let prefs = { size: 3, serif: true };

  function loadPrefs() {
    const raw = T.uiState.get("reader", null);
    const out = { size: 3, serif: true };
    if (raw && typeof raw === "object") {
      out.size = Number.isFinite(Number(raw.size)) ? Math.round(Number(raw.size)) : 3;
      out.serif = raw.serif !== false;
    }
    out.size = T.util.clamp(out.size, 0, SIZES.length - 1);
    return out;
  }
  const save = () => { T.uiState.set("reader", prefs); };

  function onReader(id, article) {
    articles.set(id, article);
    drawn = null;
    T.content.render();
  }

  /* True when this tab should show the reader: the core says so and the text is here. */
  const has = (tab) => !!(tab && tab.reader && articles.has(tab.id));

  function prune() {
    const on = new Set(S.get().tabs.filter((t) => t.reader).map((t) => t.id));
    for (const id of Array.from(articles.keys())) if (!on.has(id)) articles.delete(id);
  }

  function block(b) {
    if (b.t === "h2") return h("h2", null, b.x);
    if (b.t === "h3") return h("h3", null, b.x);
    if (b.t === "li") return h("p", { class: "rd-li" }, b.x);
    if (b.t === "quote") return h("blockquote", null, b.x);
    if (b.t === "pre") return h("pre", null, b.x);
    if (b.t === "img") return h("img", { src: b.src, alt: b.alt, loading: "lazy", referrerPolicy: "no-referrer" });
    return h("p", null, b.x);
  }

  function tools() {
    const step = (d) => () => { prefs.size = T.util.clamp(prefs.size + d, 0, SIZES.length - 1); save(); style(); };
    const face = () => { prefs.serif = !prefs.serif; save(); style(); };
    return h("div", { class: "rd-tools" },
      h("button", { class: "rd-btn", title: "Diminuir texto", "aria-label": "Diminuir texto", onClick: step(-1) }, T.icon("textSmaller", 16)),
      h("button", { class: "rd-btn", title: "Aumentar texto", "aria-label": "Aumentar texto", onClick: step(1) }, T.icon("textLarger", 16)),
      h("button", { class: "rd-btn", title: "Trocar a fonte do texto", "aria-label": "Trocar a fonte do texto", onClick: face }, prefs.serif ? "Serif" : "Sans"),
      h("button", { class: "rd-exit", onClick: () => T.ipc.send("reader", { on: false }) }, "Sair da leitura"));
  }

  function style() {
    root.style.setProperty("--rd-size", SIZES[prefs.size] + "rem");
    root.dataset.face = prefs.serif ? "serif" : "sans";
  }

  function syncPrefs() { prefs = loadPrefs(); }

  function build() {
    syncPrefs();
    root = h("article", { class: "reader", tabindex: "-1", "aria-label": "Modo leitura" });
    style();
    return root;
  }

  function update(tab) {
    const a = articles.get(tab.id);
    if (!a || drawn === a) return;
    drawn = a;
    syncPrefs();
    const meta = [a.site, a.byline, a.minutes + " min de leitura"].filter(Boolean).join(" · ");
    mount(root, h("div", { class: "rd-bar" }, h("span", { class: "rd-src ellipsis" }, T.util.host(tab.url)), tools()),
      h("div", { class: "rd-page", lang: a.lang || null },
        h("h1", null, a.title || tab.title || tab.url),
        h("p", { class: "rd-meta" }, meta),
        a.blocks.map(block)));
    root.scrollTop = 0;
  }

  function toggle() {
    const t = S.activeTab();
    if (!t || T.util.isInternal(t.url)) return T.toast.show("Páginas internas não têm modo leitura");
    T.ipc.send("reader");
  }

  T.reader = { build, update, has, prune, onReader, toggle };
})((window.T = window.T || {}));
