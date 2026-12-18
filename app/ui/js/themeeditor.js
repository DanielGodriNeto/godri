(function (T) {
  "use strict";
  const KEY = "godri.themes";
  const ACTIVE_KEY = "godri.themes.active";
  const HEX = /^#[0-9a-f]{6}$/i;
  const NAME_MAX = 40;
  const MAX_BYTES = 32 * 1024;
  const URL_RE = /(?:[a-z][a-z0-9+.-]*:\/\/|^\s*(?:javascript|data|vbscript|file):|^\s*\/\/|url\s*\()/i;
  const encoder = new TextEncoder();
  const RADIUS = { min: 0, max: 24, fallback: 8 };
  const FALLBACK = { background: "#1a1612", foreground: "#ece4d8", accent: "#e8743b", highlight: "#362e24", tabBar: "#120f0c", panel: "#221d17", radius: RADIUS.fallback };

  const px = (n) => `${n}px`;
  const radiusVars = (r) => ({ "--r-xs": px(r * 0.25), "--r-sm": px(r * 0.5), "--r-md": px(r), "--r-lg": px(r * 1.5) });

  /* Each field names the CSS variables it drives. Colour tokens come from tokens.css (dark block). */
  const FIELDS = [
    { key: "background", label: "Fundo", vars: (v) => ({ "--bg1": v }) },
    { key: "foreground", label: "Texto", vars: (v) => ({ "--text": v }) },
    { key: "accent", label: "Destaque", vars: (v) => ({ "--accent": v, "--accent-ink": T.theme.inkFor(v) }) },
    { key: "highlight", label: "Realce", vars: (v) => ({ "--bg3": v }) },
    { key: "tabBar", label: "Barra de abas", vars: (v) => ({ "--bg0": v }) },
    { key: "panel", label: "Painéis", vars: (v) => ({ "--bg2": v }) },
    { key: "radius", label: "Raio dos cantos (px)", vars: radiusVars },
  ];
  const TOKEN_KEYS = FIELDS.map((f) => f.key);

  const isObject = (v) => v !== null && typeof v === "object" && !Array.isArray(v);
  const fail = (msg) => { throw new Error(msg); };

  function unknownKeys(obj, allowed) {
    const bad = Object.keys(obj).find((k) => !allowed.includes(k));
    if (bad) fail(`Campo desconhecido: "${bad}".`);
  }

  function checkColour(key, v) {
    if (typeof v === "string" && URL_RE.test(v)) fail("URL não é permitida em um tema.");
    if (typeof v !== "string" || !HEX.test(v)) fail(`Cor inválida em "${key}".`);
    return v.toLowerCase();
  }

  function checkName(v) {
    if (v === undefined) return "";
    if (typeof v !== "string") fail("Nome inválido.");
    if (URL_RE.test(v)) fail("URL não é permitida em um tema.");
    return v.trim().slice(0, NAME_MAX);
  }

  function checkRadius(v) {
    if (typeof v !== "number" || !Number.isFinite(v)) fail("Raio inválido.");
    return Math.min(RADIUS.max, Math.max(RADIUS.min, Math.round(v)));
  }

  /* Missing keys take the base value. Unknown keys and bad values throw. */
  function checkTokens(raw, base) {
    if (!isObject(raw)) fail("\"tokens\" deve ser um objeto.");
    unknownKeys(raw, TOKEN_KEYS);
    const out = {};
    for (const f of FIELDS) {
      if (!(f.key in raw)) out[f.key] = base[f.key];
      else out[f.key] = f.key === "radius" ? checkRadius(raw[f.key]) : checkColour(f.key, raw[f.key]);
    }
    return out;
  }

  /* Returns {name, tokens} from parsed JSON. Only "name" and "tokens" are known at the top level. */
  function normalizeTheme(data, base) {
    if (!isObject(data)) fail("O arquivo deve conter um objeto de tema.");
    unknownKeys(data, ["name", "tokens"]);
    const name = checkName(data.name);
    const tokens = checkTokens(data.tokens === undefined ? {} : data.tokens, base);
    return { name, tokens };
  }

  function parseThemeText(text, base) {
    if (typeof text !== "string") fail("Arquivo inválido.");
    if (text.length > MAX_BYTES || encoder.encode(text).length > MAX_BYTES) fail("Arquivo maior que 32 KiB.");
    let data;
    try { data = JSON.parse(text); } catch (e) { fail("JSON inválido."); }
    return normalizeTheme(data, base);
  }

  function readThemes() {
    try {
      const list = JSON.parse(localStorage.getItem(KEY) || "[]");
      return Array.isArray(list) ? list.flatMap((t) => { try { return [normalizeTheme(t, FALLBACK)]; } catch (e) { return []; } }) : [];
    } catch (e) { return []; }
  }

  function writeThemes(list) {
    try { localStorage.setItem(KEY, JSON.stringify(list)); return true; } catch (e) { return false; }
  }

  function currentTokens() {
    const cs = getComputedStyle(document.documentElement);
    const out = { ...FALLBACK };
    for (const f of FIELDS) {
      if (f.key === "radius") continue;
      const v = cs.getPropertyValue(Object.keys(f.vars(FALLBACK[f.key]))[0]).trim();
      if (HEX.test(v)) out[f.key] = v.toLowerCase();
    }
    return out;
  }

  function applyPreview(tokens) {
    const style = document.documentElement.style;
    for (const f of FIELDS) for (const [name, value] of Object.entries(f.vars(tokens[f.key]))) style.setProperty(name, value);
  }

  function clearPreview() {
    const style = document.documentElement.style;
    pinned = null;
    for (const f of FIELDS) for (const name of Object.keys(f.vars(FALLBACK[f.key]))) style.removeProperty(name);
    T.theme.apply(T.store.settings());
  }

  /* Keeps the pinned tokens on top: T.theme.apply (startup, 60 s tick, system change) resets --accent and friends. */
  function enforcePin() {
    if (!pinned) return;
    if (document.documentElement.style.getPropertyValue("--accent") !== pinned.accent) applyPreview(pinned);
  }

  function setPinned(tokens) {
    pinned = tokens;
    applyPreview(tokens);
  }

  function applySaved() {
    const name = localStorage.getItem(ACTIVE_KEY);
    const theme = readThemes().find((t) => t.name === name);
    if (theme) setPinned(theme.tokens);
    return Boolean(theme);
  }

  function downloadJson(theme) {
    const blob = new Blob([JSON.stringify(theme, null, 2)], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${(theme.name || "tema").replace(/[^\w-]+/g, "-")}.json`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  let ui = null;
  let pinned = null;
  new MutationObserver(enforcePin).observe(document.documentElement, { attributes: true, attributeFilter: ["style"] });

  function readEditor() {
    const out = {};
    for (const f of FIELDS) out[f.key] = f.key === "radius" ? Number(ui.inputs[f.key].value) : ui.inputs[f.key].value;
    return checkTokens(out, FALLBACK);
  }

  function setStatus(msg, bad) {
    ui.status.textContent = msg;
    ui.status.dataset.state = bad ? "error" : "ok";
  }

  function loadIntoEditor(theme) {
    for (const f of FIELDS) ui.inputs[f.key].value = String(theme.tokens[f.key]);
    ui.name.value = theme.name;
    setPinned(theme.tokens);
  }

  function refreshList() {
    const { h } = T.dom;
    ui.list.textContent = "";
    ui.themes = readThemes();
    ui.list.appendChild(h("option", { value: "" }, "— salvos —"));
    ui.themes.forEach((t, i) => ui.list.appendChild(h("option", { value: String(i) }, t.name || "(sem nome)")));
  }

  function onSave() {
    let tokens, name;
    try { tokens = readEditor(); name = checkName(ui.name.value); } catch (e) { return setStatus(e.message, true); }
    if (!name) return setStatus("Dê um nome ao tema.", true);
    const list = readThemes().filter((t) => t.name !== name);
    list.push({ name, tokens });
    if (!writeThemes(list)) return setStatus("Não foi possível salvar (armazenamento indisponível).", true);
    ui.saved = true;
    try { localStorage.setItem(ACTIVE_KEY, name); } catch (e) { /* private mode */ }
    refreshList();
    setStatus(`Tema "${name}" salvo.`, false);
  }

  function onDelete() {
    const idx = ui.list.value;
    if (idx === "") return setStatus("Escolha um tema salvo.", true);
    const name = ui.themes[Number(idx)].name;
    writeThemes(readThemes().filter((t) => t.name !== name));
    refreshList();
    setStatus(`Tema "${name}" excluído.`, false);
  }

  function onLoad() {
    const idx = ui.list.value;
    if (idx === "") return;
    loadIntoEditor(ui.themes[Number(idx)]);
    setStatus("Tema carregado.", false);
  }

  function onExport() {
    let theme;
    try { theme = normalizeTheme({ name: ui.name.value, tokens: readEditor() }, FALLBACK); } catch (e) { return setStatus(e.message, true); }
    downloadJson(theme);
    setStatus("Arquivo exportado.", false);
  }

  async function onImportFile(file) {
    if (!file) return;
    if (file.size > MAX_BYTES) return setStatus("Arquivo maior que 32 KiB.", true);
    try {
      const theme = parseThemeText(await file.text(), readEditorSafe());
      loadIntoEditor(theme);
      setStatus("JSON importado. Confira e salve.", false);
    } catch (e) { setStatus(e.message, true); }
  }

  function readEditorSafe() {
    try { return readEditor(); } catch (e) { return FALLBACK; }
  }

  function close() {
    if (!ui) return;
    if (!ui.saved) clearPreview();
    document.removeEventListener("keydown", onKey);
    ui.root.remove();
    ui = null;
  }

  function onKey(e) { if (e.key === "Escape") close(); }

  function colourRow(f, value) {
    const { h } = T.dom;
    const input = h("input", { type: "color", value, oninput: onEdit });
    ui.inputs[f.key] = input;
    return h("label", { class: "te-row" }, h("span", null, f.label), input);
  }

  function radiusRow(f, value) {
    const { h } = T.dom;
    const range = h("input", { type: "range", min: RADIUS.min, max: RADIUS.max, step: 1, value, oninput: onEdit });
    const out = h("output", null, String(value));
    range.addEventListener("input", () => { out.textContent = range.value; });
    ui.inputs[f.key] = range;
    return h("label", { class: "te-row" }, h("span", null, f.label), range, out);
  }

  function onEdit() {
    try { setPinned(readEditor()); setStatus("", false); } catch (e) { setStatus(e.message, true); }
  }

  function buildFields(tokens) {
    return FIELDS.map((f) => (f.key === "radius" ? radiusRow(f, tokens.radius) : colourRow(f, tokens[f.key])));
  }

  function buildActions() {
    const { h } = T.dom;
    const fileInput = h("input", { type: "file", accept: "application/json,.json", hidden: true, onchange: (e) => { const file = e.target.files[0]; e.target.value = ""; onImportFile(file); } });
    return h("div", { class: "te-actions" },
      h("button", { type: "button", onclick: onSave }, "Salvar"),
      h("button", { type: "button", onclick: onDelete }, "Excluir"),
      h("button", { type: "button", onclick: onExport }, "Exportar JSON"),
      h("button", { type: "button", onclick: () => fileInput.click() }, "Importar JSON"),
      fileInput,
      h("button", { type: "button", onclick: close }, "Fechar"));
  }

  function buildModal(tokens) {
    const { h } = T.dom;
    ui.name = h("input", { type: "text", maxlength: NAME_MAX, placeholder: "Nome do tema" });
    ui.list = h("select", { onchange: onLoad });
    ui.status = h("p", { class: "te-status", role: "status" });
    ui.inputs = {};
    const panel = h("div", { class: "te-panel", role: "dialog", "aria-modal": "true", "aria-label": "Editor de tema" },
      h("h2", null, "Editor de tema"),
      h("div", { class: "te-row" }, h("span", null, "Nome"), ui.name),
      h("div", { class: "te-row" }, h("span", null, "Temas salvos"), ui.list),
      buildFields(tokens),
      ui.status,
      buildActions());
    ui.root = h("div", { class: "te-overlay", onclick: (e) => { if (e.target === ui.root) close(); } }, panel);
    refreshList();
  }

  function open() {
    if (ui) return;
    const tokens = currentTokens();
    ui = { saved: false, themes: [] };
    buildModal(tokens);
    document.addEventListener("keydown", onKey);
    document.body.appendChild(ui.root);
    ui.name.focus();
  }

  T.themeEditor = { open, close, applySaved, parseThemeText, checkTokens, readThemes };
})((window.T = window.T || {}));
