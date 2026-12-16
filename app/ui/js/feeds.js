/* Feed panel (RSS/Atom): subscriptions, unread items and the "assinar esta página" flow
   (docs/IPC.md, feeds_get / feed_* / onFeeds / onFeedCandidates).
   Everything in a feed is untrusted text from the network. It reaches the DOM only through text nodes
   (dom.js h/append), never as HTML, and an item opens only when its link is http(s). */
(function (T) {
  "use strict";
  const { h, mount } = T.dom;
  const send = (c, f) => T.ipc.send(c, f);

  let data = { feeds: [], items: [], unread: 0, busy: false };
  let filter = null;          // feed id, or null for all
  let found = null;           // candidates the active page announced, shown until used
  let asked = false;          // the user asked for the detection and expects an answer
  let root, bar, candEl, listEl;

  const webLink = (u) => typeof u === "string" && /^https?:\/\//.test(u);
  const feedOf = (id) => data.feeds.find((f) => f.id === id);

  function when(t) {
    if (!t) return "";
    const s = Math.max(0, Date.now() / 1000 - t);
    if (s < 3600) return Math.max(1, Math.round(s / 60)) + " min";
    if (s < 86400) return Math.round(s / 3600) + " h";
    if (s < 86400 * 30) return Math.round(s / 86400) + " d";
    return new Date(t * 1000).toLocaleDateString();
  }

  /* ---------- actions ---------- */
  function subscribe(url) { send("feed_add", { url }); }

  async function addByAddress() {
    const r = await T.dialog.ask({ title: "Assinar um feed", fields: [{ key: "url", label: "Endereço do feed (https://)", placeholder: "https://exemplo.com/feed.xml" }], ok: "Assinar" });
    if (r && r.url) subscribe(r.url);
  }

  function detect() { asked = true; send("feed_detect"); }

  function refresh() { send("feed_refresh"); }

  function markAll() { send("feed_read", filter == null ? {} : { feed: filter }); }

  async function removeFeed(f) {
    const ok = await T.dialog.confirm({ title: "Cancelar assinatura", text: "Parar de seguir \"" + f.title + "\"?", ok: "Cancelar assinatura" });
    if (!ok) return;
    if (filter === f.id) filter = null;
    send("feed_remove", { id: f.id });
  }

  function openItem(it, e) {
    if (!it.read) send("feed_read", { feed: it.feed, key: it.key });
    if (webLink(it.url)) T.actions.navigate(it.url, !!(e && (e.ctrlKey || e.button === 1)));
  }

  /* ---------- painting ---------- */
  function paintBar() {
    const sel = h("select", { class: "field fd-filter", "aria-label": "Mostrar itens de" },
      h("option", { value: "" }, "Todos os feeds" + (data.unread ? " (" + data.unread + ")" : "")),
      data.feeds.map((f) => h("option", { value: String(f.id) }, f.title + (f.unread ? " (" + f.unread + ")" : "") + (f.failed ? " — falhou" : ""))));
    sel.value = filter == null ? "" : String(filter);
    sel.addEventListener("change", () => { filter = sel.value === "" ? null : Number(sel.value); paintList(); paintBar(); });
    const cur = filter == null ? null : feedOf(filter);
    mount(bar,
      h("div", { class: "row" },
        h("button", { class: "btn sm", "data-act": "detect", onClick: detect }, T.icon("rss", 14), "Assinar esta página"),
        h("button", { class: "btn sm", "data-act": "add", onClick: addByAddress }, T.icon("plus", 14), "Endereço…")),
      data.feeds.length ? h("div", { class: "row" }, sel,
        cur ? h("button", { class: "ibtn sm", title: "Cancelar a assinatura de " + cur.title, "aria-label": "Cancelar a assinatura", "data-act": "remove", onClick: () => removeFeed(cur) }, T.icon("trash", 14)) : null) : null);
  }

  function paintCandidates() {
    const list = found || [];
    candEl.hidden = !list.length;
    mount(candEl, list.length ? [
      h("div", { class: "fd-cand-t" }, "Feeds desta página"),
      list.map((c) => h("div", { class: "fd-cand" },
        h("span", { class: "fd-cand-n", title: c.url }, c.title || c.url),
        c.subscribed ? h("span", { class: "fd-sub" }, "Assinado") : h("button", { class: "btn primary sm", "data-act": "subscribe", onClick: () => subscribe(c.url) }, "Assinar"))),
    ] : null);
  }

  function paintList() {
    const items = data.items.filter((i) => filter == null || i.feed === filter);
    if (!data.feeds.length) {
      return mount(listEl, h("div", { class: "empty fd-empty" }, h("div", { class: "empty-art" }, T.icon("rss", 40)), h("b", null, "Nenhum feed ainda"),
        h("p", null, "Abra um site com feed RSS ou Atom e use \"Assinar esta página\". Os itens ficam só neste computador.")));
    }
    if (!items.length) {
      return mount(listEl, h("div", { class: "fd-none" }, data.busy ? "Lendo os feeds…" : "Nenhum item neste feed."));
    }
    mount(listEl, items.map((it) => {
      const f = feedOf(it.feed);
      const meta = [f ? f.title : "", when(it.time)].filter(Boolean).join(" · ");
      const el = h("div", { class: "li fd-item" + (it.read ? "" : " unread"), role: "button", tabindex: 0, title: webLink(it.url) ? it.url : null },
        h("span", { class: "fd-dot", "aria-hidden": "true" }),
        h("div", { class: "li-main" },
          h("span", { class: "li-t" }, it.title || it.url),
          meta ? h("span", { class: "li-s" }, meta) : null,
          it.summary ? h("span", { class: "fd-sum" }, it.summary) : null));
      el.addEventListener("click", (e) => openItem(it, e));
      el.addEventListener("auxclick", (e) => { if (e.button === 1) { e.preventDefault(); openItem(it, e); } });
      el.addEventListener("keydown", (e) => { if (e.key === "Enter" && e.target === el) openItem(it, e); });
      return el;
    }));
  }

  function paint() {
    if (!root) return;
    paintBar();
    paintCandidates();
    paintList();
  }

  /* ---------- from the core ---------- */
  function onFeeds(d) {
    if (!d || !Array.isArray(d.feeds) || !Array.isArray(d.items)) return;
    data = { feeds: d.feeds, items: d.items, unread: Number(d.unread) || 0, busy: !!d.busy };
    if (filter != null && !feedOf(filter)) filter = null;
    if (found) found = found.map((c) => Object.assign({}, c, { subscribed: data.feeds.some((f) => f.url === c.url) }));
    if (T.panels && T.panels.render) T.panels.render(); else paint();
  }

  function onCandidates(d) {
    const list = d && Array.isArray(d.feeds) ? d.feeds : [];
    found = list.length ? list : null;
    if (asked && !list.length) T.toast.show("Esta página não anuncia nenhum feed.");
    asked = false;
    if (T.panels && T.panels.render) T.panels.render(); else paint();
  }

  function build() {
    if (root) { paint(); return root; }
    bar = h("div", { class: "fd-bar" });
    candEl = h("div", { class: "fd-cands", hidden: true });
    listEl = h("div", { class: "fd-list", role: "list", "aria-label": "Itens dos feeds" });
    root = h("div", { class: "fd" }, bar, candEl, listEl);
    paint();
    return root;
  }

  T.feeds = { build, onFeeds, onCandidates, detect, refresh, markAll, unread: () => data.unread, busy: () => data.busy };
})((window.T = window.T || {}));
