(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store, U = T.util;
  const BGS = [["default", "Liso"], ["brasa", "Brasa"], ["mar", "Mar"], ["duo", "Duo"], ["grade", "Grade"], ["koi", "Koi"]];
  const slots = {};
  let root = null, sheetOpen = false, clockTimer = 0;
  const wx = { city: "", status: "idle", data: null, place: "", at: 0 };

  const sp = () => S.settings().startPage;
  const groupOf = (it) => it.group || sp().groups[0];

  /* ---------- skeleton ---------- */
  function build() {
    const search = h("input", { type: "text", placeholder: "Pesquisar na web ou digitar um endereço", "aria-label": "Pesquisar", spellcheck: false });
    S.registerTabField(() => { search.value = ""; });
    search.addEventListener("keydown", (e) => { if (e.key === "Enter" && search.value.trim()) { T.actions.navigate(search.value.trim(), e.altKey); search.value = ""; } });
    slots.search = h("div", { class: "st-search" }, T.icon("search", 18), search);
    slots.priv = h("div");
    slots.tabs = h("div");
    slots.dial = h("div", { class: "dial" });
    slots.widgets = h("div", { class: "widgets" });
    slots.foot = h("div", { class: "st-foot" });
    slots.sheet = h("div", { class: "qs-slot" });
    const gear = h("button", { class: "ibtn st-gear", title: "Ajustes rápidos da página inicial", "aria-label": "Ajustes rápidos da página inicial", onClick: toggleSheet }, T.icon("sliders", 16));
    root = h("div", { class: "start" }, gear, slots.tabs, slots.priv, slots.search, slots.dial, slots.widgets, slots.foot, slots.sheet);
    document.addEventListener("visibilitychange", () => { if (!document.hidden) update(); });
    return root;
  }

  /* Repaints the clock widget exactly when the minute changes, and only while visible. */
  function scheduleClock() {
    clearTimeout(clockTimer);
    clockTimer = 0;
    if (!root || !root.isConnected || document.hidden || !sp().showClock) return;
    clockTimer = setTimeout(update, 60000 - (Date.now() % 60000) + 5);
  }

  function quickButtons() {
    const q = (icon, label, id) => h("button", { class: "ibtn", title: label, "aria-label": label, onClick: () => T.actions.togglePanel(id) }, T.icon(icon, 16));
    return h("div", { class: "st-quick" }, q("bookmark", "Favoritos", "bookmarks"), q("history", "Histórico", "history"), q("note", "Notas", "notes"));
  }

  /* ---------- patching ---------- */
  function patch(name, key, builder) {
    const s = slots[name];
    if (s.__key === key) return;
    s.__key = key;
    mount(s, builder());
  }

  /* Cheap signature of the dial state: avoids serializing the whole speed dial (and folders) on every update. */
  function dialKey() {
    const p = sp();
    let h = (2166136261 ^ p.groups.length ^ dialLimit) >>> 0;
    const mix = (s) => { for (let i = 0; i < s.length; i++) h = (h ^ s.charCodeAt(i)) >>> 0, h = Math.imul(h, 16777619) >>> 0; };
    mix(S.ui.startGroup || "");
    for (const g of p.groups) mix("\u0001" + g);
    for (const it of p.speedDial) {
      mix("\u0002" + (it.title || "") + "\u0003" + (it.url || "") + "\u0003" + (it.group || ""));
      if (it.folder) for (const c of it.items || []) mix("\u0004" + (c.title || "") + "\u0003" + (c.url || ""));
    }
    return p.speedDial.length + ":" + dialLimit + ":" + h;
  }

  function update() {
    if (!root) return;
    const p = sp();
    const bg = p.background || "default";
    applyBg(bg);
    if (colsKey !== p.columns) { colsKey = p.columns; root.style.setProperty("--cols", String(p.columns)); }
    const hideSearch = p.showSearch === false;
    if (searchHidden !== hideSearch) { searchHidden = hideSearch; slots.search.hidden = hideSearch; }
    patch("sheet", sheetOpen ? T.startSheet.stateKey() : "", () => (sheetOpen ? T.startSheet.build(toggleSheet) : null));
    const priv = !!(S.activeTab() && S.activeTab().private);
    root.dataset.private = priv ? "1" : "0";
    patch("priv", priv ? "on" : "", () => (priv ? privNote() : null));
    const dk = dialKey();
    patch("tabs", dk, groupTabs);
    patch("dial", dk, dial);
    updateWidgets();
    patch("foot", [p.showClock, p.showWeather, p.showStats, p.showBookmarks, p.showHistory, S.settings().showTechDetails].join(), foot);
    scheduleClock();
  }
  let colsKey = null, searchHidden = null, bgKey = null;

  /* ---------- speed dial ---------- */
  function currentGroup() {
    const g = sp().groups;
    return g.includes(S.ui.startGroup) ? S.ui.startGroup : g[0];
  }

  function groupTabs() {
    const cg = currentGroup();
    const tabs = sp().groups.map((g) => h("button", { class: "dial-tab", role: "tab", "aria-selected": String(g === cg), onClick: () => { S.ui.startGroup = g; update(); }, onContextMenu: (e) => { e.preventDefault(); groupMenu(g, e); } }, g));
    return h("div", { class: "dial-head", role: "tablist" }, tabs,
      h("button", { class: "ibtn", title: "Novo grupo de atalhos", "aria-label": "Novo grupo de atalhos", onClick: addGroup }, T.icon("plus", 16)),
      h("span", { class: "dial-gap" }), quickButtons());
  }

  /* Only a window of the group's shortcuts is mounted; the rest loads on demand. */
  const DIAL_PAGE = 120;
  let dialLimit = DIAL_PAGE;

  function dial() {
    const cg = currentGroup();
    const all = [];
    sp().speedDial.forEach((it, i) => { if (groupOf(it) === cg) all.push({ it, i }); });
    const shown = all.slice(0, dialLimit);
    const out = shown.map((x) => tile(x.it, x.i));
    if (all.length > shown.length) out.push(h("button", { class: "btn sm dial-more", style: { gridColumn: "1/-1", justifySelf: "center", marginTop: "8px" }, onClick: () => { dialLimit += DIAL_PAGE; update(); } }, "Mostrar mais (" + (all.length - shown.length) + ")"));
    return out;
  }

  /* ---------- folders: drop a tile on another to make a folder, drop on a folder to add ---------- */
  const DEFAULT_FOLDER_NAME = "Pasta";
  const plain = (it) => ({ title: it.title, url: it.url });

  /* Moves tile `from` onto tile `to` in `list` (the settings draft). A folder cannot go inside a folder. */
  function mergeTiles(list, from, to) {
    const a = list[from], b = list[to];
    if (from === to || !a || !b || a.folder) return;
    if (b.folder) b.items.push(plain(a));
    else list[to] = { title: DEFAULT_FOLDER_NAME, folder: true, group: b.group, items: [plain(b), plain(a)] };
    list.splice(from, 1);
  }

  /* Takes item `j` out of folder `i` and puts it back among the tiles; a folder with one tile left dissolves. */
  function releaseFromFolder(list, i, j) {
    const folder = list[i];
    const [out] = folder.items.splice(j, 1);
    const spare = Object.assign({}, out, { group: folder.group });
    if (folder.items.length === 1) list.splice(i, 1, Object.assign({}, folder.items[0], { group: folder.group }), spare);
    else if (!folder.items.length) list.splice(i, 1, spare);
    else list.splice(i + 1, 0, spare);
  }

  let dragFrom = null;

  function folderTile(it, i) {
    const minis = it.items.slice(0, 4).map((x) => T.favicon.make(x.url, x.title, 14, false));
    return h("a", Object.assign(dropProps(i), { class: "tile folder", href: "#", title: it.title, onClick: (e) => { e.preventDefault(); openFolder(i); } }),
      h("span", { class: "fgrid" }, minis), h("span", { class: "tl ellipsis" }, it.title),
      h("span", { class: "tools" },
        mini("edit", "Renomear pasta", () => renameFolder(i)),
        mini("close", "Remover pasta", () => removeTile(i))));
  }

  function dropProps(i) {
    return {
      draggable: true,
      onDragStart: (e) => { dragFrom = i; e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", String(i)); },
      onDragEnd: () => { dragFrom = null; document.querySelectorAll(".tile.drop").forEach((n) => n.classList.remove("drop")); },
      onDragOver: (e) => { if (dragFrom == null || dragFrom === i) return; e.preventDefault(); e.currentTarget.classList.add("drop"); },
      onDragLeave: (e) => e.currentTarget.classList.remove("drop"),
      onDrop: (e) => {
        e.preventDefault();
        const from = dragFrom;
        dragFrom = null;
        if (from == null) return;
        S.updateSettings((s) => mergeTiles(s.startPage.speedDial, from, i));
      },
    };
  }

  async function renameFolder(i) {
    const r = await T.dialog.ask({ title: "Renomear pasta", ok: "Salvar", fields: [{ key: "name", label: "Nome", value: sp().speedDial[i].title }] });
    if (r) S.updateSettings((s) => { s.startPage.speedDial[i].title = r.name; });
  }

  function openFolder(i) {
    const folder = sp().speedDial[i];
    const body = h("div", { class: "dial folder-body" }, folder.items.map((x, j) =>
      h("a", { class: "tile", href: "#", title: x.url, onClick: (e) => { e.preventDefault(); close(); T.actions.navigate(x.url, e.ctrlKey); } },
        T.favicon.make(x.url, x.title, 28, false), h("span", { class: "tl ellipsis" }, x.title),
        h("span", { class: "tools" }, mini("close", "Tirar da pasta", () => { close(); S.updateSettings((s) => releaseFromFolder(s.startPage.speedDial, i, j)); })))));
    const close = T.dialog.open(folder.title, body);
  }

  function tile(it, i) {
    if (it.folder) return folderTile(it, i);
    const a = h("a", Object.assign(dropProps(i), { class: "tile", href: "#", title: it.url, onClick: (e) => { e.preventDefault(); T.actions.navigate(it.url, e.ctrlKey); }, onAuxClick: (e) => { if (e.button === 1) { e.preventDefault(); T.actions.navigate(it.url, true); } } }),
      T.favicon.make(it.url, it.title, 48, false), h("span", { class: "tl ellipsis" }, it.title),
      h("span", { class: "tools" },
        mini("edit", "Editar", () => editTile(i)),
        mini("close", "Remover", () => removeTile(i))));
    return a;
  }

  function mini(icon, title, fn) {
    return h("button", { class: "ibtn sm", title, "aria-label": title, onClick: (e) => { e.preventDefault(); e.stopPropagation(); fn(); } }, T.icon(icon, 12));
  }

  async function editTile(i) {
    const cur = i == null ? { title: "", url: "" } : sp().speedDial[i];
    if (cur.folder) return renameFolder(i);
    const r = await T.dialog.ask({ title: i == null ? "Novo atalho" : "Editar atalho", ok: "Salvar", fields: [
      { key: "title", label: "Nome", value: cur.title, placeholder: "Ex.: Meu site" },
      { key: "url", label: "Endereço", value: cur.url, placeholder: "https://exemplo.com" }] });
    if (!r) return;
    const url = /^[a-z][a-z0-9+.-]*:\/\//i.test(r.url) ? r.url : "https://" + r.url;
    if (!r.url) return T.toast.show("Informe um endereço");
    S.updateSettings((s) => {
      const item = { title: r.title || U.host(url) || url, url, group: currentGroup() };
      if (i == null) s.startPage.speedDial.push(item); else s.startPage.speedDial[i] = Object.assign({}, s.startPage.speedDial[i], item);
    });
  }

  function removeTile(i) {
    S.updateSettings((s) => { s.startPage.speedDial.splice(i, 1); });
    T.toast.show("Atalho removido");
  }

  async function addGroup() {
    const r = await T.dialog.ask({ title: "Novo grupo de atalhos", ok: "Criar", fields: [{ key: "name", label: "Nome", placeholder: "Ex.: Trabalho" }] });
    if (!r || sp().groups.includes(r.name)) return;
    S.ui.startGroup = r.name;
    S.updateSettings((s) => { s.startPage.groups.push(r.name); });
  }

  function groupMenu(g, e) {
    T.menus.show([
      { label: "Renomear grupo…", icon: "edit", onClick: () => renameGroup(g) },
      { label: "Remover grupo", icon: "trash", danger: true, disabled: sp().groups.length < 2, onClick: () => removeGroup(g) },
    ], e.clientX, e.clientY);
  }

  async function renameGroup(g) {
    const r = await T.dialog.ask({ title: "Renomear grupo", ok: "Renomear", fields: [{ key: "name", label: "Nome", value: g }] });
    if (!r || r.name === g || sp().groups.includes(r.name)) return;
    S.ui.startGroup = r.name;
    S.updateSettings((s) => {
      const first = s.startPage.groups[0];
      s.startPage.speedDial.forEach((it) => { if ((it.group || first) === g) it.group = r.name; });
      s.startPage.groups = s.startPage.groups.map((x) => (x === g ? r.name : x));
    });
  }

  async function removeGroup(g) {
    const ok = await T.dialog.confirm({ title: "Remover grupo \"" + g + "\"", text: "Os atalhos dele vão para o primeiro grupo.", ok: "Remover" });
    if (!ok) return;
    S.ui.startGroup = null;
    S.updateSettings((s) => {
      const rest = s.startPage.groups.filter((x) => x !== g);
      s.startPage.speedDial.forEach((it) => { if ((it.group || s.startPage.groups[0]) === g) it.group = rest[0]; });
      s.startPage.groups = rest;
    });
  }

  /* ---------- widgets ---------- */
  const LIST_MAX = 6;
  const listKey = (list) => list.slice(0, LIST_MAX).map((x) => x.id + x.title + x.url).join("|");
  const statsKey = (st) => {
    let sv = 0, ch = 0;
    for (const t of st.tabs) { if (t.engine === "servo") sv++; else if (t.engine === "chromium") ch++; }
    return sv + ":" + ch + ":" + st.memory.hibernatedTabs + ":" + st.memory.appMB;
  };
  const weatherKey = () => [sp().city, wx.city, wx.status, wx.at, wx.place, wx.message || ""].join("|");

  /* Each widget has its own slot: a change in one widget (or an unrelated state update) never rebuilds the others. */
  function syncWidgets(items) {
    const box = slots.widgets;
    const prev = box.__items || [];
    const next = items.map((it) => {
      const old = prev.find((x) => x.id === it.id);
      return old && old.key === it.key ? old : { id: it.id, key: it.key, el: it.build() };
    });
    const keep = new Set(next.map((x) => x.el));
    for (const old of prev) if (!keep.has(old.el) && old.el.parentNode === box) box.removeChild(old.el);
    let cursor = box.firstChild;
    for (const it of next) {
      if (it.el === cursor) { cursor = cursor.nextSibling; continue; }
      box.insertBefore(it.el, cursor);
    }
    box.__items = next;
  }

  /* Short note shown only on a private new tab: what it protects and what still touches the disk. */
  function privNote() {
    return h("aside", { class: "st-priv-note", role: "note", "aria-label": "Nota de privacidade" },
      T.icon("lock", 18),
      h("div", null,
        h("b", null, "Aba privada"),
        h("p", null, "Esta aba não guarda histórico, cookies, dados de sites nem sugestões de busca. Ao fechar a última aba privada, nada dela fica no disco. Downloads continuam sendo salvos no disco.")));
  }

  function updateWidgets() {
    const p = sp(), st = S.get();
    if (p.showWeather && p.city) ensureWeather(p.city);
    const items = [];
    if (p.showBookmarks) {
      const bms = st.bookmarks.slice(-LIST_MAX).reverse();
      items.push({ id: "bookmarks", key: listKey(bms), build: () => listWidget("bookmark", "Favoritos", bms, "Nenhum favorito ainda. Use Ctrl+D numa página.", "bookmarks") });
    }
    if (p.showHistory) items.push({ id: "history", key: listKey(st.history), build: () => listWidget("history", "Recentes", st.history, "O histórico aparece aqui.", "history") });
    if (p.showClock) items.push({ id: "clock", key: new Date().toTimeString().slice(0, 5), build: clockWidget });
    if (p.showWeather) items.push({ id: "weather", key: weatherKey(), build: weatherWidget });
    if (p.showStats && S.settings().showTechDetails) items.push({ id: "stats", key: statsKey(st), build: statsWidget });
    if (!items.length) items.push({ id: "empty", key: "empty", build: () => h("div", { class: "empty", style: { gridColumn: "1/-1" } }, T.icon("grid", 24), h("b", null, "Nenhum widget ativo"), h("p", null, "Use \"+ Widget\" para adicionar.")) });
    syncWidgets(items);
  }

  /* Start-page list widget: the latest bookmarks or visited pages; a click opens, Ctrl+click opens in a new tab. */
  function listWidget(icon, title, items, emptyText, openPanel) {
    const rows = items.slice(0, LIST_MAX).map((x) => h("a", { class: "wl-row", href: "#", title: x.url,
      onClick: (e) => { e.preventDefault(); T.actions.navigate(x.url, e.ctrlKey); },
      onAuxClick: (e) => { if (e.button === 1) { e.preventDefault(); T.actions.navigate(x.url, true); } } },
      T.favicon.make(x.url, x.title, 16, false), h("span", { class: "ellipsis" }, x.title || x.url), h("span", { class: "wl-host ellipsis" }, U.host(x.url))));
    const all = h("button", { class: "ibtn sm", title: "Abrir painel", "aria-label": "Abrir painel de " + title, onClick: () => T.actions.togglePanel(openPanel) }, T.icon("chevR", 12));
    return h("section", { class: "wg wl" }, wgHead(icon, title, all), rows.length ? h("div", { class: "wl-list" }, rows) : h("div", { class: "sub" }, emptyText));
  }

  const wgHead = (icon, text, extra) => h("h3", null, T.icon(icon, 14), text, h("span", { class: "grow" }), extra || null);

  function clockWidget() {
    const d = new Date();
    return h("section", { class: "wg" }, wgHead("clock", "Relógio"),
      h("div", { class: "big num" }, d.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" })),
      h("div", { class: "sub" }, d.toLocaleDateString("pt-BR", { weekday: "long", day: "numeric", month: "long", year: "numeric" })));
  }

  function statsWidget() {
    const st = S.get(), tabs = st.tabs.filter((t) => t.engine !== "internal");
    const sv = tabs.filter((t) => t.engine === "servo").length, ch = tabs.filter((t) => t.engine === "chromium").length;
    const tot = Math.max(1, sv + ch);
    return h("section", { class: "wg" }, wgHead("bolt", "Godri"),
      h("div", { class: "split", role: "img", "aria-label": sv + " abas em Servo, " + ch + " em Chromium" },
        h("i", { style: { width: (sv / tot) * 100 + "%", background: "var(--servo)" } }), h("i", { style: { width: (ch / tot) * 100 + "%", background: "var(--chromium)" } })),
      h("div", { class: "row" }, h("span", null, "Servo"), h("b", null, sv)),
      h("div", { class: "row" }, h("span", null, "Chromium"), h("b", null, ch)),
      h("div", { class: "row" }, h("span", null, "Hibernadas"), h("b", null, st.memory.hibernatedTabs)),
      h("div", { class: "row" }, h("span", null, "Memória do app"), h("b", null, st.memory.appMB + " MB")));
  }

  function weatherWidget() {
    const city = sp().city;
    if (!city) return cityForm();
    ensureWeather(city);
    const edit = h("button", { class: "ibtn sm", title: "Trocar cidade", "aria-label": "Trocar cidade", onClick: () => editCity() }, T.icon("edit", 12));
    if (wx.status === "loading" || wx.city !== city) return h("section", { class: "wg" }, wgHead("cloud", "Clima · " + city, edit), h("div", { class: "sub" }, "Carregando…"));
    if (wx.status === "error") return h("section", { class: "wg" }, wgHead("cloud", "Clima · " + city, edit), h("div", { class: "sub" }, wx.message), h("div", null, h("button", { class: "btn sm", onClick: () => { wx.city = ""; wx.status = "idle"; update(); } }, "Tentar de novo")));
    const c = wx.data;
    return h("section", { class: "wg" }, wgHead("cloud", wx.place, edit),
      h("div", { class: "big num" }, Math.round(c.temperature_2m) + "°"),
      h("div", { class: "sub" }, "Sensação de " + Math.round(c.apparent_temperature) + "°"),
      h("div", { class: "row" }, h("span", null, "Vento"), h("b", null, Math.round(c.wind_speed_10m) + " km/h")),
      h("div", { class: "row" }, h("span", null, "Precipitação"), h("b", null, c.precipitation + " mm")));
  }

  function cityForm() {
    const input = h("input", { class: "field", placeholder: "Ex.: Salvador", "aria-label": "Cidade" });
    const save = () => { const v = input.value.trim(); if (v) S.updateSettings((s) => { s.startPage.city = v; }); };
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") save(); });
    return h("section", { class: "wg" }, wgHead("cloud", "Clima"), h("div", { class: "sub" }, "Mostre a temperatura da sua cidade."),
      h("div", { class: "inline" }, input, h("button", { class: "btn", onClick: save }, "Definir cidade")));
  }

  async function editCity() {
    const r = await T.dialog.ask({ title: "Cidade do clima", ok: "Salvar", fields: [{ key: "city", label: "Cidade", value: sp().city }] });
    if (r) S.updateSettings((s) => { s.startPage.city = r.city; });
  }

  function ensureWeather(city) {
    const fresh = wx.city === city && Date.now() - wx.at < 15 * 60 * 1000 && wx.status !== "idle";
    if (fresh || wx.status === "loading") return;
    wx.city = city; wx.status = "loading";
    fetchWeather(city).then((r) => Object.assign(wx, { status: "ok", data: r.data, place: r.place, at: Date.now() }))
      .catch((e) => Object.assign(wx, { status: "error", message: e.message || "Sem conexão com o Open-Meteo.", at: Date.now() }))
      .finally(update);
  }

  async function fetchWeather(city) {
    const g = await (await fetch("https://geocoding-api.open-meteo.com/v1/search?name=" + encodeURIComponent(city) + "&count=1")).json();
    const p = g.results && g.results[0];
    if (!p) throw new Error("Cidade \"" + city + "\" não encontrada.");
    const url = "https://api.open-meteo.com/v1/forecast?latitude=" + p.latitude + "&longitude=" + p.longitude + "&current=temperature_2m,apparent_temperature,precipitation,wind_speed_10m";
    const f = await (await fetch(url)).json();
    if (!f.current) throw new Error("Clima indisponível agora.");
    return { data: f.current, place: p.name + (p.country ? ", " + p.country : "") };
  }

  /* ---------- custom background image (kept in localStorage, never in settings) ---------- */
  const BG_KEY = "godri.startBg";
  const BG_TYPES = ["image/png", "image/jpeg", "image/webp"];
  const BG_WIDTH = 1920;
  const BG_QUALITY = 0.85;
  const BG_MAX_BYTES = 2.5 * 1024 * 1024;

  function loadImage(src) {
    return new Promise((ok, fail) => {
      const im = new Image();
      im.onload = () => ok(im);
      im.onerror = () => fail(new Error("Não consegui ler essa imagem."));
      im.src = src;
    });
  }

  /* Draws the image at most BG_WIDTH wide and returns a JPEG dataURL. Throws when it is over maxBytes. */
  function bgDataUrl(img, maxBytes) {
    const scale = Math.min(1, BG_WIDTH / img.naturalWidth);
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(img.naturalWidth * scale);
    canvas.height = Math.round(img.naturalHeight * scale);
    canvas.getContext("2d").drawImage(img, 0, 0, canvas.width, canvas.height);
    const url = canvas.toDataURL("image/jpeg", BG_QUALITY);
    if (url.length > maxBytes) throw new Error("Imagem grande demais, mesmo reduzida (limite 2,5 MB).");
    return url;
  }

  async function pickBg(file) {
    if (!BG_TYPES.includes(file.type)) throw new Error("Use uma imagem PNG, JPEG ou WebP.");
    const src = URL.createObjectURL(file);
    try { return bgDataUrl(await loadImage(src), BG_MAX_BYTES); } finally { URL.revokeObjectURL(src); }
  }

  function applyBg(bg) {
    const url = bg === "custom" ? localStorage.getItem(BG_KEY) : null;
    const key = bg + "|" + (url || "");
    if (key === bgKey) return;
    bgKey = key;
    root.dataset.bg = bg;
    if (bg === "koi") T.koi.mount(root); else T.koi.unmount();
    root.classList.toggle("has-img", Boolean(url));
    if (url) root.style.setProperty("--start-img", 'url("' + url + '")');
    else root.style.removeProperty("--start-img");
  }

  function setBg(value) {
    S.updateSettings((s) => { s.startPage.background = value; });
  }

  async function chooseBg() {
    const input = h("input", { type: "file", accept: BG_TYPES.join(",") });
    input.addEventListener("change", async () => {
      const file = input.files && input.files[0];
      if (!file) return;
      try {
        const url = await pickBg(file);
        T.store.writeStorage(BG_KEY, url);
        setBg("custom");
      } catch (e) {
        T.toast.show(e.message || "Não consegui usar essa imagem.");
      }
    });
    input.click();
  }

  function removeBg() {
    T.store.removeStorage(BG_KEY);
    setBg("default");
  }

  /* ---------- footer buttons ---------- */
  function foot() {
    const p = sp();
    const toggle = (key) => () => S.updateSettings((s) => { s.startPage[key] = !s.startPage[key]; });
    const widgetMenu = (e) => T.menus.showAt(e.currentTarget, [{ header: "Widgets" },
      { label: "Relógio", checked: p.showClock, onClick: toggle("showClock") },
      { label: "Clima", checked: p.showWeather, onClick: toggle("showWeather") },
      { label: "Favoritos", checked: p.showBookmarks, onClick: toggle("showBookmarks") },
      { label: "Recentes", checked: p.showHistory, onClick: toggle("showHistory") }].concat(
      S.settings().showTechDetails ? [{ label: "Estatísticas do Godri", checked: p.showStats, onClick: toggle("showStats") }] : []));
    return [
      h("button", { class: "btn", onClick: () => editTile(null) }, T.icon("plus", 14), "Atalho"),
      h("button", { class: "btn", onClick: widgetMenu }, T.icon("plus", 14), "Widget"),
    ];
  }

  function toggleSheet() {
    sheetOpen = !sheetOpen;
    update();
  }

  T.startpage = { build, update, BGS, pickBg, bgDataUrl, removeBg, chooseBg, BG_KEY };
})((window.T = window.T || {}));
