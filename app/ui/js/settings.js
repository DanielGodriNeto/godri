(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store, U = T.util;
  const send = (c, f) => T.ipc.send(c, f);
  const PRESETS = [["#e8743b", "Brasa"], ["#d9a441", "Âmbar"], ["#8fb36a", "Musgo"], ["#4fa3a5", "Maré"], ["#6f9fd8", "Céu"], ["#c9788a", "Rosa"], ["#c27a5a", "Argila"]];
  const PANEL_NAMES = { bookmarks: "Favoritos", downloads: "Downloads", history: "Histórico", notes: "Notas", reading: "Lista de leitura", feeds: "Feeds", assistant: "Assistente", window: "Janela", memory: "Memória" };
  let root = null, navList, main, search, lastKey = "", query = "";

  /* ---------- value plumbing ---------- */
  const get = (path) => path.split(".").reduce((o, k) => (o == null ? o : o[k]), S.settings());
  function setIn(obj, path, v) {
    const keys = path.split(".");
    const last = keys.pop();
    keys.reduce((o, k) => o[k], obj)[last] = v;
  }
  const keyOf = () => JSON.stringify([S.settings(), S.get().groups.map((g) => g.name), S.get().permissions, S.get().profile, S.get().profiles]);

  function set(path, v) {
    S.updateSettings((s) => setIn(s, path, v));
    lastKey = keyOf();
  }

  /* ---------- controls ---------- */
  function toggleCtl(r) {
    const b = h("button", { class: "toggle", role: "switch", "aria-label": r.label, "aria-checked": String(!!get(r.path)) });
    b.addEventListener("click", () => { const v = b.getAttribute("aria-checked") !== "true"; b.setAttribute("aria-checked", String(v)); set(r.path, v); });
    return b;
  }

  function segCtl(r) {
    const wrap = h("div", { class: "seg", role: "group", "aria-label": r.label });
    const paint = () => wrap.querySelectorAll("button").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.v === String(get(r.path)))));
    r.options.forEach(([v, l]) => wrap.appendChild(h("button", { dataset: { v: String(v) }, onClick: () => { set(r.path, v); paint(); } }, l)));
    paint();
    return wrap;
  }

  function sliderCtl(r) {
    const val = h("span", { class: "val num" });
    const input = h("input", { type: "range", min: r.min, max: r.max, step: r.step, "aria-label": r.label });
    const paint = () => { input.style.setProperty("--p", ((input.value - r.min) / (r.max - r.min)) * 100 + "%"); val.textContent = r.fmt(Number(input.value)); };
    input.value = r.to ? r.to(get(r.path)) : get(r.path);
    input.addEventListener("input", () => { paint(); set(r.path, r.from ? r.from(Number(input.value)) : Number(input.value)); });
    paint();
    return h("div", { class: "ctl" }, input, val);
  }

  function selectCtl(r) {
    const options = typeof r.options === "function" ? r.options() : r.options;
    const sel = h("select", { class: "field", "aria-label": r.label }, options.map(([v, l]) => h("option", { value: v }, l)));
    sel.value = get(r.path);
    sel.addEventListener("change", () => set(r.path, sel.value));
    return sel;
  }

  function textCtl(r) {
    const i = h("input", { class: "field", style: { width: "14rem" }, value: get(r.path) || "", placeholder: r.placeholder || "", "aria-label": r.label, spellcheck: false });
    i.addEventListener("change", () => set(r.path, i.value.trim()));
    return i;
  }

  /* Same rule as net_proxy.rs: host:port or http://host:port, no user name, password or path. */
  const PROXY_RE = /^(?:http:\/\/)?([a-z0-9][a-z0-9.-]*):([1-9][0-9]{0,4})$/i;
  const validProxy = (text) => { const m = PROXY_RE.exec(text); return !!m && Number(m[2]) <= 65535 && !m[1].endsWith(".") && !m[1].endsWith("-"); };

  function proxyCtl() {
    const sel = h("select", { class: "field", "aria-label": "Proxy" }, [["system", "Usar o proxy do Windows"], ["none", "Sem proxy"], ["manual", "Proxy manual"]].map(([v, l]) => h("option", { value: v }, l)));
    sel.value = get("proxyMode") || "system";
    const input = h("input", { class: "field", style: { width: "14rem" }, value: get("proxyServer") || "", placeholder: "proxy.empresa.com:8080", "aria-label": "Endereço do proxy", spellcheck: false });
    const err = h("span", { class: "net-err", role: "alert" });
    const check = () => {
      const text = input.value.trim();
      err.textContent = text && !validProxy(text) ? "Use endereço:porta, sem usuário, senha ou caminho." : "";
      return !err.textContent;
    };
    input.addEventListener("change", () => {
      if (check()) set("proxyServer", input.value.trim());
      else if (sel.value === "manual") { sel.value = "system"; set("proxyMode", "system"); }
    });
    sel.addEventListener("change", () => {
      if (sel.value === "manual" && (!input.value.trim() || !check())) { sel.value = "system"; err.textContent = err.textContent || "Digite o endereço do proxy primeiro."; return set("proxyMode", "system"); }
      set("proxyMode", sel.value);
    });
    return h("div", { class: "ctl", style: { display: "flex", gap: ".5rem", alignItems: "center", flexWrap: "wrap" } }, sel, input, err);
  }

  function optsCtl(r) {
    const wrap = h("div", { class: "opts" });
    const paint = () => wrap.querySelectorAll(".opt").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.v === get(r.path))));
    r.options.forEach(([v, t, d, color]) => wrap.appendChild(h("button", { class: "opt", dataset: { v }, onClick: () => { set(r.path, v); paint(); } },
      h("span", { class: "radio" }), h("span", null, h("b", null, color ? [h("span", { class: "dot " + color, style: { display: "inline-block", marginRight: ".5rem" } }), t] : t), h("span", null, d)))));
    paint();
    return wrap;
  }

  /* One button per layout preset; the one matching the current settings is pressed. */
  function presetsCtl() {
    const wrap = h("div", { class: "presets" });
    const paint = () => wrap.querySelectorAll(".preset-btn").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.id === T.presets.current())));
    T.presets.list.forEach((p) => wrap.appendChild(h("button", { class: "btn preset-btn", dataset: { id: p.id }, title: p.desc, onClick: () => { T.presets.apply(p.id); paint(); } }, p.label)));
    paint();
    return wrap;
  }

  /* Command chains: the saved ones, then a form that builds a new one step by step. Names are text nodes. */
  function chainsCtl() {
    const savedList = h("div", { class: "chain-list" });
    const steps = [];
    const stepBox = h("div", { class: "chain-steps" });
    const name = h("input", { class: "field", maxlength: T.chains.MAX_NAME, placeholder: "Nome da cadeia", "aria-label": "Nome da cadeia" });
    const pick = h("select", { class: "field", "aria-label": "Ação" }, T.chains.choices().map((c) => h("option", { value: c.id }, c.label)));
    const paintSteps = () => mount(stepBox, steps.map((id, i) => h("span", { class: "chain-step" }, (i + 1) + ". " + T.chains.labelOf(id))));
    const paintSaved = () => mount(savedList, T.chains.list().map((c, i) => h("div", { class: "chain-item" },
      h("b", null, c.name), h("span", { class: "chain-desc" }, c.steps.map(T.chains.labelOf).join(" → ")),
      h("button", { class: "btn chain-del", "aria-label": "Remover " + c.name, onClick: () => { T.chains.remove(i); paintSaved(); } }, "Remover"))));
    const add = h("button", { class: "btn chain-add", onClick: () => { if (pick.value && steps.length < T.chains.MAX_STEPS) { steps.push(pick.value); paintSteps(); } } }, "Adicionar passo");
    const saveBtn = h("button", { class: "btn chain-save", onClick: () => {
      if (!name.value.trim() || !steps.length) return T.toast.show("Dê um nome e adicione ao menos um passo");
      T.chains.add({ name: name.value, steps: steps.slice() });
      steps.length = 0; name.value = "";
      paintSteps(); paintSaved();
    } }, "Salvar cadeia");
    paintSaved();
    return h("div", { class: "chains" }, savedList, h("div", { class: "chain-form" }, name, pick, add, stepBox, saveBtn));
  }

  function accentCtl() {
    const wrap = h("div", { class: "swatches" });
    const paint = () => wrap.querySelectorAll(".swatch").forEach((b) => b.setAttribute("aria-pressed", String(!!b.dataset.c && b.dataset.c === get("accent"))));
    PRESETS.forEach(([c, n]) => wrap.appendChild(h("button", { class: "swatch", style: { background: c }, dataset: { c }, title: n, "aria-label": n, onClick: () => { set("accent", c); paint(); } })));
    const pick = h("input", { type: "color", value: get("accent"), "aria-label": "Cor personalizada" });
    pick.addEventListener("input", () => { set("accent", pick.value); wrap.querySelectorAll(".swatch").forEach((b) => b.setAttribute("aria-pressed", "false")); });
    wrap.appendChild(h("span", { class: "swatch custom", title: "Personalizada" }, pick));
    paint();
    return wrap;
  }

  /* The folder is chosen only in the system dialog; the page never types a path into the core. */
  function downloadDirCtl() {
    const dir = get("downloadDir");
    const shown = h("span", { class: "num", style: { color: "var(--text-2)", maxWidth: "20rem", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }, title: dir || "" }, dir || "Pasta Downloads do Windows");
    const pick = h("button", { class: "btn", onClick: () => send("pick_downloads_dir") }, "Escolher pasta");
    const reset = h("button", { class: "btn", disabled: !dir, onClick: () => set("downloadDir", "") }, "Usar padrão");
    return h("div", { style: { display: "flex", gap: ".5rem", alignItems: "center", flexWrap: "wrap" } }, shown, pick, reset);
  }

  /* One row per stroke pattern; the page only reports strokes, the core decides what they do. */
  const GESTURES = [["L", "Para a esquerda"], ["R", "Para a direita"], ["U", "Para cima"], ["D", "Para baixo"], ["DR", "Baixo e direita"], ["DL", "Baixo e esquerda"], ["UL", "Cima e esquerda"], ["UR", "Cima e direita"]];
  const GESTURE_ACTIONS = [["none", "Nada"], ["back", "Voltar"], ["forward", "Avançar"], ["new-tab", "Nova aba"], ["close-tab", "Fechar aba"], ["reload", "Recarregar"]];
  function gesturesCtl() {
    const rows = GESTURES.map(([strokes, label]) => {
      const sel = h("select", { class: "field", "aria-label": "Gesto: " + label, dataset: { strokes } }, GESTURE_ACTIONS.map(([v, l]) => h("option", { value: v }, l)));
      sel.value = get("gestureMap." + strokes) || "none";
      sel.addEventListener("change", () => {
        S.updateSettings((s) => { s.gestureMap = Object.assign({}, s.gestureMap, { [strokes]: sel.value }); });
        lastKey = keyOf();
      });
      return h("div", { class: "k" }, h("span", null, label), sel);
    });
    const reset = h("div", { class: "k" }, h("span", null, "Voltar tudo ao padrão"), h("button", { class: "btn", onClick: () => { S.updateSettings((s) => { s.gestureMap = U.clone(S.DEFAULT_SETTINGS.gestureMap); }); lastKey = keyOf(); renderMain(true); } }, "Restaurar gestos"));
    return h("div", { class: "keys" }, rows, reset);
  }

  /* Settings as text: copy them out, paste them in. No file dialog, so nothing leaves the window unless the user pastes it somewhere. */
  function transferCtl() {
    const box = h("textarea", { class: "field mono", rows: 6, placeholder: "Cole aqui as configurações exportadas", "aria-label": "Configurações para importar", spellcheck: false, style: { width: "100%" } });
    const copy = h("button", { class: "btn", onClick: () => U.copyText(T.settingsIO.exportText(S.settings())).then(() => T.toast.show("Configurações copiadas"), () => T.toast.show("Não foi possível copiar")) }, "Copiar configurações");
    const apply = h("button", { class: "btn", onClick: () => {
      const r = T.settingsIO.parse(box.value);
      if (r.error) return T.toast.show(r.error);
      S.updateSettings((s) => { Object.assign(s, U.deepMerge(s, r.settings)); if (r.settings.shortcuts) s.shortcuts = r.settings.shortcuts; });
      box.value = "";
      lastKey = keyOf();
      renderMain(true);
      T.toast.show("Configurações importadas (" + r.count + " itens)");
    } }, "Importar");
    return h("div", { class: "list-ed" }, h("div", { class: "ed" }, copy), box, h("div", { class: "ed" }, apply));
  }

  /* Toolbar editor: show/hide and reorder the buttons left of and inside the address field. */
  function toolbarCtl() {
    const wrap = h("div", { class: "tbed", style: { display: "flex", flexDirection: "column", gap: ".25rem" } });
    const paint = () => {
      const names = Object.assign({}, T.addressbar.NAV_BUTTONS, T.addressbar.BUTTONS);
      const navOrder = T.addressbar.navOrderOf(S.settings());
      const order = T.addressbar.orderOf(S.settings());
      const hidden = S.settings().toolbarHidden || [];
      const row = (id, i, list) => h("div", { class: "tbed-row", "data-id": id, style: { display: "flex", gap: ".5rem", alignItems: "center" } },
        h("label", { style: { display: "inline-flex", gap: ".5rem", alignItems: "center", minWidth: "12rem" } },
          h("input", { type: "checkbox", checked: !hidden.includes(id), "aria-label": names[id], onChange: (e) => { toolbarSet(id, e.target.checked); paint(); } }), names[id]),
        h("button", { class: "btn", "aria-label": "Subir " + names[id], disabled: i === 0, onClick: () => { toolbarMove(id, -1); paint(); } }, "↑"),
        h("button", { class: "btn", "aria-label": "Descer " + names[id], disabled: i === list.length - 1, onClick: () => { toolbarMove(id, 1); paint(); } }, "↓"));
      wrap.replaceChildren(
        ...navOrder.map((id, i) => row(id, i, navOrder)),
        ...order.map((id, i) => row(id, i, order)),
        h("div", { class: "ed" }, h("button", { class: "btn", onClick: () => { toolbarReset(); paint(); } }, "Restaurar padrão")));
    };
    paint();
    return wrap;
  }
  function toolbarSet(id, visible) {
    S.updateSettings((s) => {
      const hidden = (s.toolbarHidden || []).filter((x) => x !== id);
      if (!visible) hidden.push(id);
      s.toolbarHidden = hidden;
    });
  }
  function toolbarMove(id, dir) {
    S.updateSettings((s) => {
      const navIds = Object.keys(T.addressbar.NAV_BUTTONS);
      const isNav = navIds.includes(id);
      const order = isNav ? T.addressbar.navOrderOf(s) : T.addressbar.orderOf(s);
      const i = order.indexOf(id), j = i + dir;
      if (i < 0 || j < 0 || j >= order.length) return;
      [order[i], order[j]] = [order[j], order[i]];
      const raw = Array.isArray(s.toolbarOrder) ? s.toolbarOrder : [];
      const other = raw.filter((x) => (isNav ? !navIds.includes(x) : navIds.includes(x)));
      s.toolbarOrder = other.concat(order);
    });
  }
  function toolbarReset() {
    S.updateSettings((s) => { s.toolbarOrder = []; s.toolbarHidden = []; });
  }

  function scheduleCtl() {
    const time = (path, label) => {
      const i = h("input", { class: "field", type: "time", value: get(path), "aria-label": label, style: { width: "7rem" } });
      i.addEventListener("change", () => { if (i.value) set(path, i.value); });
      return h("label", { style: { display: "inline-flex", gap: ".5rem", alignItems: "center", color: "var(--text-2)" } }, label, i);
    };
    return h("div", { style: { display: "flex", gap: "1rem", flexWrap: "wrap" } }, time("themeSchedule.light", "Claro às"), time("themeSchedule.dark", "Escuro às"));
  }

  /* "Follow the sun": the city goes to Open-Meteo's geocoder once; only its name and position are kept. */
  function sunCtl() {
    const place = get("themeSchedule.place");
    const following = get("themeSchedule.mode") === "sun" && !!place;
    const city = h("input", { class: "field", value: (place && place.name) || get("startPage.city") || "", placeholder: "Cidade", "aria-label": "Cidade", style: { width: "12rem" } });
    const find = async () => {
      const name = city.value.trim();
      if (!name) return T.toast.show("Digite uma cidade");
      try {
        const g = await (await fetch("https://geocoding-api.open-meteo.com/v1/search?name=" + encodeURIComponent(name) + "&count=1")).json();
        const p = g.results && g.results[0];
        if (!p) return T.toast.show("Cidade \"" + name + "\" não encontrada");
        S.updateSettings((s) => { s.themeSchedule.place = { name: p.name, lat: p.latitude, lon: p.longitude }; s.themeSchedule.mode = "sun"; });
        lastKey = keyOf();
        renderMain(true);
      } catch (e) {
        T.toast.show("Sem conexão com o Open-Meteo");
      }
    };
    const sun = place ? T.theme.sunTimes(Number(place.lat), Number(place.lon), new Date()) : null;
    const hhmm = (m) => String(Math.floor(m / 60)).padStart(2, "0") + ":" + String(m % 60).padStart(2, "0");
    const note = following ? (sun ? "Hoje: claro às " + hhmm(sun.rise) + ", escuro às " + hhmm(sun.set) + "." : "O sol não nasce ou não se põe hoje aqui; valem os horários fixos.") : "";
    return h("div", { style: { display: "flex", gap: ".5rem", flexWrap: "wrap", alignItems: "center" } }, city,
      h("button", { class: "btn", onClick: find }, following ? "Atualizar" : "Localizar e ligar"),
      following ? h("button", { class: "btn ghost", onClick: () => { set("themeSchedule.mode", "fixed"); renderMain(true); } }, "Voltar aos horários fixos") : null,
      note ? h("span", { style: { color: "var(--text-3)" } }, note) : null);
  }

  function bgCtl() {
    const wrap = h("div", { class: "bg-opts" });
    const paint = () => wrap.querySelectorAll(".bg-sw").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.bg === (get("startPage.background") || "default"))));
    T.startpage.BGS.forEach(([v, n]) => wrap.appendChild(h("button", { class: "bg-sw", dataset: { bg: v }, title: n, "aria-label": "Fundo " + n, onClick: () => { set("startPage.background", v); paint(); } })));
    paint();
    return wrap;
  }

  function groupsCtl() {
    const gs = S.get().groups;
    if (!gs.length) return h("div", { class: "empty" }, h("p", null, "Nenhum grupo ainda. Eles aparecem quando você agrupa abas."));
    return h("div", { class: "list-ed" }, gs.map((g) => {
      const i = h("input", { class: "field", value: g.name, "aria-label": "Nome do grupo " + g.name });
      i.addEventListener("change", () => { const to = i.value.trim(); if (to && to !== g.name) send("group_rename", { from: g.name, to }); else i.value = g.name; });
      return h("div", { class: "ed g" }, h("span", { class: "sw", style: { background: g.color } }), i, h("span", { class: "chip num" }, S.get().tabs.filter((t) => t.group === g.name).length + " abas"));
    }));
  }

  function dialCtl() {
    const items = get("startPage.speedDial");
    const rows = items.map((it, i) => {
      if (it.folder) {
        return h("div", { class: "ed" }, h("span", { class: "field" }, it.title + " (pasta com " + it.items.length + ")"), h("span", null),
          h("button", { class: "ibtn", title: "Remover pasta", "aria-label": "Remover pasta", onClick: () => { S.updateSettings((s) => s.startPage.speedDial.splice(i, 1)); lastKey = keyOf(); renderMain(true); } }, T.icon("trash", 14)));
      }
      const t = h("input", { class: "field", value: it.title, "aria-label": "Nome do atalho" });
      const u = h("input", { class: "field mono", value: it.url, "aria-label": "Endereço do atalho" });
      const upd = () => { S.updateSettings((s) => { s.startPage.speedDial[i].title = t.value.trim() || it.title; s.startPage.speedDial[i].url = u.value.trim() || it.url; }); lastKey = keyOf(); };
      t.addEventListener("change", upd); u.addEventListener("change", upd);
      return h("div", { class: "ed" }, t, u, h("button", { class: "ibtn", title: "Remover atalho", "aria-label": "Remover atalho", onClick: () => { S.updateSettings((s) => s.startPage.speedDial.splice(i, 1)); lastKey = keyOf(); renderMain(true); } }, T.icon("trash", 14)));
    });
    const add = h("button", { class: "btn", style: { justifySelf: "start" }, onClick: () => { S.updateSettings((s) => s.startPage.speedDial.push({ title: "Novo atalho", url: "https://" })); lastKey = keyOf(); renderMain(true); } }, T.icon("plus", 14), "Adicionar atalho");
    return h("div", { class: "list-ed" }, rows, add);
  }

  function panelsCtl() {
    return h("div", { class: "list-ed", style: { gap: ".125rem" } }, S.PANEL_IDS.map((id) => {
      const b = h("button", { class: "toggle", role: "switch", "aria-label": PANEL_NAMES[id], "aria-checked": String(get("panels").includes(id)) });
      b.addEventListener("click", () => {
        const on = b.getAttribute("aria-checked") !== "true";
        b.setAttribute("aria-checked", String(on));
        set("panels", S.PANEL_IDS.filter((p) => (p === id ? on : get("panels").includes(p))));
      });
      return h("div", { class: "k", style: { display: "flex", justifyContent: "space-between", alignItems: "center", padding: ".4375rem 0", borderBottom: "1px solid var(--line)" } }, h("span", { style: { display: "inline-flex", gap: ".625rem", alignItems: "center" } }, T.icon(({ bookmarks: "bookmark", downloads: "download", history: "history", notes: "note", reading: "reading", feeds: "rss", assistant: "sparkle", window: "window", memory: "memory" })[id], 16), PANEL_NAMES[id]), b);
    }));
  }

  /* Shortcut editor: click a key box, press the new combination. Backspace clears, Esc cancels. */
  function shortcutsCtl() {
    const extra = [["Ctrl+Tab / Ctrl+Shift+Tab", "Alternar entre abas recentes (fixo)"], ["Ctrl+1 … 9", "Ir para a aba N, 9 = última (fixo)"], ["Alt+Enter (barra de endereço)", "Abrir em nova aba (fixo)"], ["Esc", "Fechar menus e diálogos (fixo)"]];
    const rows = T.actions.list().filter((a) => a.run && (a.kbd || a.alt || a.id.startsWith("panel-") || ["hibernate", "swap", "status", "start", "new-workspace"].includes(a.id)));
    return h("div", { class: "keys" }, rows.map((a) => keyRow(a, () => renderMain(true))), extra.map(([k, l]) => h("div", { class: "k" }, h("span", null, l), h("span", { class: "kbd" }, k))),
      h("div", { class: "k" }, h("span", null, "Voltar tudo ao padrão"), h("button", { class: "btn", onClick: () => { S.updateSettings((s) => { s.shortcuts = {}; }); lastKey = keyOf(); renderMain(true); } }, "Restaurar atalhos")));
  }

  function keyRow(a, refresh) {
    const keys = T.actions.keysOf(a);
    const own = a.id in (S.settings().shortcuts || {});
    const btn = h("button", { class: "kbd kbd-btn", title: "Clique e pressione o novo atalho", "aria-label": "Atalho de " + a.label + ": " + (keys[0] || "nenhum") }, keys.join(" / ") || "—");
    btn.addEventListener("click", () => {
      btn.textContent = "Pressione as teclas…";
      btn.classList.add("rec");
      T.shortcuts.capture((c) => {
        if (c === null) return refresh();
        if (c === "") T.actions.setShortcut(a.id, "");
        else assign(a, c);
        lastKey = keyOf();
        refresh();
      });
    });
    btn.addEventListener("blur", () => { T.shortcuts.cancelCapture(); if (btn.classList.contains("rec")) refresh(); });
    const reset = own ? h("button", { class: "ibtn sm", title: "Voltar ao padrão", "aria-label": "Voltar ao padrão", onClick: () => { T.actions.setShortcut(a.id, null); lastKey = keyOf(); refresh(); } }, T.icon("undo", 14)) : null;
    return h("div", { class: "k" }, h("span", null, a.label), h("span", { class: "key-ctl" }, btn, reset));
  }

  function assign(a, c) {
    const other = T.shortcuts.conflictOf(c, T.actions.bindings());
    if (!T.shortcuts.valid(c)) return T.toast.show("Use Ctrl, Alt ou uma tecla F no atalho");
    if (other && other !== a.id) {
      const o = T.actions.list().find((x) => x.id === other);
      return T.toast.show(c + " já é usado por \"" + o.label + "\"");
    }
    T.actions.setShortcut(a.id, c);
  }

  function nicknamesCtl() {
    return h("div", { class: "keys" }, Object.entries(U.NICKNAMES).map(([n, e]) => h("div", { class: "k" }, h("span", null, U.ENGINES[e].name), h("span", { class: "kbd" }, n + " texto"))));
  }

  /* Custom engines: name, nickname and a URL with %s where the search goes. Invalid rows are kept but ignored. */
  function enginesCtl() {
    const list = get("customEngines") || [];
    const rows = list.map((e, i) => {
      const name = h("input", { class: "field", value: e.name, placeholder: "Nome", "aria-label": "Nome do mecanismo" });
      const nick = h("input", { class: "field mono", value: e.nick, placeholder: "apelido", "aria-label": "Apelido do mecanismo" });
      const url = h("input", { class: "field mono", value: e.url, placeholder: "https://exemplo.com/?q=%s", "aria-label": "Endereço com %s" });
      const bad = h("span", { class: "chip", style: { color: "var(--danger)" } }, "");
      const upd = () => {
        const next = { name: name.value.trim(), nick: nick.value.trim(), url: url.value.trim() };
        S.updateSettings((s) => { s.customEngines[i] = next; });
        lastKey = keyOf();
        bad.textContent = U.validEngine(next) ? "" : "Inválido: apelido de 1 a 8 letras/números, endereço http(s) com %s";
      };
      [name, nick, url].forEach((n) => n.addEventListener("change", () => { upd(); renderMain(true); }));
      const del = h("button", { class: "ibtn", title: "Remover mecanismo", "aria-label": "Remover mecanismo", onClick: () => { S.updateSettings((s) => s.customEngines.splice(i, 1)); lastKey = keyOf(); renderMain(true); } }, T.icon("trash", 14));
      bad.textContent = U.validEngine(e) ? "" : "Inválido: apelido de 1 a 8 letras/números, endereço http(s) com %s";
      return h("div", { class: "ed eng" }, name, nick, url, del, bad);
    });
    const add = h("button", { class: "btn", style: { justifySelf: "start" }, onClick: () => { S.updateSettings((s) => { s.customEngines = (s.customEngines || []).concat({ name: "Meu mecanismo", nick: "m", url: "https://exemplo.com/?q=%s" }); }); lastKey = keyOf(); renderMain(true); } }, T.icon("plus", 14), "Adicionar mecanismo");
    return h("div", { class: "list-ed" }, rows, add);
  }

  /* Extensions: the list comes from the core (WebView2 profile); every action asks it again. */
  let extList = null;
  let extAsked = false;
  function extRow(e) {
    const on = h("input", { type: "checkbox", checked: e.enabled, "aria-label": "Ligar " + e.name, onChange: (ev) => send("ext_set", { id: e.id, enabled: ev.target.checked }) });
    return h("div", { class: "ed eng" }, h("span", null, h("b", null, e.name || e.id), " ", h("span", { class: "mono" }, e.id)), on,
      h("button", { class: "btn sm", style: { justifySelf: "start" }, "aria-label": "Remover " + e.name, onClick: () => send("ext_remove", { id: e.id }) }, "Remover"));
  }
  function extensionsCtl() {
    if (!extAsked) { extAsked = true; send("ext_list"); }
    const input = h("input", { class: "field mono", placeholder: "ID ou link da Chrome Web Store", "aria-label": "ID ou link da extensão", spellcheck: false });
    const install = () => { if (input.value.trim()) { send("ext_install", { text: input.value.trim() }); input.value = ""; } };
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") install(); });
    const rows = extList === null ? [h("div", { class: "mono-note" }, "Carregando...")] : extList.length ? extList.map(extRow) : [h("div", { class: "mono-note" }, "Nenhuma extensão instalada.")];
    return h("div", { class: "list-ed" }, rows, h("div", { class: "ed" }, input, h("button", { class: "btn", onClick: install }, T.icon("plus", 14), "Instalar"),
      h("button", { class: "btn", onClick: () => send("ext_install_folder") }, "Pasta...")));
  }
  function setExtensions(list) { extList = list; if (root) update(true); }

  /* Import from another browser: opt-in, local only, confirmation before any read. */
  let importProfiles = null, importMsg = "", importAsked = false;
  function setImport(res) {
    if (!res || typeof res !== "object") return;
    if (Array.isArray(res.profiles)) importProfiles = res.profiles.filter((p) => p && typeof p.browser === "string" && typeof p.profile === "string");
    if (res.message) importMsg = String(res.message);
    if (res.message) T.toast.show(String(res.message));
    if (root) update(true);
  }
  function importCtl() {
    if (!importAsked) { importAsked = true; send("import_browsers"); }
    const status = h("p", { class: "ai-note", role: "status", "aria-live": "polite" },
      importMsg || (importProfiles ? (importProfiles.length ? "Escolha um perfil de origem." : "Nenhum perfil encontrado neste computador.") : "Procurando perfis instalados…"));
    const profSel = h("select", { class: "field", "aria-label": "Perfil de origem" }, (importProfiles || []).map((p) => {
      const label = p.browser.charAt(0).toUpperCase() + p.browser.slice(1) + " — " + p.profile;
      return h("option", { value: p.browser + "\t" + p.profile }, label);
    }));
    const chosen = () => { const v = (profSel.value || "").split("\t"); return v.length === 2 ? { browser: v[0], profile: v[1] } : null; };
    async function confirmAndSend(title, text, cmd, fields) {
      const ok = await T.dialog.confirm({ title, text, ok: "Importar" });
      if (!ok) return;
      send(cmd, Object.assign({ confirm: true }, fields));
    }
    const confirmBase = "O Godri vai ler dados locais deste perfil, sem usar a internet. Nada é importado sem esta confirmação.";
    const prefBtn = h("button", { class: "btn", onClick: async () => {
      const p = chosen(); if (!p) return;
      await confirmAndSend("Importar preferências", confirmBase + " Serão lidas apenas preferências seguras (página inicial e botão de casa).", "import_preferences", p);
    } }, "Importar preferências");
    const extBtn = h("button", { class: "btn", onClick: async () => {
      const p = chosen(); if (!p) return;
      await confirmAndSend("Importar extensões", confirmBase + " Cada extensão encontrada mostrará as permissões e pedirá confirmação de novo antes de instalar.", "import_extensions", p);
    } }, "Importar extensões");
    const csvInput = h("input", { type: "file", accept: ".csv,text/csv", "aria-label": "Arquivo CSV de senhas" });
    const csvBtn = h("button", { class: "btn", onClick: async () => {
      const file = csvInput.files && csvInput.files[0];
      if (!file) return T.toast.show("Escolha o CSV exportado do navegador.");
      const ok = await T.dialog.confirm({ title: "Importar senhas", text: "O Godri vai ler o CSV escolhido neste computador, sem internet, e gravar as senhas protegidas pelo Windows (Credential Manager/DPAPI). Elas não vão para texto puro nem para mensagens. Só faça isso num computador em que você confia.", ok: "Importar" });
      if (!ok) return;
      try { const text = await file.text(); send("import_passwords", { csv: text, confirm: true }); }
      catch (e) { T.toast.show("Não consegui ler o arquivo escolhido."); }
    } }, "Importar senhas (CSV)");
    const cookieBox = h("textarea", { class: "field mono", rows: 3, placeholder: '[{"name":"sid","value":"...","domain":".example.com","path":"/","secure":true,"httpOnly":true,"sameSite":"Lax"}]', "aria-label": "Cookies exportados (JSON)", spellcheck: false, style: { width: "100%" } });
    const cookieBtn = h("button", { class: "btn", onClick: async () => {
      const data = cookieBox.value.trim();
      if (!data) return T.toast.show("Cole os cookies exportados em JSON.");
      const ok = await T.dialog.confirm({ title: "Importar cookies", text: "O Godri vai ler os cookies colados aqui, sem internet. Cookies protegidos por App-Bound Encryption (v20) não são lidos nem descriptografados: nesses sites você terá de entrar de novo.", ok: "Importar" });
      if (!ok) return;
      cookieBox.value = "";
      send("import_cookies", { data, confirm: true });
    } }, "Importar cookies");
    return h("div", { class: "ai-form", style: { display: "grid", gap: ".625rem", width: "100%" } },
      h("div", { class: "ai-actions" }, h("button", { class: "btn", onClick: () => send("import_browsers") }, "Procurar navegadores")),
      importProfiles && importProfiles.length ? h("div", { class: "ed" }, profSel, prefBtn, extBtn) : null,
      h("div", { class: "ed" }, csvInput, csvBtn),
      cookieBox, h("div", { class: "ai-actions" }, cookieBtn),
      h("p", { class: "ai-note" }, "Somente local, sem rede. Senhas exigem um CSV exportado pelo seu navegador e são gravadas protegidas pelo Windows. Cookies de navegadores com App-Bound Encryption (v20) exigem novo login."),
      status);
  }

  /* Default browser: status comes from the core's per-user Windows registration check. */
  let dbState = null, dbAsked = false;
  function setDefaultBrowser(res) {
    dbState = res && typeof res === "object" ? res : null;
    dbAsked = true;
    if (res && res.message) T.toast.show(String(res.message));
    if (root) update(true);
  }
  function defaultBrowserCtl() {
    if (!dbAsked) { dbAsked = true; send("default_browser_get"); }
    const s = dbState;
    const text = !s ? "Verificando o registro do Windows."
      : s.registered ? (s.matchesCurrent ? "O Godri está registrado como candidato a navegador padrão neste computador." : "O Godri está registrado, mas apontando para outro executável.")
      : "O Godri ainda não está registrado como navegador padrão.";
    const reg = h("button", { class: "btn primary", "data-act": "default-browser-register", onClick: () => send("default_browser_register") }, "Registrar como navegador padrão");
    const open = h("button", { class: "btn", "data-act": "default-browser-open", onClick: () => send("default_browser_open_settings") }, "Abrir Configurações do Windows");
    return h("div", { class: "ai-form", style: { display: "grid", gap: ".625rem" } },
      h("p", { class: "ai-note", "data-act": "default-browser-status", role: "status", "aria-live": "polite" }, text),
      h("div", { class: "ai-actions" }, reg, open),
      h("p", { class: "ai-note" }, "O Windows não deixa um programa se tornar o padrão sozinho: depois de registrar, escolha Godri em Configurações do Windows > Aplicativos > Aplicativos padrão."));
  }

  const searchOptions = () => Object.entries(U.ENGINES).map(([k, e]) => [k, e.name]).concat(U.customEngines(S.settings()).map((e) => ["custom:" + e.nick, e.name + " (" + e.nick + ")"]));

  /* Sites where the blocker is off. Matches the host and its subdomains. */
  function allowCtl() {
    const list = get("adblockAllow") || [];
    const rows = list.map((host, i) => h("div", { class: "ed" }, h("span", { class: "field mono" }, host),
      h("button", { class: "ibtn", title: "Remover exceção", "aria-label": "Remover exceção " + host, onClick: () => { S.updateSettings((s) => s.adblockAllow.splice(i, 1)); lastKey = keyOf(); renderMain(true); } }, T.icon("trash", 14))));
    const input = h("input", { class: "field mono", placeholder: "exemplo.com", "aria-label": "Site para liberar", spellcheck: false });
    const add = () => {
      const host = U.host(/^[a-z][a-z0-9+.-]*:\/\//i.test(input.value.trim()) ? input.value.trim() : "https://" + input.value.trim());
      if (!host || !host.includes(".") || list.includes(host)) return T.toast.show("Digite um endereço de site válido");
      S.updateSettings((s) => { s.adblockAllow = (s.adblockAllow || []).concat(host); });
      lastKey = keyOf();
      renderMain(true);
    };
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") add(); });
    return h("div", { class: "list-ed" }, rows, h("div", { class: "ed" }, input, h("button", { class: "btn", onClick: add }, T.icon("plus", 14), "Adicionar")));
  }

  function privacyCtl() {
    return h("button", { class: "btn danger", onClick: () => T.panels.clearHistory() }, T.icon("trash", 14), "Limpar histórico…");
  }

  /* Clear on close: opt-in. Turning it on asks first; the data kinds are chosen one by one. */
  const CLEAR_KINDS = [
    ["cookies", "Cookies", "Sai de todos os sites e o Godri esquece os logins."],
    ["cache", "Cache", "Arquivos guardados para abrir os sites mais rápido."],
    ["history", "Histórico do Godri", "Páginas visitadas, o que o Godri aprendeu sobre os sites, o motor escolhido por site, o registro de ações do agente e o histórico do motor. Também apaga a sessão anterior: ao abrir de novo, as abas não voltam."],
    ["siteData", "Armazenamento de sites", "Dados locais dos sites. As preferências da própria interface (temas, fundo, layout) são mantidas."],
    ["permissions", "Permissões de sites", "As escolhas de câmera, microfone e outras. Só são apagadas se você marcar aqui."],
    ["extensions", "Extensões", "Armazenamento local das extensões instaladas. As extensões continuam instaladas."],
  ];

  function clearOnCloseCtl() {
    const cur = () => get("clearOnClose") || {};
    const wrap = h("div", { style: { display: "grid", gap: ".625rem", width: "100%" } });
    const save = (patch) => { set("clearOnClose", Object.assign({}, cur(), patch)); paint(); };
    async function turnOn() {
      const ok = await T.dialog.confirm({ title: "Limpar ao fechar", text: "Ao fechar o Godri, os dados que você marcar abaixo serão apagados e não dá para desfazer. Abas do Servo não guardam dados em disco, então não entram nisso. Antes de limpar, o Godri fecha todas as abas, painéis e abas da IA. Se você marcar o histórico, a sessão anterior também é apagada e as abas não voltam na próxima abertura.", ok: "Ligar" });
      if (ok) save({ enabled: true });
      else paint();
    }
    function paint() {
      const c = cur();
      const sw = h("button", { class: "toggle", role: "switch", "aria-label": "Limpar ao fechar", "aria-checked": String(!!c.enabled) });
      sw.addEventListener("click", () => { if (c.enabled) save({ enabled: false }); else turnOn(); });
      const rows = c.enabled ? CLEAR_KINDS.map(([k, label, hint]) => {
        const box = h("input", { type: "checkbox", checked: !!c[k], "aria-label": label, onChange: (ev) => save({ [k]: ev.target.checked }) });
        return h("label", { style: { display: "flex", gap: ".5rem", alignItems: "flex-start", cursor: "pointer" } }, box, h("span", null, h("b", null, label), h("span", { style: { color: "var(--text-3)" } }, " " + hint)));
      }) : [];
      const none = c.enabled && !CLEAR_KINDS.some(([k]) => c[k]);
      mount(wrap, h("div", null, sw), ...rows, none ? h("div", { class: "mono-note" }, "Marque pelo menos um item; sem isso nada é apagado.") : null);
    }
    paint();
    return wrap;
  }

  /* Profiles: the same actions as the native settings pane, including rename,
     remove (never default or active) and optional copy of default bookmarks,
     history and settings (never passwords, cookies or keys). */
  function profilesCtl() {
    const state = S.get();
    const activeSlug = (state.profile && state.profile.slug) || "default";
    const fallback = { slug: "default", name: "Padrão", initials: "P", color: "#6f9fd8", isDefault: true, active: true };
    const list = Array.isArray(state.profiles) && state.profiles.length ? state.profiles : [fallback];
    const open = (p) => {
      if (p.slug === activeSlug) return T.toast.show("Este perfil ja esta aberto.");
      send("profile_open", { slug: p.slug });
    };
    const rename = async (p) => {
      const r = await T.dialog.ask({
        title: "Renomear perfil",
        text: "Muda o nome de exibicao e o avatar de iniciais. O slug e as pastas continuam os mesmos.",
        fields: [{ key: "name", label: "Nome", value: p.name, placeholder: "Nome do perfil" }],
        ok: "Renomear",
      });
      if (!r || !r.name) return;
      send("profile_rename", { slug: p.slug, name: r.name });
    };
    const remove = async (p) => {
      const ok = await T.dialog.confirm({
        title: "Remover perfil",
        text: "Isto apaga as pastas de dados e do WebView2 do perfil \"" + p.name + "\" e ele sai da lista. Nao da para desfazer.",
        ok: "Remover",
      });
      if (ok) send("profile_remove", { slug: p.slug });
    };
    const rows = list.map((p) => {
      const color = /^#[0-9a-f]{6}$/i.test(p.color || "") ? p.color : "#6f9fd8";
      const active = p.slug === activeSlug || p.active === true;
      const avatar = h("span", { class: "profile-av", "aria-hidden": "true", style: { width: "1.75rem", height: "1.75rem", borderRadius: "50%", display: "inline-grid", placeItems: "center", background: color, color: "var(--bg0)", fontWeight: "700", fontSize: ".75rem", flex: "none" } }, p.initials || "?");
      const actions = [];
      if (!active) actions.push(h("button", { class: "btn sm", "data-profile-action": "open", "data-slug": p.slug, onClick: () => open(p) }, "Abrir"));
      if (!p.isDefault) {
        actions.push(h("button", { class: "btn sm", "data-profile-action": "rename", "data-slug": p.slug, "aria-label": "Renomear " + p.name, onClick: () => rename(p) }, T.icon("edit", 12), "Renomear"));
        if (!active) actions.push(h("button", { class: "btn sm danger", "data-profile-action": "remove", "data-slug": p.slug, "aria-label": "Remover " + p.name, onClick: () => remove(p) }, T.icon("trash", 12), "Remover"));
      }
      return h("div", { class: "profile-row", "data-slug": p.slug, style: { display: "flex", gap: ".625rem", alignItems: "center", padding: ".5rem", borderRadius: ".5rem", background: "var(--bg2)", border: "1px solid " + (active ? "var(--accent)" : "var(--line)") } },
        avatar,
        h("span", { style: { display: "grid", minWidth: 0, flex: "1 1 auto" } },
          h("b", { style: { overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } }, p.name + (active ? " (atual)" : "")),
          h("span", { style: { color: "var(--text-3)", fontSize: ".75rem" } }, p.slug)),
        actions.length ? h("span", { style: { display: "inline-flex", gap: ".375rem", flexWrap: "wrap" } }, actions) : null);
    });
    const kids = rows.slice();
    if (state.profile && !state.profile.isDefault) {
      kids.push(h("div", { class: "ed" }, h("button", { class: "btn", "data-profile-action": "color", onClick: () => send("profile_color_cycle") }, "Mudar cor do perfil")));
    }
    const nameInput = h("input", { class: "field", placeholder: "Novo perfil: digite o nome e Enter", "aria-label": "Nome do novo perfil", spellcheck: false });
    const copyBox = h("input", { type: "checkbox", checked: true, "aria-label": "Copiar dados do perfil padrao" });
    const create = () => {
      const name = nameInput.value.trim();
      if (!name) return T.toast.show("Digite o nome do novo perfil.");
      send("profile_create", { name, copy_default: !!copyBox.checked });
      nameInput.value = "";
    };
    nameInput.addEventListener("keydown", (e) => { if (e.key === "Enter") create(); });
    kids.push(h("div", { class: "profile-create", style: { display: "grid", gap: ".5rem" } },
      h("div", { class: "ed" }, nameInput, h("button", { class: "btn primary", "data-profile-action": "create", onClick: create }, T.icon("plus", 14), "Criar perfil")),
      h("label", { style: { display: "flex", gap: ".5rem", alignItems: "flex-start", color: "var(--text-2)", fontSize: ".8125rem" } }, copyBox,
        h("span", null, h("b", null, "Copiar dados do perfil padrão"), " (favoritos, histórico e configurações). Nunca copia senhas, cookies nem chaves."))));
    return h("div", { class: "profiles-ui", style: { display: "grid", gap: ".625rem", width: "100%" } }, kids);
  }

  /* Site permissions the user chose to remember; revoking goes back to asking. */
  const PERM_KIND = { camera: "Câmera", microphone: "Microfone", geolocation: "Localização", notifications: "Notificações", clipboard: "Área de transferência", multiple_downloads: "Vários downloads" };
  function permissionsCtl() {
    const list = S.get().permissions || [];
    if (!list.length) return h("div", { class: "mono-note" }, "Nenhuma decisão guardada. O Godri sempre pergunta antes de liberar câmera, microfone, localização, notificações, área de transferência ou vários downloads.");
    const rows = list.map((e) => h("div", { class: "ed eng" },
      h("span", null, h("span", { class: "mono" }, e.origin), " ", h("b", null, PERM_KIND[e.kind] || e.kind), ": ", e.decision === "allow" ? "permitido" : "bloqueado"),
      h("button", { class: "btn sm", "aria-label": "Esquecer " + (PERM_KIND[e.kind] || e.kind) + " em " + e.origin, onClick: () => send("permission_revoke", { origin: e.origin, kind: e.kind }) }, "Revogar")));
    return h("div", { class: "list-ed" }, rows, h("div", { class: "ed" }, h("button", { class: "btn", onClick: () => send("permission_revoke_all") }, "Revogar todas")));
  }

  function appIconCtl() {
    const wrap = h("div", { class: "icon-picker" });
    const customSrc = () => {
      const c = get("customAppIcon");
      return typeof c === "string" && c.startsWith("data:image/") ? c : "";
    };
    const fileInput = h("input", {
      type: "file",
      accept: "image/png,image/jpeg,image/webp,image/svg+xml",
      style: { display: "none" },
      "aria-label": "Escolher imagem de ícone",
    });
    fileInput.addEventListener("change", () => {
      const file = fileInput.files && fileInput.files[0];
      fileInput.value = "";
      if (!file) return;
      if (file.size > 512 * 1024) return T.toast.show("Escolha uma imagem de até 512 KB");
      const reader = new FileReader();
      reader.onload = () => {
        const res = String(reader.result || "");
        if (!res.startsWith("data:image/")) return T.toast.show("Formato de imagem não suportado");
        S.updateSettings((s) => { s.customAppIcon = res; s.appIcon = "custom"; });
        T.theme.applyIcon(S.settings());
        lastKey = keyOf();
        paint();
      };
      reader.readAsDataURL(file);
    });

    function paint() {
      const active = get("appIcon") || "koi-day";
      const custom = customSrc();
      const opts = [
        { id: "koi-day", label: "Koi — Dia", src: "assets/icon-koi-day.svg" },
        { id: "koi-night", label: "Koi — Noite", src: "assets/icon-koi-night.svg" },
      ];
      if (custom) opts.push({ id: "custom", label: "Personalizado", src: custom });

      const cards = opts.map((o) => h("button", {
        class: "icon-opt",
        dataset: { iconId: o.id },
        "aria-pressed": String(active === o.id),
        onClick: () => { set("appIcon", o.id); T.theme.applyIcon(S.settings()); paint(); },
      }, h("img", { src: o.src, alt: o.label }), h("span", null, o.label)));

      const uploadBtn = h("button", { class: "btn", onClick: () => fileInput.click() }, T.icon("plus", 14), custom ? "Trocar imagem…" : "Adicionar imagem…");
      const clearBtn = custom ? h("button", {
        class: "btn ghost",
        onClick: () => {
          S.updateSettings((s) => { s.customAppIcon = ""; if (s.appIcon === "custom") s.appIcon = "koi-day"; });
          T.theme.applyIcon(S.settings());
          lastKey = keyOf();
          paint();
        },
      }, "Remover personalizado") : null;

      mount(wrap, h("div", { class: "icon-opts" }, cards), h("div", { class: "icon-actions" }, uploadBtn, clearBtn, fileInput));
    }
    paint();
    return wrap;
  }

  function aboutCtl() {
    const src = T.theme && T.theme.iconSrc ? T.theme.iconSrc(S.settings()) : "assets/icon-koi-day.svg";
    return h("div", { style: { display: "grid", gap: ".875rem", width: "100%" } },
      h("div", { style: { display: "flex", gap: ".875rem", alignItems: "center" } },
        h("div", { class: "about-mark" }, h("img", { class: "app-icon-img about-icon-img", src, alt: "Godri" })),
        h("div", null, h("b", { style: { fontSize: "1.125rem", fontFamily: "var(--font-display)" } }, "Godri"), h("div", { class: "sub", style: { color: "var(--text-3)" } }, "Navegador híbrido: Servo e Chromium lado a lado."))),
      h("div", { class: "mono-note" }, "Servo renderiza páginas leves e abertas. Chromium cuida do que precisa de compatibilidade total. A interface que você vê aqui é HTML dentro de uma camada WebView2."));
  }

  /* ---------- schema ---------- */
  const R = (o) => o;
  const CATS = [
    { id: "geral", title: "Geral", icon: "sliders", lead: "Como o Godri abre e o que mostra ao começar.", rows: [
      R({ label: "PDF: orientação", desc: "Como a página sai ao salvar como PDF.", type: "seg", path: "pdfOrientation", kw: "pdf imprimir print orientacao paisagem retrato", options: [["portrait", "Retrato"], ["landscape", "Paisagem"]] }),
      R({ label: "PDF: margens", desc: "Normal tem cerca de 1 cm; sem margem vai até a borda da folha.", type: "seg", path: "pdfMargins", kw: "pdf imprimir margem margens", options: [["normal", "Normal"], ["small", "Pequena"], ["none", "Nenhuma"]] }),
      R({ label: "PDF: papel", desc: "Tamanho da folha ao salvar como PDF.", type: "seg", path: "pdfPaper", kw: "pdf imprimir papel a4 carta letter legal oficio", options: [["a4", "A4"], ["letter", "Carta"], ["legal", "Ofício"]] }),
      R({ label: "PDF: cabeçalho e rodapé", desc: "Imprime título, endereço, data e número da página nas bordas.", type: "toggle", path: "pdfHeaderFooter", kw: "pdf imprimir cabecalho rodape header footer" }),
      R({ label: "PDF: imprimir fundos", desc: "Inclui cores e imagens de fundo da página.", type: "toggle", path: "pdfBackgrounds", kw: "pdf imprimir fundo background cores" }),
      R({ label: "Exportar e importar configurações", desc: "Copia suas opções como texto ou cola um texto copiado de outro computador. Só entram opções de aparência e comportamento. Ficam de fora busca, página inicial, HTTPS, bloqueador, limpeza ao fechar, pasta de downloads, cidade e agente de IA: essas você muda aqui, à mão.", type: "custom", col: true, kw: "exportar importar backup configurações json copiar colar", render: transferCtl }),
      R({ label: "Pasta de downloads", desc: "Onde os arquivos baixados e os PDFs são salvos. Só pastas locais deste computador; se a pasta sumir, o Godri volta para Downloads.", type: "custom", kw: "download baixar pasta folder diretorio salvar pdf", render: downloadDirCtl }),
      R({ label: "Perguntar onde salvar cada arquivo", desc: "Abre a janela \"Salvar como\" a cada download. Cancelar a janela cancela o download. Um arquivo que já existe nunca é substituído: o novo ganha um número no nome.", type: "toggle", path: "askDownloadLocation", kw: "download baixar perguntar onde salvar como pasta" }),
      R({ label: "Mostrar o arquivo ao terminar", desc: "Abre a pasta com o arquivo selecionado quando o download termina. O arquivo em si nunca é aberto.", type: "toggle", path: "revealDownloads", kw: "download baixar abrir pasta terminar concluído" }),
      R({ label: "Restaurar a sessão anterior", desc: "Reabre as abas da última vez ao iniciar.", type: "toggle", path: "restoreSession" }),
      R({ label: "Mostrar botão Página inicial", desc: "Põe o botão de casa na barra de ferramentas, depois de Recarregar.", type: "toggle", path: "showHomeButton", kw: "home casa pagina inicial botao" }),
      R({ label: "Página inicial", desc: "Endereço aberto pelo botão de casa. Use godri://start para a página inicial do Godri.", type: "text", path: "homePage", placeholder: "godri://start" }),
    ] },
    { id: "perfis", title: "Perfis", icon: "settings", lead: "Cada perfil tem dados, cookies, senhas, extensões e configurações próprios, em uma janela separada. Chaves de IA e o pipe do agente continuam compartilhados entre os perfis.", rows: [
      R({ label: "Perfis", desc: "Abra outro perfil em uma nova janela, renomeie (o slug e as pastas ficam iguais), mude a cor do perfil ativo, remova um perfil com confirmação ou crie um novo copiando opcionalmente favoritos, histórico e configurações do perfil padrão. O perfil padrão nunca pode ser removido; senhas, cookies e chaves nunca são copiados.", type: "custom", col: true, kw: "perfil perfis remover renomear copiar avatar cor criar janela", render: profilesCtl }),
    ] },
    { id: "aparencia", title: "Aparência", icon: "paint", lead: "Tema, cor de destaque e densidade da interface.", rows: [
      R({ label: "Layout", desc: "Posição das abas, estilo das pilhas, densidade e barra de status de uma vez. Não muda tema nem cores.", type: "custom", col: true, kw: "layout preset predefinição abas lateral compacto foco", render: presetsCtl }),
      R({ label: "Tema", desc: "Sistema segue o modo do Windows.", type: "seg", path: "theme", options: [["dark", "Escuro"], ["light", "Claro"], ["system", "Sistema"]] }),
      R({ label: "Tema por descrição", desc: "Escreva o tema em poucas palavras (português ou inglês): escuro, claro, quente, vivaldi, verde, sistema… A escolha é local e determinística, sem IA.", type: "custom", col: true, kw: "tema descrição ia theme descrever claro escuro quente", render: () => T.aiTools.themeCtl() }),
      R({ label: "Estilo do tema escuro", desc: "Koi: tinta escura com acento crisântemo. Vivaldi: cinzas lisos, sem bordas. Quente: marrons e laranja.", type: "seg", path: "themeStyle", options: [["koi", "Koi"], ["vivaldi", "Vivaldi"], ["warm", "Quente"]] }),
      R({ label: "Agendar tema", desc: "Troca entre claro e escuro nos horários abaixo e ignora a escolha de tema acima.", type: "toggle", path: "themeSchedule.enabled" }),
      R({ label: "Horários do tema", desc: "Claro a partir da primeira hora, escuro a partir da segunda.", type: "custom", kw: "agendar horário claro escuro schedule", render: scheduleCtl }),
      R({ label: "Seguir o sol", desc: "Em vez dos horários fixos, troca ao nascer e ao pôr do sol da cidade. O nome da cidade vai ao Open-Meteo, que devolve a posição; só o nome e a posição ficam guardados.", type: "custom", col: true, kw: "sol nascer por do sol sunrise sunset agendar tema", render: sunCtl }),
      R({ label: "Cor de destaque", desc: "Usada em abas ativas, foco e botões principais.", type: "custom", col: true, kw: "accent cor", render: accentCtl }),
      R({ label: "Ícone do navegador", desc: "Escolha entre os ícones Koi (Dia e Noite) ou envie a sua própria imagem para a barra e menus.", type: "custom", col: true, kw: "icone icon logo koi peixe imagem personalizar", render: appIconCtl }),
      R({ label: "Editor de temas", desc: "Cores, raio dos cantos, salvar, importar e exportar.", type: "custom", kw: "tema editor cores importar exportar", render: () => h("button", { class: "btn", onClick: () => T.themeEditor.open() }, "Abrir editor") }),
      R({ label: "Densidade", desc: "Compacta reduz alturas de barras e listas.", type: "seg", path: "density", options: [["comfortable", "Confortável"], ["compact", "Compacta"]] }),
      R({ label: "Zoom da interface", desc: "Escala toda a interface, não as páginas.", type: "slider", path: "uiZoom", min: 80, max: 150, step: 5, to: (v) => Math.round(v * 100), from: (v) => v / 100, fmt: (v) => v + "%" }),
      R({ label: "Barra de status", desc: "Zoom, memória e relógio no rodapé.", type: "toggle", path: "showStatusBar" }),
      R({ label: "Esconder a barra de ferramentas", desc: "Recolhe a barra a uma faixa fina quando o mouse sai dela. Ela volta ao passar o mouse, ao focar o endereço ou ao abrir um menu.", type: "toggle", path: "autoHideUi", kw: "auto esconder ocultar barra ferramentas hide" }),
      R({ label: "Botões da barra", desc: "Mostre, esconda ou mude a ordem dos botões ao lado do endereço.", type: "custom", col: true, kw: "barra ferramentas botoes ordem esconder toolbar editor", render: toolbarCtl }),
    ] },
    { id: "navegador", title: "Navegador padrão", icon: "globe", lead: "Registro do Godri como candidato a navegador padrão no Windows.", rows: [
      R({ label: "Navegador padrão", desc: "Registra este executável nas chaves do Windows e mostra o que falta para ser o padrão. O Windows exige que você confirme nas Configurações dele.", type: "custom", col: true, kw: "navegador padrao default browser registrar windows aplicativos", render: defaultBrowserCtl }),
    ] },
    { id: "abas", title: "Abas", icon: "tabs", lead: "Posição, comportamento e agrupamento automático.", rows: [
      R({ label: "Posição das abas", desc: "Em barra no topo ou embaixo, ou em lista vertical à esquerda ou à direita.", type: "seg", path: "tabPosition", options: [["top", "Topo"], ["bottom", "Embaixo"], ["left", "Esquerda"], ["right", "Direita"]] }),
      R({ label: "Onde abre a aba nova", desc: "No fim da barra ou logo depois da aba ativa. Abas fixadas nunca recebem a nova aba no meio delas.", type: "seg", path: "newTabAt", kw: "nova aba posição abrir ao lado fim", options: [["end", "No fim"], ["afterActive", "Ao lado da ativa"]] }),
      R({ label: "Ao fechar a aba ativa", desc: "A vizinha da direita (ou a última) ou a que você usou por último no mesmo espaço de trabalho.", type: "seg", path: "closeTabTo", kw: "fechar aba ativa próxima recente vizinha", options: [["neighbor", "Vizinha"], ["recent", "Mais recente"]] }),
      R({ label: "Ctrl+Tab", desc: "Alterna pelas abas na ordem de uso (a última que você viu primeiro) ou na ordem da barra.", type: "seg", path: "tabCycle", kw: "ctrl tab alternar ordem uso posição", options: [["recent", "Ordem de uso"], ["order", "Ordem da barra"]] }),
      R({ label: "Pilhas de abas", desc: "Em linha mostra todas as abas da pilha na barra. Dois níveis põe uma aba por pilha e as abas dela numa segunda linha; na lista vertical vira sanfona (só a pilha ativa fica aberta).", type: "seg", path: "stackStyle", options: [["flat", "Em linha"], ["two", "Dois níveis"]] }),
      R({ label: "Agrupar abas automaticamente", desc: "O Godri sugere grupos; você aceita ou recusa.", type: "toggle", path: "autoGroup" }),
      R({ label: "Grupos de abas", desc: "Renomeie os grupos existentes.", type: "custom", col: true, kw: "grupo rename renomear", render: groupsCtl }),
    ] },
    { id: "paginas", title: "Páginas da web", icon: "globe", lead: "Como as páginas abrem, antes de qualquer ajuste por site.", rows: [
      R({ label: "Zoom padrão das páginas", desc: "Vale para todo site sem zoom próprio. O zoom que você escolhe num site continua valendo para ele. Abas já abertas mudam na próxima navegação.", type: "slider", path: "defaultZoom", min: 50, max: 300, step: 5, kw: "zoom página tamanho letra acessibilidade", to: (v) => Math.round(v * 100), from: (v) => v / 100, fmt: (v) => v + "%" }),
      R({ label: "Automações por site", desc: "Quando uma aba web do Chromium termina de carregar, aplica a ação escolhida se o endereço combinar com o site. *.example.com vale para o site e os subdomínios. Abas da IA e privadas ficam de fora. Até 20 regras.", type: "custom", col: true, kw: "automações automação regras site leitura silenciar reader mute", render: () => T.aiTools.automationsCtl(), paths: ["automations"] }),
    ] },
    { id: "desempenho", title: "Desempenho", icon: "bolt", lead: "Memória e abas em segundo plano. Abas com som, em download ou com formulário alterado não são descarregadas.", rows: [
      R({ label: "Hibernar abas inativas", desc: "Descarrega o motor depois deste tempo sem uso. 0 = nunca.", kw: "memória hibernação ram", type: "slider", path: "hibernateMinutes", min: 0, max: 120, step: 5, fmt: (v) => (v === 0 ? "Nunca" : v + " min") }),
      R({ label: "Teto de memória", desc: "Quando o Godri e seus processos passam deste valor, a aba parada há mais tempo é descarregada, uma por vez. 0 = sem teto.", type: "slider", path: "memoryCeilingMb", min: 0, max: 8192, step: 256, kw: "memória ram limite teto", fmt: (v) => (v === 0 ? "Sem teto" : (v / 1024).toFixed(v % 1024 ? 2 : 0).replace(/\.?0+$/, "") + " GB") }),
      R({ label: "Liberar memória agora", desc: "Hibernar as abas em segundo plano. Ficam de fora as ativas, fixadas, com som ou com formulário alterado; nada acontece durante um download.", type: "custom", kw: "memória liberar hibernar agora ram", render: () => h("button", { class: "btn", onClick: () => T.panels.hibernateIdle() }, T.icon("moon", 14), "Hibernar abas inativas") }),
    ] },
    { id: "paineis", title: "Painéis", icon: "panel", lead: "O painel lateral e quais atalhos aparecem na barra.", rows: [
      R({ label: "Lado do painel", desc: "A barra de ícones e o painel ficam deste lado.", type: "seg", path: "panelSide", options: [["left", "Esquerda"], ["right", "Direita"]] }),
      R({ label: "Painéis visíveis", desc: "Escolha o que aparece na barra lateral.", type: "custom", col: true, kw: "favoritos downloads histórico notas leitura janela memória", render: panelsCtl }),
    ] },
    { id: "inicio", title: "Página inicial", icon: "home", lead: "Atalhos, widgets e fundo da página godri://start.", rows: [
      R({ label: "Widget de relógio", type: "toggle", path: "startPage.showClock" }),
      R({ label: "Widget de clima", desc: "Usa Open-Meteo. Só consulta se houver cidade definida.", type: "toggle", path: "startPage.showWeather" }),
      R({ label: "Widget de favoritos", desc: "Os favoritos mais recentes, direto na página inicial.", type: "toggle", path: "startPage.showBookmarks" }),
      R({ label: "Widget de recentes", desc: "As últimas páginas visitadas.", type: "toggle", path: "startPage.showHistory" }),
      R({ label: "Widget do Godri", desc: "Abas por motor, hibernadas e memória. Dados reais.", type: "toggle", path: "startPage.showStats" }),
      R({ label: "Cidade do clima", desc: "Ex.: Salvador. A cidade é enviada ao Open-Meteo para buscar a previsão.", type: "text", path: "startPage.city", placeholder: "Sua cidade" }),
      R({ label: "Fundo", desc: "Textura sutil atrás dos atalhos.", type: "custom", kw: "background fundo", render: bgCtl }),
      R({ label: "Atalhos (speed dial)", desc: "Para organizar por grupo, use a própria página inicial.", type: "custom", col: true, kw: "speed dial atalhos sites", render: dialCtl }),
    ] },
    { id: "busca", title: "Barra de endereço e busca", icon: "search", lead: "O que acontece quando você digita texto que não é um endereço.", rows: [
      R({ label: "Mecanismo de busca", desc: "Usado na barra de endereço e na caixa da página inicial.", type: "select", path: "searchEngine", options: searchOptions }),
      R({ label: "Sugestões de pesquisa", desc: "Mostra as sugestões do mecanismo de busca ao digitar. Envia o que você digita a ele; desligado por padrão.", type: "toggle", path: "searchSuggest", kw: "sugestoes pesquisa busca autocompletar privacidade" }),
      R({ label: "Busca semântica no histórico", desc: "Desligado por padrão. Com um modelo de IA configurado, indexa o histórico para achar páginas por significado. Sai do computador só o título e o site (resumo curto, sem o endereço completo nem URL com consulta) e o texto que você digita na barra. Abas privadas, abas de agente e páginas com Authorization nunca entram. O índice fica em semantic.bin no perfil e é apagado ao limpar o histórico.", type: "toggle", path: "semanticHistory", kw: "semantica embeddings historico busca significado ia privacidade" }),
      R({ label: "Apelidos de busca", desc: "Na barra de endereço, digite o apelido, um espaço e a busca. Ex.: g rust abre a busca do Google.", type: "custom", col: true, kw: "nickname apelido atalho busca", render: nicknamesCtl }),
      R({ label: "Mecanismos personalizados", desc: "Crie o seu: nome, apelido e o endereço da busca com %s no lugar do texto. O apelido funciona na barra de endereço e o mecanismo pode ser o padrão acima.", type: "custom", col: true, kw: "custom engine mecanismo personalizado busca nickname apelido", render: enginesCtl }),
    ] },
    { id: "motores", title: "Motores", icon: "bolt", lead: "Opções avançadas: quem desenha as páginas e detalhes técnicos. O Godri escolhe o motor sozinho.", rows: [
      R({ label: "Política de motor", type: "opts", col: true, path: "enginePolicy", kw: "servo chromium motor engine automático", options: [
        ["auto", "Automático", "O Godri escolhe por página: Servo para o que ele renderiza bem, Chromium para o resto.", ""],
        ["servo", "Sempre Servo", "Motor em Rust, leve e independente. Algumas páginas complexas podem quebrar.", "servo"],
        ["chromium", "Sempre Chromium", "Máxima compatibilidade com a web, com mais memória.", "chromium"]] }),
      R({ label: "Mostrar detalhes técnicos", desc: "Mostra o motor da página (Servo ou Chromium) na barra de endereço e na barra de status, e o uso de memória. Desligado, o Godri escolhe o motor sozinho.", type: "toggle", path: "showTechDetails", kw: "motor engine memória chromium servo técnico" }),
      R({ label: "Gestos do mouse", desc: "Segure o botão direito e arraste. Funciona em abas Chromium e Servo, inclusive dentro de iframes no Chromium.", type: "toggle", path: "gestures", kw: "gesto mouse arrastar gesture" }),
      R({ label: "Gestos de dois botões (rocker)", desc: "Segure um botão e clique no outro: direito + esquerdo volta, esquerdo + direito avança. Funciona em abas Chromium e Servo.", type: "toggle", path: "rocker", kw: "rocker gesto dois botões voltar avançar" }),
      R({ label: "O que cada gesto faz", desc: "Escolha a ação de cada movimento. Ações iguais em movimentos diferentes são permitidas.", type: "custom", col: true, kw: "gesto mouse arrastar gesture ação voltar avançar recarregar", render: gesturesCtl, paths: ["gestureMap"] }),
    ] },
    { id: "privacidade", title: "Privacidade", icon: "shield", lead: "O que o Godri guarda e o que sai da sua máquina.", rows: [
      R({ label: "Bloqueador de anúncios e rastreadores", desc: "Bloqueia pedidos de rede por listas públicas (EasyList e EasyPrivacy), em abas Chromium e Servo. Ao ligar, o Godri baixa as listas por HTTPS e as atualiza toda semana. Em abas Chromium, o modo com anúncios também esconde os espaços vazios que sobram.", type: "seg", path: "adblock", kw: "anuncios ads rastreadores trackers bloqueador adblock privacidade", options: [["off", "Desligado"], ["trackers", "Só rastreadores"], ["ads", "Rastreadores e anúncios"]] }),
      R({ label: "Listas e créditos", desc: "EasyList e EasyPrivacy (easylist.to; GPL-3 ou CC BY-SA 3.0). No modo com anúncios, também uBlock filters e Quick fixes, de Raymond Hill e colaboradores (uBlock Origin, github.com/uBlockOrigin/uAssets; GPL-3.0). As listas são baixadas por HTTPS e não vêm dentro do Godri. Só as listas do uBlock podem injetar scriptlets nas páginas, e quem as roda é código próprio do Godri.", type: "info", kw: "listas créditos licença gpl ublock easylist scriptlet" }),
      R({ label: "Sites sem bloqueio", desc: "O bloqueador fica desligado nestes sites e nos subdomínios deles.", type: "custom", col: true, kw: "exceção site liberar permitir adblock", render: allowCtl }),
      R({ label: "Ícones dos sites", desc: "Busca o ícone de cada site no DuckDuckGo. Desligado, mostra a inicial e nada sai da sua máquina.", type: "toggle", path: "remoteFavicons", kw: "favicon icone" }),
      R({ label: "Salvar e preencher senhas", desc: "O Chromium oferece salvar a senha ao entrar num site e preenche depois. As senhas ficam neste computador, cifradas pelo Windows; o Godri não as lê nem as envia. Só abas Chromium suas: abas da IA e painéis nunca preenchem.", type: "toggle", path: "passwords", kw: "senha password autofill preencher salvar login" }),
      R({ label: "Só HTTPS", desc: "Abre páginas http:// da web como https://. Endereços locais, redes internas e portas explícitas (como localhost:3000) ficam como estão. Se o site não tiver HTTPS, digite o endereço de novo para abri-lo como http. Vale só para abas Chromium.", type: "toggle", path: "httpsOnly", kw: "https http seguro criptografia upgrade só https" }),
      R({ label: "Limpar ao fechar", desc: "Desligado por padrão. Ao fechar o Godri, apaga o que você marcar. Se o motor não terminar a tempo, a limpeza acontece na próxima abertura, antes de qualquer aba carregar. Não roda se outro Godri estiver aberto no mesmo perfil. Senhas salvas e preenchimento nunca são apagados. Também não são apagados: favoritos, notas, lista de leitura, sessões e layouts salvos, painéis, zoom e ajustes por site e grupos de abas.", type: "custom", col: true, kw: "limpar ao fechar cookies cache apagar sair privacidade", render: clearOnCloseCtl }),
      R({ label: "Permissões dos sites", desc: "Câmera, microfone, localização, notificações, área de transferência e vários downloads. O padrão é perguntar; só aparece aqui o que você pediu para lembrar. Limpar ao fechar só apaga isto se você marcar a opção.", type: "custom", col: true, kw: "permissões permissao camera microfone localizacao notificacoes clipboard revogar sites", render: permissionsCtl }),
      R({ label: "Histórico de navegação", desc: "Apaga todas as páginas visitadas. Não dá para desfazer.", type: "custom", kw: "limpar clear history", render: privacyCtl }),
      R({ label: "Ícones dos sites", desc: "Os favicons vêm do DuckDuckGo (icons.duckduckgo.com), que recebe o domínio de cada site que você abre. O clima, se ativo, envia a cidade ao Open-Meteo.", type: "info" }),
    ] },
    { id: "rede", title: "Rede", icon: "shield", lead: "Como o Godri chega à internet.", rows: [
      R({ label: "Proxy", desc: "Escolha o proxy do Windows (padrão), nenhum, ou um proxy HTTP seu. Vale para as abas Chromium e Servo, para sugestões e para listas. Você precisa reiniciar o Godri para a mudança valer. Endereços locais não passam pelo proxy.", type: "custom", col: true, kw: "proxy rede http empresa escola vpn", render: proxyCtl }),
      R({ label: "Aviso", desc: "Com um proxy manual, todo o seu tráfego passa por quem o administra, que pode ver os sites que você abre. Use só um proxy em que você confia. Usuário e senha de proxy não são aceitos aqui.", type: "info" }),
    ] },
    { id: "modelo-ia", title: "Modelo de IA", icon: "bolt", lead: "Escolha o modelo que responde no assistente, na tradução e na pesquisa. Sem escolha, a IA fica desligada e nada sai do seu computador.", rows: [
      R({ label: "Provedor, modelo e chave", type: "custom", col: true, kw: "ia modelo provedor chave api openai anthropic ollama lm studio assistente", render: () => T.aiSettings.build() }),
      R({ label: "Skills do assistente", desc: "Trechos de prompt com nome. No painel do assistente, um clique acrescenta o texto à pergunta; nada é enviado sozinho. Até 20 skills, nome com 40 caracteres e texto com 2000.", type: "custom", col: true, kw: "skills prompt atalhos assistente ia", render: () => T.aiTools.skillsCtl(), paths: ["aiSkills"] }),
      R({ label: "Servidores MCP", desc: "Servidores Model Context Protocol para testar a conexão. O teste faz só o aperto de mão JSON-RPC (initialize e notifications/initialized), sem chamar ferramentas. Tokens e cabeçalhos não são guardados aqui. https para a internet; http só para este computador. Até 10 servidores.", type: "custom", col: true, kw: "mcp servidor model context protocol ferramentas ia", render: () => T.aiTools.mcpCtl(), paths: ["mcpServers"] }),
      R({ label: "Instrução extra (boost)", desc: "Texto curto (até 500 caracteres) acrescentado às instruções do assistente e da tradução. Não substitui as regras sobre texto de página; vazio não muda nada.", type: "custom", col: true, kw: "boost instrução extra prompt ia assistente tradução", render: () => T.aiTools.boostCtl(), paths: ["aiBoost"] }),
    ] },
    { id: "ia", title: "IA (agentes)", icon: "shield", lead: "Deixe um agente de IA controlar abas do Godri por uma CLI local.", rows: [
      R({ label: "Modo IA", desc: "Desligado por padrão. Ligado, qualquer programa seu com o token local pode abrir e controlar abas do espaço Agentes. Essas abas usam os seus logins reais: a IA pode agir como você nos sites em que você está logado. Ligue só se confiar no agente.", type: "toggle", path: "agentMode", kw: "ia agente agent claude cli token" }),
      R({ label: "Aviso", desc: "A IA pode ser enganada por texto de uma página (injeção de prompt). Por isso o Godri pergunta antes de a IA abrir um site onde você tem sessão e antes de executar scripts num site, e bloqueia endereços locais (localhost, 192.168.x.x). A detecção de senha e cartão é heurística e não cobre tudo.", type: "info" }),
      R({ label: "Máximo de abas da IA", desc: "Acima disso a IA recebe o erro too_many_tabs.", type: "slider", path: "agentMaxTabs", min: 1, max: 16, step: 1, fmt: (v) => String(v), to: (v) => (v == null ? 8 : v), kw: "limite abas agente" }),
    ] },
    { id: "extensoes", title: "Extensões", icon: "puzzle", lead: "Extensões do Chromium (uBlock Origin Lite, Dark Reader e outras). Só funcionam em abas Chromium.", rows: [
      R({ label: "Extensões instaladas", desc: "Ligue, desligue ou remova.", type: "custom", col: true, kw: "extensão extensões extension addon complemento", render: extensionsCtl }),
      R({ label: "Aviso", desc: "Extensão é código de terceiros e pode ler e alterar as páginas que você abre. Antes de instalar, o Godri confere a assinatura do pacote e mostra as permissões. Instale só o que você conhece. Algumas funções de extensões do Chrome (como o painel lateral) ainda não existem aqui.", type: "info" }),
    ] },
    { id: "importar", title: "Importar de outro navegador", icon: "download", lead: "Traga preferências, extensões, senhas e cookies de Vivaldi, Chrome, Edge ou Brave. Tudo local, sem internet, e só depois da sua confirmação.", rows: [
      R({ label: "Importar de outro navegador", desc: "Detecta perfis instalados (somente leitura) e importa só o que você escolher. Preferências passam por uma lista segura. Senhas vêm de um CSV exportado e ficam protegidas pelo Windows (DPAPI). Cookies com App-Bound Encryption (v20) não são descriptografados: esses sites pedem novo login.", type: "custom", col: true, kw: "importar navegador vivaldi chrome edge brave senhas csv cookies extensões preferências", render: importCtl }),
      R({ label: "Aviso", desc: "Exportar senhas em CSV deixa o arquivo legível no disco até você apagá-lo; apague-o depois de importar. O Godri nunca envia esses dados pela rede e não os mostra em mensagens.", type: "info" }),
    ] },
    { id: "mods", title: "Mods de interface", icon: "layers", lead: "Pacotes de aparência, taskbar, abas e tema inspirados na comunidade (Vivaldi, Brave, Zen). Ative em um clique ou crie e compartilhe o seu em JSON.", rows: [
      R({ label: "Galeria e editor de mods", type: "custom", col: true, kw: "mod mods tema taskbar abas layout css json comunidade personalizar", render: () => T.mods.renderSettings() }),
    ] },
    { id: "atalhos", title: "Atalhos", icon: "keyboard", lead: "Funcionam enquanto o foco está na interface do Godri.", rows: [
      R({ label: "Atalhos de teclado", type: "custom", col: true, kw: "teclado keyboard shortcut", render: shortcutsCtl }),
      R({ label: "Cadeias de comandos", desc: "Uma lista de ações que roda em ordem, a partir dos Comandos rápidos (Ctrl+K). No máximo 10 passos; limpar o histórico não entra.", type: "custom", col: true, kw: "cadeia comandos macro sequência chain", render: chainsCtl }),
    ] },
    { id: "sobre", title: "Sobre", icon: "info", lead: "", rows: [R({ label: "Godri", type: "custom", col: true, render: aboutCtl, kw: "versão sobre about" })] },
  ];

  /* ---------- rendering ---------- */
  function control(r) {
    const map = { toggle: toggleCtl, seg: segCtl, slider: sliderCtl, select: selectCtl, text: textCtl, opts: optsCtl };
    if (r.type === "custom") return r.render(r);
    if (r.type === "info") return null;
    return map[r.type](r);
  }

  /* Text with every case-insensitive occurrence of `q` wrapped in <mark>; built from nodes, never from HTML. */
  function marked(text, q) {
    if (!q) return text;
    const low = text.toLowerCase(), needle = q.toLowerCase(), out = [];
    let at = 0;
    for (let i = low.indexOf(needle); i !== -1; i = low.indexOf(needle, at)) {
      if (i > at) out.push(text.slice(at, i));
      out.push(h("mark", null, text.slice(i, i + needle.length)));
      at = i + needle.length;
    }
    out.push(text.slice(at));
    return out;
  }

  function row(r, q) {
    const ctl = control(r);
    const wide = r.col || r.type === "opts";
    const title = r.type === "custom" && r.col && !r.desc ? null : h("div", { class: "st" }, h("b", null, marked(r.label, q)), r.desc ? h("span", null, marked(r.desc, q)) : null);
    if (wide) return h("div", { class: "srow col" }, title, h("div", { class: "ctl" }, ctl));
    return h("div", { class: "srow" }, title, ctl && !(ctl.classList && ctl.classList.contains("ctl")) ? h("div", { class: "ctl" }, ctl) : ctl);
  }

  const matches = (r, q) => [r.label, r.desc, r.kw].filter(Boolean).join(" ").toLowerCase().includes(q.toLowerCase());

  /* Settings a category owns: every row with a `path` (or `paths`). Rows that hold the user's own lists (sites, speed dial) have none, so a reset never deletes them. */
  const defaultAt = (path) => path.split(".").reduce((o, k) => (o == null ? o : o[k]), S.DEFAULT_SETTINGS);
  const ownedPaths = (c) => [].concat(...c.rows.map((r) => r.paths || (r.path ? [r.path] : []))).filter((p) => defaultAt(p) !== undefined);

  function resetCategory(c) {
    S.updateSettings((s) => ownedPaths(c).forEach((p) => setIn(s, p, U.clone(defaultAt(p)))));
    lastKey = keyOf();
    renderMain(true);
  }

  /* Two clicks: the first arms the button for a few seconds, the second restores. */
  function resetBar(c) {
    if (!ownedPaths(c).length) return null;
    const btn = h("button", { class: "btn", "data-reset": c.id }, "Restaurar padrões desta categoria");
    let armed = null;
    btn.addEventListener("click", () => {
      if (armed) { clearTimeout(armed); return resetCategory(c); }
      btn.textContent = "Clique de novo para confirmar";
      armed = setTimeout(() => { armed = null; btn.textContent = "Restaurar padrões desta categoria"; }, 4000);
    });
    return h("div", { class: "srow" }, h("div", { class: "st" }, h("b", null, "Restaurar padrões"), h("span", null, "Volta só as opções desta categoria. Listas suas (sites, atalhos da página inicial, grupos) ficam como estão.")), btn);
  }

  function renderMain(keepScroll) {
    if (!main) return;
    const sc = document.getElementById("internal");
    const keep = sc ? sc.scrollTop : 0;
    const q = query.trim();
    if (q) {
      const secs = CATS.map((c) => ({ c, rows: c.rows.filter((r) => matches(r, q)) })).filter((s) => s.rows.length);
      mount(main, h("h2", null, "Resultados"), h("p", { class: "lead" }, "Para \"" + q + "\""),
        secs.length ? secs.map((s) => h("div", { class: "set-sec" }, h("h3", null, s.c.title), s.rows.map((r) => row(r, q)))) : h("div", { class: "set-empty" }, T.icon("search", 24), h("p", { style: { marginTop: ".5rem" } }, "Nenhuma configuração encontrada.")));
    } else {
      const c = CATS.find((x) => x.id === S.ui.settingsCat) || CATS[0];
      mount(main, h("h2", null, c.title), c.lead ? h("p", { class: "lead" }, c.lead) : null, h("div", null, c.rows.map((r) => row(r)), resetBar(c)));
    }
    if (sc) sc.scrollTop = keepScroll ? keep : 0;
  }

  function renderNav() {
    mount(navList, CATS.map((c) => h("button", { class: "set-cat", title: c.title, "aria-current": String(!query && c.id === S.ui.settingsCat), onClick: () => { S.ui.settingsCat = c.id; query = ""; search.value = ""; renderNav(); renderMain(); } }, T.icon(c.icon, 16), h("span", { class: "set-cat-t" }, c.title))));
  }

  function build() {
    search = h("input", { class: "field", type: "search", placeholder: "Buscar configurações", "aria-label": "Buscar configurações", spellcheck: false });
    search.addEventListener("input", () => { query = search.value; renderNav(); renderMain(); });
    navList = h("div", { style: { display: "grid", gap: ".125rem" } });
    main = h("div", { class: "set-main" });
    root = h("div", { class: "set" }, h("nav", { class: "set-nav", "aria-label": "Categorias" }, h("h1", null, "Configurações"), h("div", { class: "search" }, T.icon("search", 14), search), navList), main);
    renderNav();
    renderMain();
    lastKey = keyOf();
    return root;
  }

  function update(force) {
    if (!root) return;
    const k = keyOf();
    if (!force && k === lastKey) return;
    lastKey = k;
    renderNav();
    renderMain(!force);
  }

  function goto(cat) { S.ui.settingsCat = cat; query = ""; if (search) search.value = ""; update(true); }

  T.settingsPage = { setExtensions, setDefaultBrowser, setImport, build, update, render: (force) => update(force), goto, categories: () => CATS.map((c) => ({ id: c.id, title: c.title, icon: c.icon })) };
})((window.T = window.T || {}));
