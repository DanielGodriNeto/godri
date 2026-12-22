(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store, U = T.util;
  const send = (c, f) => T.ipc.send(c, f);
  let cur = null; // {id, body, q, def, listSig}

  /* ---------- incremental list reconciliation ---------- */
  function KEY(el, key, sig) {
    el._k = key;
    el._sig = sig == null ? String(key) : String(sig);
    return el;
  }

  function flatten(out, v) {
    if (v == null || v === false) return;
    if (Array.isArray(v)) { for (const x of v) flatten(out, x); return; }
    out.push(v instanceof Node ? v : document.createTextNode(String(v)));
  }

  /* Reuse a keyed node when its content signature did not change; keep nodes that were not
     touched in place and only insert/reorder/remove what actually differs. */
  function reconcileList(parent, desired) {
    const fresh = [];
    flatten(fresh, desired);
    const oldByKey = new Map();
    for (let c = parent.firstChild; c; c = c.nextSibling) if (c._k != null) oldByKey.set(c._k, c);
    const used = new Set();
    const final = fresh.map((n) => {
      if (n._k == null) return n;
      const old = oldByKey.get(n._k);
      if (old && !used.has(old) && old._sig === n._sig) { used.add(old); return old; }
      return n;
    });
    const keep = new Set(final);
    for (let c = parent.firstChild; c;) { const next = c.nextSibling; if (!keep.has(c)) c.remove(); c = next; }
    let c = parent.firstChild;
    for (const n of final) {
      if (c === n) { c = c.nextSibling; continue; }
      parent.insertBefore(n, c);
    }
  }

  /* ---------- shared row helpers ---------- */
  function li(o) {
    const el = h("div", { class: "li" + (o.cur ? " cur" : "") + (o.hib ? " hib" : ""), role: "button", tabindex: 0, title: o.tip || null },
      o.lead || null,
      h("div", { class: "li-main" }, h("span", { class: "li-t" }, o.title), o.sub ? h("span", { class: "li-s" + (o.mono ? " mono" : "") }, o.sub) : null),
      o.tag || null, o.time ? h("span", { class: "li-time" }, o.time) : null,
      o.acts && o.acts.length ? h("span", { class: "li-act" }, o.acts) : null);
    if (o.onClick) {
      el.addEventListener("click", o.onClick);
      el.addEventListener("keydown", (e) => { if (e.key === "Enter" && e.target === el) o.onClick(e); });
    }
    if (o.onAux) el.addEventListener("auxclick", (e) => { if (e.button === 1) { e.preventDefault(); o.onAux(e); } });
    const sig = o.sig != null ? String(o.sig) : [
      o.lead ? o.lead.outerHTML : "", o.cur ? "1" : "", o.hib ? "1" : "", o.title, o.sub || "", o.mono ? "1" : "", o.tip || "", o.time || "",
      o.tag ? o.tag.textContent + "|" + o.tag.className : "",
      o.acts ? o.acts.map((a) => (a.title || "") + "|" + a.className + "|" + a.innerHTML).join("|") : "",
    ].join("\u0001");
    return o.key != null ? KEY(el, o.key, sig) : el;
  }
  const act = (icon, title, fn) => h("button", { class: "ibtn sm", title, "aria-label": title, onClick: (e) => { e.stopPropagation(); fn(e); } }, T.icon(icon, 14));
  const group = (t) => KEY(h("div", { class: "p-group" }, t), "group:" + t, t);
  const empty = (icon, title, text) => KEY(h("div", { class: "empty" }, h("div", { class: "empty-art" }, T.icon(icon, 40)), h("b", null, title), text ? h("p", null, text) : null), "empty:" + icon, [icon, title, text || ""].join("\u0001"));
  const pass = (q, ...fields) => !q || fields.some((f) => U.fuzzy(q, f || "") >= 0);
  const open = (url, e) => T.actions.navigate(url, !!(e && (e.ctrlKey || e.button === 1)));

  /* Long lists render a window of rows and grow on demand; search still scans every item. */
  const PANEL_PAGE = 100;
  const moreRow = (total, shown) => h("button", { class: "btn sm p-more", style: { alignSelf: "center", margin: "8px auto" }, onClick: () => { cur.limit += PANEL_PAGE; update(true); } }, "Mostrar mais (" + (total - shown) + ")");

  /* ---------- web panels ---------- */
  const openWebPanel = () => { const s = S.get(); return s.webPanel == null ? null : s.webPanels.find((p) => p.id === s.webPanel) || null; };
  const wpLead = (p) => h("span", { class: "wp-ini" }, (p.title || "?").trim().charAt(0).toUpperCase());

  /* Zoom steps and the phone layout switch for the open panel. */
  const ZOOM_STEP = 0.1;
  function wpTools(p) {
    const zoom = (level) => send("webpanel_zoom", { id: p.id, level });
    const pct = Math.round((p.zoom || 1) * 100);
    return [
      act("minus", "Diminuir o zoom", () => zoom((p.zoom || 1) - ZOOM_STEP)),
      h("button", { class: "ibtn sm wp-zoom", title: "Zoom do painel: clique para voltar a 100%", onClick: (e) => { e.stopPropagation(); zoom(1); } }, pct + "%"),
      act("plus", "Aumentar o zoom", () => zoom((p.zoom || 1) + ZOOM_STEP)),
      h("button", { class: "ibtn sm" + (p.mobile ? " on" : ""), title: p.mobile ? "Layout de celular ligado" : "Pedir o layout de celular", "aria-pressed": String(!!p.mobile), onClick: (e) => { e.stopPropagation(); send("webpanel_mobile", { id: p.id, mobile: !p.mobile }); } }, T.icon("phone", 14)),
    ];
  }

  function showWebPanel(id) {
    S.setUi({ panel: "web" }, "panel");
    send("webpanel_open", { id });
    render();
  }

  /* "exemplo.com" becomes "https://exemplo.com"; the core still refuses anything that is not http(s). */
  const withScheme = (url) => (/^[a-z][a-z0-9+.-]*:\/\//i.test(url) ? url : "https://" + url);

  function addWebPanelUrl(url, title) {
    const clean = url.trim();
    if (!clean) return false;
    send("webpanel_add", { url: withScheme(clean), title: title || null });
    return true;
  }

  async function addWebPanel() {
    const r = await T.dialog.ask({ title: "Novo painel web", fields: [
      { key: "url", label: "Endereço", placeholder: "https://exemplo.com" },
      { key: "title", label: "Nome (opcional)", placeholder: "Ex.: Chat" }], ok: "Adicionar" });
    if (!r || !addWebPanelUrl(r.url, r.title)) return;
    S.setUi({ panel: "web" }, "panel");
    render();
  }

  async function removeWebPanel(p) {
    const ok = await T.dialog.confirm({ title: "Remover painel web", text: "Remover \"" + p.title + "\" da lista de painéis web?", ok: "Remover" });
    if (ok) send("webpanel_remove", { id: p.id });
  }

  /* ---------- panel definitions ---------- */
  const DEFS = {
    assistant: { title: "Assistente", icon: "sparkle", search: null, list: () => T.assistant.build() },
    research: { title: "Pesquisa", icon: "search", search: null, list: () => T.obscura.build() },
    feeds: {
      title: "Feeds", icon: "rss", search: null,
      actions: () => [
        act("reload", "Atualizar os feeds", () => T.feeds.refresh()),
        act("check", "Marcar como lido", () => T.feeds.markAll()),
      ],
      list: () => T.feeds.build(),
    },
    bookmarks: {
      title: "Favoritos", icon: "bookmark", search: "Buscar favoritos",
      listSig: () => JSON.stringify(S.get().bookmarks),
      actions: () => [act("plus", "Favoritar página atual", () => T.actions.toggleBookmark())],
      list(q) {
        const items = S.get().bookmarks.filter((b) => pass(q, b.title, b.url));
        if (!items.length) return empty("bookmark", q ? "Nada encontrado" : "Nenhum favorito ainda", q ? "Tente outro termo." : "Aperte Ctrl+D em uma página para guardá-la aqui.");
        const shown = items.slice(0, cur.limit);
        const folders = {};
        shown.forEach((b) => (folders[b.folder || "Favoritos"] = folders[b.folder || "Favoritos"] || []).push(b));
        const out = Object.keys(folders).map((f) => [group(f), folders[f].map((b) => li({
          key: "bm:" + b.id,
          lead: T.favicon.make(b.url, b.title, 16), title: b.title, sub: U.host(b.url) || b.url, tip: b.url,
          onClick: (e) => open(b.url, e), onAux: (e) => open(b.url, e),
          acts: [act("trash", "Remover favorito", () => send("bookmark_remove", { id: b.id }))],
        }))]);
        if (items.length > shown.length) out.push(moreRow(items.length, shown.length));
        return out;
      },
    },
    downloads: {
      title: "Downloads", icon: "download", search: "Buscar downloads",
      listSig: () => JSON.stringify(S.get().downloads),
      list(q) {
        const items = S.get().downloads.filter((d) => pass(q, U.baseName(d.file), d.url));
        if (!items.length) return empty("download", q ? "Nada encontrado" : "Sua lista de downloads está vazia", q ? "Tente outro termo." : "Assim que você baixar algo, aparece aqui.");
        const tag = { done: ["ok", "OK"], running: ["run", "BAIXANDO"], failed: ["fail", "FALHOU"] };
        return items.map((d) => li({
          key: "dl:" + d.id,
          lead: T.icon("file", 16), title: U.baseName(d.file), sub: U.host(d.url) || d.url, tip: d.file,
          tag: h("span", { class: "tag " + tag[d.state][0] }, tag[d.state][1]),
          onClick: () => send("download_open", { id: d.id }),
          acts: [act("folder", "Mostrar na pasta", () => send("download_open", { id: d.id }))],
        }));
      },
    },
    history: {
      title: "Histórico", icon: "history", search: "Buscar no histórico",
      listSig: () => JSON.stringify(S.get().history),
      actions: () => [act("trash", "Limpar histórico", () => clearHistory())],
      list(q) {
        const items = S.get().history.filter((x) => pass(q, x.title, x.url));
        if (!items.length) return empty("history", q ? "Nada encontrado" : "Seu histórico está vazio", q ? "Tente outro termo." : "As páginas que você visitar aparecem aqui.");
        const shown = items.slice(0, cur.limit);
        const out = []; let day = "";
        shown.forEach((x) => {
          const d = U.dayLabel(x.time);
          if (d !== day) { out.push(group(d)); day = d; }
          out.push(li({
            key: "hist:" + x.id,
            lead: T.favicon.make(x.url, x.title, 16), title: x.title || x.url, sub: U.host(x.url), time: U.hhmm(x.time), tip: x.url,
            onClick: (e) => open(x.url, e), onAux: (e) => open(x.url, e),
            acts: [act("close", "Remover do histórico", () => send("history_remove", { id: x.id }))],
          }));
        });
        if (items.length > shown.length) out.push(moreRow(items.length, shown.length));
        return out;
      },
    },
    notes: {
      title: "Notas", icon: "note", search: "Buscar notas",
      listSig: () => JSON.stringify(S.get().notes),
      tools: noteComposer,
      list(q) {
        const items = S.get().notes.filter((n) => pass(q, n.text, n.url, n.quote));
        if (!items.length) return empty("note", q ? "Nada encontrado" : "Nenhuma nota ainda", q ? "Tente outro termo." : "Escreva na caixa acima para guardar uma ideia.");
        return items.map(noteCard);
      },
    },
    localnotes: {
      title: "Notas locais", icon: "note", search: "Buscar notas locais",
      listSig: () => JSON.stringify([S.get().localNotes, S.get().localNotesWarning]),
      tools: localNoteComposer,
      list(q) {
        const out = [];
        const warning = S.get().localNotesWarning;
        if (warning) out.push(h("div", { class: "note-warn", role: "status" }, T.icon("warn", 14), h("span", null, warning)));
        const items = (S.get().localNotes || []).filter((n) => pass(q, n.title, n.body));
        if (!items.length) {
          out.push(empty("note", q ? "Nada encontrado" : "Nenhuma nota local", q ? "Tente outro termo." : "Use a caixa acima para criar uma nota que fica só neste computador."));
          return out;
        }
        return out.concat(items.map(localNoteCard));
      },
    },
    reading: {
      title: "Lista de leitura", icon: "reading", search: "Buscar na lista",
      listSig: () => JSON.stringify(S.get().reading),
      actions: () => [act("plus", "Salvar página atual", () => { const t = S.activeTab(); if (t && !U.isInternal(t.url)) send("reading_add", { url: t.url, title: t.title }); else T.toast.show("Abra uma página para salvar"); })],
      list(q) {
        const items = S.get().reading.filter((r) => pass(q, r.title, r.url));
        if (!items.length) return empty("reading", q ? "Nada encontrado" : "Sua lista de leitura está vazia", q ? "Tente outro termo." : "Aperte o + acima para salvar a página que você está vendo.");
        return items.map((r) => li({
          key: "read:" + r.id,
          lead: T.favicon.make(r.url, r.title, 16), title: r.title, sub: U.host(r.url), tip: r.url,
          onClick: (e) => open(r.url, e), onAux: (e) => open(r.url, e),
          acts: [act("check", "Marcar como lida", () => send("reading_remove", { id: r.id }))],
        }));
      },
    },
    window: {
      title: "Janelas e abas", icon: "window", search: "Buscar abas",
      listSig: () => JSON.stringify([S.ui.workspace, S.allWorkspaces(), S.get().tabs.map((t) => [t.id, t.title, t.url, t.engine, t.active, t.hibernated, t.group, S.tabWs(t)]), S.get().groups, S.get().sessions, S.get().tileLayouts || []]),
      actions: () => [act("layout", "Salvar layout lado a lado", () => T.tiling.saveLayout()), act("plus", "Salvar todas as abas como sessão", () => saveSession(null))],
      list(q) {
        const out = [];
        S.allWorkspaces().forEach((ws) => {
          const tabs = S.wsTabs(ws).filter((t) => pass(q, t.title, t.url));
          if (!tabs.length && q) return;
          out.push(KEY(h("div", { class: "tree-ws" }, T.icon("layers", 14), ws, h("span", { class: "chip num" }, tabs.length), act("plus", "Salvar o espaço \"" + ws + "\" como sessão", () => saveSession(ws))), "ws:" + ws, [ws, tabs.length].join("\u0001")));
          const seen = new Set();
          tabs.forEach((t) => {
            if (t.group && !seen.has(t.group)) { seen.add(t.group); out.push(KEY(h("div", { class: "tree-g" }, h("i", { style: { background: S.groupInfo(t.group).color } }), t.group), "grp:" + ws + ":" + t.group, [t.group, S.groupInfo(t.group).color].join("\u0001"))); }
            const row = tabRow(t);
            out.push(KEY(h("div", { class: t.group ? "indent" : "" }, row), "row:" + t.id, row._sig + "\u0001" + (t.group || "")));
          });
          if (!tabs.length) out.push(KEY(h("div", { class: "p-group" }, "Sem abas"), "ws-empty:" + ws, ws));
        });
        return out.concat(layoutList(q), sessionList(q));
      },
    },
    memory: { title: "Memória", icon: "memory", search: "Buscar abas", tools: memoryTools, listSig: () => JSON.stringify([S.get().memory, S.get().tabs.map((t) => [t.id, t.url, t.title, t.engine, t.active, t.hibernated])]), list: memoryList },
    web: {
      get title() { const p = openWebPanel(); return p ? p.title : "Painéis web"; },
      icon: "plus", search: null,
      sig: () => { const p = openWebPanel(); return p ? [p.id, p.title, p.zoom, p.mobile].join() : "-"; },
      listSig: () => { const p = openWebPanel(); return p ? [p.id, p.title, p.zoom, p.mobile].join() : JSON.stringify(S.get().webPanels); },
      actions: () => (openWebPanel()
        ? [act("back", "Voltar à lista de painéis", () => send("webpanel_close")), ...wpTools(openWebPanel()), act("trash", "Remover este painel web", () => removeWebPanel(openWebPanel()))]
        : [act("plus", "Adicionar painel web", addWebPanel)]),
      list: () => {
        if (openWebPanel()) return KEY(h("div", { class: "wp-host" }), "web-host", "host");
        const items = S.get().webPanels;
        if (!items.length) return empty("plus", "Nenhum painel web", "Adicione um site, como chat, tradutor ou calendário, para vê-lo na lateral sem abrir uma aba.");
        return items.map((p) => li({ key: "web:" + p.id, title: p.title, sub: U.host(p.url), mono: true, lead: wpLead(p), onClick: () => showWebPanel(p.id),
          acts: [act("trash", "Remover painel web", () => removeWebPanel(p))] }));
      },
    },
  };

  /* ---------- saved sessions ---------- */
  async function saveSession(ws) {
    const r = await T.dialog.ask({
      title: ws ? "Salvar o espaço \"" + ws + "\"" : "Salvar sessão",
      text: "Guarda as abas e os espaços para abrir depois. Uma sessão com o mesmo nome é substituída.",
      fields: [{ key: "name", label: "Nome da sessão", placeholder: ws || "Ex.: Pesquisa da faculdade" }], ok: "Salvar",
    });
    if (r) send("session_save", { name: r.name, workspace: ws });
  }

  async function deleteSession(s) {
    if (await T.dialog.confirm({ title: "Excluir sessão", text: "Excluir a sessão \"" + s.name + "\"? As abas abertas não mudam.", ok: "Excluir" })) send("session_delete", { id: s.id });
  }

  function sessionList(q) {
    const items = S.get().sessions.filter((s) => pass(q, s.name));
    if (!items.length) return q ? [] : [group("Sessões salvas"), KEY(h("div", { class: "p-group" }, "Use + para salvar as abas abertas."), "sess-empty", "")];
    return [group("Sessões salvas")].concat(items.map((s) => li({
      key: "sess:" + s.id,
      lead: T.icon("layers", 16), title: s.name, tip: "Abrir ao lado das abas atuais",
      sub: s.tabs + (s.tabs === 1 ? " aba" : " abas") + " · " + s.workspaces.join(", "),
      time: U.dayLabel(s.time),
      onClick: () => send("session_open", { id: s.id }),
      acts: [act("trash", "Excluir sessão", () => deleteSession(s))],
    })));
  }

  /* Saved tile layouts of the workspace being viewed; a click brings one back. */
  function layoutList(q) {
    const items = (S.get().tileLayouts || []).filter((l) => l.workspace === S.ui.workspace && pass(q, l.name));
    if (!items.length) return [];
    return [group("Layouts lado a lado")].concat(items.map((l) => li({
      key: "layout:" + l.id,
      lead: T.icon("layout", 16), title: l.name, tip: "Abrir as páginas deste layout lado a lado",
      sub: l.count + " páginas",
      onClick: () => T.tiling.applyLayout(l.id),
      acts: [act("trash", "Excluir layout", () => T.tiling.deleteLayout(l.id))],
    })));
  }

  function tabRow(t) {
    return li({
      key: "tab:" + t.id,
      lead: T.favicon.make(t.url, t.title, 16), title: t.title, sub: t.engine === "internal" ? "Interno" : t.engine === "servo" ? "Servo" : "Chromium", cur: t.active, hib: t.hibernated, tip: t.url,
      tag: t.hibernated ? h("span", { class: "tag" }, "Zzz") : null,
      onClick: () => T.actions.selectTab(t.id),
      acts: [act("close", "Fechar aba", () => T.actions.closeTab(t.id))],
    });
  }

  /* ---------- local notes (saved only on this computer) ---------- */
  function localNoteComposer() {
    const title = h("input", { class: "field", type: "text", placeholder: "Título da nota", "aria-label": "Título da nova nota local", spellcheck: false, maxlength: "200" });
    const body = h("textarea", { class: "field", rows: 3, placeholder: "Escreva a nota… (fica só neste computador)", "aria-label": "Texto da nova nota local" });
    const save = () => {
      const t = title.value.trim();
      if (!t) { T.toast.show("A nota precisa de um título."); title.focus(); return; }
      send("note_create", { title: t, body: body.value });
      title.value = "";
      body.value = "";
    };
    title.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); body.focus(); } });
    body.addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); save(); } });
    return h("div", { class: "note-new lnote-new" }, title, body,
      h("div", { class: "row" }, h("span", { class: "hint" }, "Fica só neste computador"), h("button", { class: "btn primary sm", onClick: save }, "Salvar nota")));
  }

  function localNoteCard(n) {
    const card = h("div", { class: "note lnote", "data-local-note-id": String(n.id) },
      h("h3", { class: "lnote-title" }, n.title),
      h("p", { class: "lnote-body" + (n.body ? "" : " empty") }, n.body || "Sem texto"),
      h("div", { class: "meta" },
        h("span", { class: "grow" }, "Atualizada " + U.dayLabel(n.updated_at) + " " + U.hhmm(n.updated_at)),
        act("edit", "Editar nota local", () => editLocalNote(n, card)),
        act("trash", "Excluir nota local", () => send("note_delete", { id: n.id }))));
    return KEY(card, "lnote:" + n.id, [n.title, n.body, n.updated_at].join("\u0001"));
  }

  function editLocalNote(n, card) {
    const title = h("input", { class: "field lnote-title-edit", type: "text", "aria-label": "Editar título da nota local", spellcheck: false, maxlength: "200" });
    const body = h("textarea", { class: "field lnote-body-edit", rows: 4, "aria-label": "Editar texto da nota local" });
    title.value = n.title;
    body.value = n.body;
    const cancel = () => card.replaceWith(localNoteCard(n));
    const save = () => {
      const t = title.value.trim();
      if (!t) { T.toast.show("A nota precisa de um título."); title.focus(); return; }
      if (document.activeElement && document.activeElement.blur) document.activeElement.blur();
      send("note_update", { id: n.id, title: t, body: body.value });
    };
    title.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); cancel(); } else if (e.key === "Enter") { e.preventDefault(); body.focus(); } });
    body.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); cancel(); } else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); save(); } });
    mount(card, title, body,
      h("div", { class: "row" }, h("span", { class: "hint" }, "Ctrl+Enter salva · Esc cancela"),
        h("button", { class: "btn ghost sm", title: "Cancelar edição", onClick: cancel }, "Cancelar"),
        h("button", { class: "btn primary sm", title: "Salvar nota local", onClick: save }, "Salvar")));
    title.focus();
  }

  /* ---------- notes ---------- */
  function noteComposer() {
    const ta = h("textarea", { class: "field", rows: 3, placeholder: "Nova nota…", "aria-label": "Nova nota" });
    let attach = true;
    const chk = h("button", { class: "btn ghost sm", "aria-pressed": "true", title: "Anexar o endereço da página atual", onClick: (e) => { attach = !attach; e.currentTarget.setAttribute("aria-pressed", String(attach)); e.currentTarget.style.color = attach ? "var(--accent-fg)" : ""; } }, T.icon("globe", 14), "Anexar página");
    chk.style.color = "var(--accent-fg)";
    const save = () => {
      const text = ta.value.trim();
      if (!text) return ta.focus();
      const t = S.activeTab();
      send("note_save", { text, url: attach && t && !U.isInternal(t.url) ? t.url : null, quote: null });
      ta.value = "";
    };
    ta.addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); save(); } });
    return h("div", { class: "note-new" }, ta, h("div", { class: "row" }, chk, h("button", { class: "btn primary sm", onClick: save }, "Salvar nota")));
  }

  function noteCard(n) {
    const p = h("p", { class: "note-text" + (n.text ? "" : " empty"), title: "Clique para editar" }, n.text || "Sem comentário");
    const quote = n.quote ? h("blockquote", { class: "note-quote", title: n.url || "" },
      h("span", null, n.quote),
      n.url ? h("button", { class: "note-src ellipsis", title: n.url, onClick: () => open(n.url) }, U.host(n.url)) : null) : null;
    const card = h("div", { class: "note", "data-note-id": String(n.id) }, quote, p,
      h("div", { class: "meta" },
        n.url ? h("button", { class: "ellipsis grow", style: { color: "var(--accent-fg)", textAlign: "left" }, title: n.url, onClick: () => open(n.url) }, U.host(n.url)) : h("span", { class: "grow" }, "Sem página"),
        h("span", { class: "num" }, U.dayLabel(n.time) + " " + U.hhmm(n.time)),
        act("trash", "Excluir nota", () => send("note_remove", { id: n.id }))));
    p.addEventListener("click", () => editNote(n, p));
    return KEY(card, "note:" + n.id, [n.text, n.url || "", n.quote || "", n.time].join("\u0001"));
  }

  function editNote(n, p) {
    const ta = h("textarea", { class: "field", rows: Math.max(3, n.text.split("\n").length + 1), "aria-label": "Editar nota", placeholder: "Comentário da nota" }, n.text);
    ta.value = n.text;
    p.replaceWith(ta);
    ta.focus();
    const done = () => {
      const v = ta.value.trim();
      if (v !== n.text && (v || n.quote)) send("note_save", { id: n.id, text: v, url: n.url || null, quote: n.quote || null });
      else { ta.replaceWith(p); update(true); }
    };
    ta.addEventListener("blur", done);
    ta.addEventListener("keydown", (e) => { if (e.key === "Escape") { ta.value = n.text; ta.blur(); e.stopPropagation(); } else if (e.key === "Enter" && e.ctrlKey) ta.blur(); });
  }

  /* ---------- memory ---------- */
  function memoryTools() {
    const box = h("div", { class: "mem-big", id: "mem-box" });
    return box;
  }

  function paintMemory() {
    const box = document.getElementById("mem-box");
    if (!box) return;
    const m = S.get().memory, tot = Math.max(1, m.liveTabs + m.hibernatedTabs);
    const countKey = m.liveTabs + "/" + m.hibernatedTabs;
    const sig = m.appMB + "|" + countKey;
    if (box._memSig === sig) return;
    box._memSig = sig;
    reconcileList(box, [
      KEY(h("div", { class: "n" }, String(m.appMB), h("small", null, "MB em uso")), "n", String(m.appMB)),
      KEY(h("div", { class: "meter", role: "img", "aria-label": m.liveTabs + " abas ativas, " + m.hibernatedTabs + " hibernadas" },
        h("i", { class: "live", style: { width: (m.liveTabs / tot) * 100 + "%" } }), h("i", { class: "sleep", style: { width: (m.hibernatedTabs / tot) * 100 + "%" } })), "meter", countKey),
      KEY(h("div", { class: "legend" }, h("span", null, h("i", { style: { background: "var(--ok)" } }), m.liveTabs + " em memória"), h("span", null, h("i", { style: { background: "var(--text-3)" } }), m.hibernatedTabs + " hibernadas")), "legend", countKey),
      KEY(h("button", { class: "btn", onClick: hibernateIdle }, T.icon("moon", 14), "Hibernar abas inativas"), "hib", "btn"),
    ]);
  }

  // The app decides which tabs may sleep (not active, pinned, tiled, playing sound, in a download or with unsent form text) and reports why none did.
  function hibernateIdle() {
    send("free_memory", {});
  }

  function memoryList(q) {
    const tabs = S.get().tabs.filter((t) => t.engine !== "internal" && pass(q, t.title, t.url)).sort((a, b) => a.hibernated - b.hibernated);
    if (!tabs.length) return empty("memory", "Nenhuma aba", "Abas com motor aparecem aqui.");
    return tabs.map((t) => li({
      key: "mem:" + t.id,
      lead: T.favicon.make(t.url, t.title, 16), title: t.title, hib: t.hibernated, cur: t.active, tip: t.url,
      sub: t.active ? "Ativa" : t.hibernated ? "Hibernada" : "Em memória",
      tag: h("span", { class: "tag " + t.engine }, t.engine === "servo" ? "SERVO" : "CHROMIUM"),
      onClick: () => T.actions.selectTab(t.id),
      acts: [act("moon", t.hibernated ? "Já hibernada" : t.active ? "A aba ativa não hiberna" : "Hibernar", () => T.actions.hibernate(t.id))],
    }));
  }

  /* ---------- history clear ---------- */
  async function clearHistory() {
    const ok = await T.dialog.confirm({ title: "Limpar histórico", text: "Isso apaga todo o histórico de navegação. Não dá para desfazer.", ok: "Limpar tudo" });
    if (ok) send("history_clear");
  }

  /* ---------- panel shell ---------- */
  function mountPanel(id) {
    const def = DEFS[id];
    const box = document.getElementById("panel");
    const body = h("div", { class: "p-body" });
    cur = { id, body, def, q: "", lastQ: "", limit: PANEL_PAGE, sig: def.sig ? def.sig() : "", listSig: null };
    const tools = h("div", { class: "p-tools" });
    if (def.search) {
      const input = h("input", { class: "field", type: "search", placeholder: def.search, "aria-label": def.search, spellcheck: false });
      input.addEventListener("input", () => { cur.q = input.value.trim(); update(true); });
      input.addEventListener("keydown", (e) => { if (e.key === "Escape" && input.value) { input.value = ""; cur.q = ""; update(true); e.stopPropagation(); } });
      tools.append(h("div", { class: "search" }, T.icon("search", 14), input));
    }
    const extra = def.tools ? def.tools() : null;
    mount(box,
      h("div", { class: "p-head" }, h("h2", null, def.title), def.actions ? def.actions() : null, act("close", "Fechar painel", () => T.actions.togglePanel(id))),
      extra, tools.childNodes.length ? tools : null, body,
      h("div", { class: "p-resize", onPointerDown: startResize }));
    box.style.width = S.ui.panelW + "px";
    update(true);
  }

  function update(force) {
    if (!cur) return;
    const a = document.activeElement;
    if (!force && a && cur.body.contains(a) && a.matches("textarea,input")) return;
    if (cur.lastQ !== cur.q) { cur.limit = PANEL_PAGE; cur.lastQ = cur.q; }
    const memoFn = cur.def.listSig || cur.def.sig;
    const memo = memoFn ? memoFn() + "\u0002" + cur.q + "\u0002" + cur.limit + "\u0002" + (S.settings().remoteFavicons === true ? "1" : "0") : null;
    if (!force && memo != null && memo === cur.listSig) return;
    const scroll = cur.body.scrollTop;
    reconcileList(cur.body, cur.def.list(cur.q));
    cur.listSig = memo;
    cur.body.scrollTop = scroll;
    if (cur.id === "memory") paintMemory();
  }

  function startResize(e) {
    const box = document.getElementById("panel"), grip = e.currentTarget;
    const right = S.settings().panelSide === "right";
    const x0 = e.clientX, w0 = box.offsetWidth;
    grip.setPointerCapture(e.pointerId);
    grip.classList.add("drag");
    const move = (ev) => { const dx = right ? x0 - ev.clientX : ev.clientX - x0; const w = U.clamp(w0 + dx, 240, 480); box.style.width = w + "px"; S.ui.panelW = w; };
    const up = () => { grip.classList.remove("drag"); grip.removeEventListener("pointermove", move); grip.removeEventListener("pointerup", up); S.setUi({}, "panelW"); S.persist("panelW", S.ui.panelW); };
    grip.addEventListener("pointermove", move);
    grip.addEventListener("pointerup", up);
  }

  /* Panel slide: width only. Timing and easing come from tokens.css (--dur-med open, --dur-fast close, --ease-out), read when the animation starts. */
  let slide = null;
  const tokenNum = (name) => parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name)) || 0;
  const tokenText = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

  function slideWidth(box, opening) {
    if (slide) slide.cancel();
    if (U.reducedMotion()) return false;
    const w = box.offsetWidth;
    box.classList.add("sliding");
    box.style.setProperty("--pw", w + "px");
    const frames = opening ? [{ width: "0px" }, { width: w + "px" }] : [{ width: w + "px" }, { width: "0px" }];
    const duration = tokenNum(opening ? "--dur-med" : "--dur-fast");
    const a = box.animate(frames, { duration, easing: tokenText("--ease-out"), fill: opening ? "none" : "forwards" });
    const end = () => { if (slide === a) slide = null; box.classList.remove("sliding"); if (!opening) { finishClose(box); a.cancel(); } };
    a.onfinish = end;
    a.oncancel = () => box.classList.remove("sliding");
    slide = a;
    return true;
  }

  function finishClose(box) {
    if (cur) return;
    box.classList.remove("on");
    box.textContent = "";
  }

  function render() {
    T.rail.render();
    const box = document.getElementById("panel");
    const want = S.ui.panel && DEFS[S.ui.panel] && (S.ui.panel === "web" || S.settings().panels.includes(S.ui.panel)) ? S.ui.panel : null;
    const was = box.classList.contains("on") && !(slide && !cur);
    if (S.get().webPanel != null && want !== "web") send("webpanel_close");
    if (!want) {
      cur = null;
      if (was && slideWidth(box, false)) { T.layout.sync(); return; }
      if (slide) slide.cancel();
      if (!box.classList.contains("on") && !box.childElementCount) return;
      finishClose(box);
    } else {
      if (!box.classList.contains("on")) box.classList.add("on");
      if (!cur || cur.id !== want || cur.sig !== (DEFS[want].sig ? DEFS[want].sig() : "")) mountPanel(want);
      else update(false);
      if (!was) slideWidth(box, true);
    }
    T.layout.sync();
  }

  /* Opens the notes panel and brings the chosen note into view (palette). */
  function showNote(id) {
    if (!S.settings().panels.includes("notes")) S.updateSettings((s) => { s.panels = S.PANEL_IDS.filter((p) => p === "notes" || s.panels.includes(p)); });
    if (S.ui.panel !== "notes") { S.setUi({ panel: "notes" }, "panel"); render(); }
    const card = document.querySelector('#panel .note[data-note-id="' + Number(id) + '"]');
    if (card && card.scrollIntoView) card.scrollIntoView({ block: "center" });
  }

  const info = (id) => ({ title: DEFS[id].title, icon: DEFS[id].icon });
  T.panels = { render, clearHistory, info, showWebPanel, showNote, addWebPanel, addWebPanelUrl, removeWebPanel, hibernateIdle, webInitial: wpLead };
})((window.T = window.T || {}));
