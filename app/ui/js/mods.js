(function (T) {
  "use strict";
  const { h, mount } = T.dom;
  const KEY = "tandem.mods.v1";
  const STYLE_ID = "godri-mods-style";
  const CATEGORIES = ["Taskbar", "Abas", "Layout", "Tema"];
  const ALLOWED_SETTINGS = ["tabPosition", "stackStyle", "density", "showStatusBar", "panelSide", "theme", "themeStyle", "accent", "autoHideUi"];
  const BAD_IDS = new Set(["__proto__", "constructor", "prototype"]);

  const BUILTIN = [
    {
      id: "taskbar-floating",
      name: "Taskbar Flutuante",
      category: "Taskbar",
      author: "Godri",
      desc: "Barra de endereços e ferramentas flutuante, com cantos arredondados e sombra suave.",
      settings: {},
      css: [
        "#toolbar{margin:.25rem .5rem .375rem;border-radius:var(--r-lg);border:1px solid var(--line-strong);box-shadow:var(--shadow-pop);background:var(--bg2);}",
        ".omni{border-radius:999px;padding-left:.875rem;}"
      ].join("\n"),
    },
    {
      id: "tabs-zen-rail",
      name: "Abas Zen (Pílula Lateral)",
      category: "Abas",
      author: "Godri",
      desc: "Move as abas para a esquerda em dois níveis com visual de pílula arredondada.",
      settings: { tabPosition: "left", stackStyle: "two", density: "comfortable" },
      css: [
        ".vt-list .tab,.tabs-scroll .tab{border-radius:999px;transition:background var(--dur) var(--ease),transform var(--dur) var(--ease);}",
        ".vt-list .tab.active{background:var(--accent-soft);color:var(--accent-fg);box-shadow:inset 0 0 0 1px var(--accent-line);}"
      ].join("\n"),
    },
    {
      id: "brave-minimal",
      name: "Minimalista (estilo Brave)",
      category: "Layout",
      author: "Godri",
      desc: "Abas compactas no topo, sem barra de status e campo de endereço enxuto.",
      settings: { tabPosition: "top", showStatusBar: false, density: "compact" },
      css: [
        ".omni{border-radius:var(--r-lg);background:var(--bg1);}",
        "#tabbar .tab{border-radius:var(--r-sm);}"
      ].join("\n"),
    },
    {
      id: "vivaldi-classic-bottom",
      name: "Barra Inferior (estilo Vivaldi)",
      category: "Taskbar",
      author: "Godri",
      desc: "Coloca a barra de abas embaixo com barra de status visível e separador discreto.",
      settings: { tabPosition: "bottom", showStatusBar: true },
      css: [
        "[data-tabpos=bottom] #tabbar{border-top:1px solid var(--line-strong);padding-top:.125rem;}",
        "#statusbar{border-top:1px solid var(--line-strong);}"
      ].join("\n"),
    },
    {
      id: "theme-midnight-glass",
      name: "Tema Midnight Glass",
      category: "Tema",
      author: "Godri",
      desc: "Paleta escura em tom ciano profundo com cantos mais suaves nos controles.",
      settings: {},
      css: [
        ":root[data-theme=dark]{--bg0:#0c1219;--bg1:#111a24;--bg2:#162230;--bg3:#1d2d3f;--bg4:#253950;--accent:#38bdf8;--accent-ink:#07131d;--line:#22354a;--line-strong:#304a66;--r-md:.625rem;--r-lg:.875rem;}",
        "#toolbar,#tabbar,#statusbar{backdrop-filter:blur(10px);}"
      ].join("\n"),
    },
  ];

  const isObj = (v) => v !== null && typeof v === "object" && !Array.isArray(v);

  function loadState() {
    try {
      const raw = JSON.parse(localStorage.getItem(KEY) || "null");
      if (!isObj(raw)) return { enabled: [], custom: [] };
      const enabled = Array.isArray(raw.enabled) ? raw.enabled.filter((id) => typeof id === "string" && !BAD_IDS.has(id)) : [];
      const custom = Array.isArray(raw.custom) ? raw.custom.flatMap((m) => { try { return [normalizeMod(m)]; } catch (e) { return []; } }) : [];
      return { enabled, custom };
    } catch (e) {
      return { enabled: [], custom: [] };
    }
  }

  function saveState(st) {
    try { T.store.writeStorage(KEY, JSON.stringify(st)); } catch (e) { /* storage unavailable */ }
  }

  function slugId(name) {
    const base = String(name || "mod").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 32) || "mod";
    return BAD_IDS.has(base) ? "mod-custom" : base;
  }

  function sanitizeSettings(raw) {
    if (!isObj(raw)) return {};
    const out = {};
    for (const k of ALLOWED_SETTINGS) if (k in raw) out[k] = raw[k];
    return out;
  }

  function normalizeMod(raw) {
    if (!isObj(raw)) throw new Error("Mod deve ser um objeto JSON.");
    const name = typeof raw.name === "string" ? raw.name.trim().slice(0, 60) : "";
    if (!name) throw new Error("O mod precisa de um nome.");
    const rawId = typeof raw.id === "string" ? raw.id.trim().slice(0, 48) : slugId(name);
    if (!rawId || BAD_IDS.has(rawId)) throw new Error("ID de mod inválido.");
    const category = CATEGORIES.includes(raw.category) ? raw.category : "Layout";
    const author = typeof raw.author === "string" && raw.author.trim() ? raw.author.trim().slice(0, 40) : "Comunidade";
    const desc = typeof raw.desc === "string" ? raw.desc.trim().slice(0, 200) : "";
    const css = typeof raw.css === "string" ? raw.css.slice(0, 32000) : "";
    const settings = sanitizeSettings(raw.settings);
    return { id: rawId, name, category, author, desc, settings, css };
  }

  function list() {
    const st = loadState();
    const enabled = new Set(st.enabled);
    const builtins = BUILTIN.map((m) => Object.assign({}, m, { builtin: true, enabled: enabled.has(m.id) }));
    const customs = st.custom.map((m) => Object.assign({}, m, { builtin: false, enabled: enabled.has(m.id) }));
    return builtins.concat(customs);
  }

  function applySettings(mod) {
    if (!mod || !isObj(mod.settings) || !T.store) return;
    const keys = Object.keys(mod.settings).filter((k) => ALLOWED_SETTINGS.includes(k));
    if (!keys.length) return;
    T.store.updateSettings((s) => { keys.forEach((k) => { s[k] = mod.settings[k]; }); });
  }

  function apply() {
    let el = document.getElementById(STYLE_ID);
    const activeCss = list().filter((m) => m.enabled && m.css).map((m) => "/* mod:" + m.id + " */\n" + m.css).join("\n\n");
    if (!activeCss) {
      if (el) el.remove();
      return "";
    }
    if (!el) {
      el = document.createElement("style");
      el.id = STYLE_ID;
      document.head.appendChild(el);
    }
    el.textContent = activeCss;
    return activeCss;
  }

  function toggle(id) {
    if (typeof id !== "string" || BAD_IDS.has(id)) return false;
    const mod = list().find((m) => m.id === id);
    if (!mod) return false;
    const st = loadState();
    const idx = st.enabled.indexOf(id);
    const nextOn = idx === -1;
    if (nextOn) st.enabled.push(id);
    else st.enabled.splice(idx, 1);
    saveState(st);
    if (nextOn) applySettings(mod);
    apply();
    return nextOn;
  }

  function install(modObj) {
    const mod = normalizeMod(modObj);
    if (BUILTIN.some((b) => b.id === mod.id)) mod.id = mod.id + "-custom";
    const st = loadState();
    const i = st.custom.findIndex((c) => c.id === mod.id);
    if (i >= 0) st.custom[i] = mod;
    else st.custom.push(mod);
    if (!st.enabled.includes(mod.id)) st.enabled.push(mod.id);
    saveState(st);
    applySettings(mod);
    apply();
    return mod;
  }

  function remove(id) {
    if (typeof id !== "string" || BAD_IDS.has(id)) return false;
    const st = loadState();
    const before = st.custom.length;
    st.custom = st.custom.filter((c) => c.id !== id);
    st.enabled = st.enabled.filter((x) => x !== id);
    saveState(st);
    apply();
    return st.custom.length !== before;
  }

  function disableAll() {
    const st = loadState();
    st.enabled = [];
    saveState(st);
    apply();
  }

  function exportMod(id) {
    const m = list().find((x) => x.id === id);
    if (!m) return null;
    return JSON.stringify({
      id: m.id,
      name: m.name,
      category: m.category,
      author: m.author,
      desc: m.desc,
      settings: m.settings || {},
      css: m.css || "",
    }, null, 2);
  }

  function importMod(jsonText) {
    let parsed;
    try { parsed = JSON.parse(String(jsonText || "")); } catch (e) { throw new Error("JSON inválido."); }
    return install(parsed);
  }

  function settingsSummary(settings) {
    const entries = Object.entries(settings || {});
    return entries.map(([k, v]) => k + ": " + String(v)).join(" · ");
  }

  function renderSettings() {
    const root = h("div", { class: "mods-wrap" });
    let activeCat = "Todos";
    let statusMsg = "";
    let statusKind = "info";
    let exportedText = "";

    const setStatus = (msg, kind) => { statusMsg = msg; statusKind = kind || "info"; };

    function cardNode(m) {
      const toggleBtn = h("button", {
        class: m.enabled ? "btn mod-btn-on" : "btn",
        dataset: { modToggle: m.id },
        "aria-pressed": String(m.enabled),
        onClick: () => {
          const on = toggle(m.id);
          setStatus((on ? "Ativado: " : "Desativado: ") + m.name, "ok");
          paint();
        },
      }, m.enabled ? "Desativar" : "Ativar");

      const expBtn = h("button", {
        class: "btn ghost",
        dataset: { modExport: m.id },
        onClick: () => {
          exportedText = exportMod(m.id) || "";
          if (navigator.clipboard && navigator.clipboard.writeText) {
            navigator.clipboard.writeText(exportedText).catch(() => {});
          }
          setStatus("JSON de \"" + m.name + "\" pronto abaixo (e copiado se permitido).", "ok");
          paint();
        },
      }, "Exportar JSON");

      const delBtn = !m.builtin ? h("button", {
        class: "btn ghost mod-btn-del",
        dataset: { modRemove: m.id },
        onClick: () => {
          remove(m.id);
          setStatus("Removido: " + m.name, "info");
          paint();
        },
      }, "Remover") : null;

      const meta = settingsSummary(m.settings);
      return h("article", { class: "mod-card" + (m.enabled ? " on" : ""), dataset: { modId: m.id } },
        h("div", { class: "mod-head" },
          h("div", { class: "mod-title-row" },
            h("b", { class: "mod-name" }, m.name),
            h("span", { class: "mod-badge" }, m.category),
            h("span", { class: "mod-author" }, m.builtin ? "Nativo" : m.author)
          ),
          m.enabled ? h("span", { class: "mod-state" }, "Ativo") : null
        ),
        m.desc ? h("p", { class: "mod-desc" }, m.desc) : null,
        meta ? h("div", { class: "mod-meta mono-note" }, meta) : null,
        h("div", { class: "mod-actions" }, toggleBtn, expBtn, delBtn)
      );
    }

    function paint() {
      const items = list();
      const filtered = activeCat === "Todos" ? items : items.filter((m) => m.category === activeCat);
      const activeCount = items.filter((m) => m.enabled).length;

      const filters = h("div", { class: "mods-toolbar" },
        h("div", { class: "mods-cats", role: "group", "aria-label": "Filtrar por categoria" },
          ["Todos"].concat(CATEGORIES).map((cat) => h("button", {
            class: "btn preset-btn",
            "aria-pressed": String(activeCat === cat),
            onClick: () => { activeCat = cat; paint(); },
          }, cat))
        ),
        h("div", { class: "mods-toolbar-right" },
          h("span", { class: "mono-note" }, activeCount + " ativo(s)"),
          h("button", {
            class: "btn",
            dataset: { modsDisableAll: "1" },
            disabled: activeCount === 0,
            onClick: () => {
              disableAll();
              setStatus("Todos os mods foram desativados.", "info");
              paint();
            },
          }, "Desativar todos")
        )
      );

      const grid = h("div", { class: "mods-grid" },
        filtered.length ? filtered.map(cardNode) : h("div", { class: "mono-note" }, "Nenhum mod nesta categoria.")
      );

      const impInput = h("textarea", {
        class: "field mods-textarea mono",
        rows: 4,
        placeholder: '{"name":"Meu Mod","category":"Taskbar","desc":"...","settings":{},"css":"#toolbar{...}"}',
        "aria-label": "Colar JSON do mod",
        value: exportedText,
      });
      const impBtn = h("button", {
        class: "btn",
        dataset: { modImportBtn: "1" },
        onClick: () => {
          try {
            const m = importMod(impInput.value);
            exportedText = "";
            setStatus("Mod \"" + m.name + "\" importado e ativado.", "ok");
            paint();
          } catch (err) {
            setStatus(err.message || "Falha ao importar JSON.", "err");
            paint();
          }
        },
      }, T.icon("plus", 14), "Importar mod JSON");

      const fName = h("input", { class: "field", placeholder: "Ex.: Barra minimalista", "aria-label": "Nome do novo mod" });
      const fCat = h("select", { class: "field", "aria-label": "Categoria do novo mod" }, CATEGORIES.map((c) => h("option", { value: c }, c)));
      const fDesc = h("input", { class: "field", placeholder: "O que esse mod muda na interface", "aria-label": "Descrição do novo mod" });
      const fSet = h("input", { class: "field mono", placeholder: '{"tabPosition":"left","density":"compact"}', "aria-label": "Configurações JSON (opcional)" });
      const fCss = h("textarea", { class: "field mods-textarea mono", rows: 4, placeholder: "#toolbar { border-radius: 12px; }", "aria-label": "CSS do novo mod" });
      const createBtn = h("button", {
        class: "btn",
        dataset: { modCreateBtn: "1" },
        onClick: () => {
          try {
            const parsedSettings = fSet.value.trim() ? JSON.parse(fSet.value.trim()) : {};
            const m = install({
              name: fName.value,
              category: fCat.value,
              author: "Você",
              desc: fDesc.value,
              settings: parsedSettings,
              css: fCss.value,
            });
            setStatus("Mod \"" + m.name + "\" criado e ativado.", "ok");
            paint();
          } catch (err) {
            setStatus(err.message || "Erro ao criar mod (verifique o JSON de settings).", "err");
            paint();
          }
        },
      }, T.icon("plus", 14), "Criar e ativar mod");

      const statusBanner = statusMsg ? h("div", { class: "mods-status", dataset: { kind: statusKind }, role: "status" }, statusMsg) : null;

      mount(root,
        filters,
        statusBanner,
        grid,
        h("div", { class: "mods-box" },
          h("h3", null, "Importar / Exportar mod (JSON)"),
          h("p", { class: "mono-note" }, "Cole um pacote JSON de mod da comunidade para instalar, ou clique em \"Exportar JSON\" em qualquer card acima."),
          impInput,
          h("div", { class: "mods-box-actions" }, impBtn)
        ),
        h("div", { class: "mods-box" },
          h("h3", null, "Criar novo mod"),
          h("div", { class: "mods-form-grid" },
            h("label", { class: "mods-field" }, h("span", null, "Nome"), fName),
            h("label", { class: "mods-field" }, h("span", null, "Categoria"), fCat),
            h("label", { class: "mods-field mods-span2" }, h("span", null, "Descrição"), fDesc),
            h("label", { class: "mods-field mods-span2" }, h("span", null, "Settings nativos (JSON opcional)"), fSet),
            h("label", { class: "mods-field mods-span2" }, h("span", null, "CSS customizado"), fCss)
          ),
          h("div", { class: "mods-box-actions" }, createBtn)
        )
      );
    }

    paint();
    return root;
  }

  T.mods = {
    CATEGORIES,
    list,
    apply,
    toggle,
    install,
    remove,
    disableAll,
    exportMod,
    importMod,
    renderSettings,
  };
})((window.T = window.T || {}));
