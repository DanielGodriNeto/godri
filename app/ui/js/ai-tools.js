/* Settings controls for the local AI helpers: skills, automations, MCP servers, boost and
   theme by description. Every text is a text node; only settings are read or written here. */
(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store;

  const SKILL_NAME_MAX = 40, SKILL_PROMPT_MAX = 2000, SKILL_MAX = 20;

  /* Same rules as ai_skills.rs: trimmed name, prompt keeps line breaks, limits and cap. */
  function cleanSkill(name, prompt) {
    const n = String(name || "").replace(/[\u0000-\u001f\u007f]+/g, " ").split(/\s+/).filter(Boolean).join(" ");
    if (!n) return { error: "Dê um nome à skill." };
    if (Array.from(n).length > SKILL_NAME_MAX) return { error: "O nome da skill é longo demais (máx. 40)." };
    const p = String(prompt || "").replace(/\r\n?/g, "\n").split("").filter((c) => c === "\n" || c === "\t" || c >= " ").join("").trim();
    if (!p) return { error: "Escreva o texto da skill." };
    if (Array.from(p).length > SKILL_PROMPT_MAX) return { error: "O texto da skill é longo demais (máx. 2000)." };
    return { name: n, prompt: p };
  }

  function sanitizeSkills(raw) {
    if (!Array.isArray(raw)) return [];
    const out = [];
    for (const s of raw) {
      if (out.length >= SKILL_MAX) break;
      if (!s || typeof s !== "object" || typeof s.name !== "string" || typeof s.prompt !== "string") continue;
      const c = cleanSkill(s.name, s.prompt);
      if (!c.error) out.push({ name: c.name, prompt: c.prompt });
    }
    return out;
  }

  const savedSkills = () => sanitizeSkills(S.settings() && S.settings().aiSkills);
  function saveSkills(list) {
    S.updateSettings((s) => { s.aiSkills = sanitizeSkills(list); });
  }

  function skillsCtl() {
    const listEl = h("div", { class: "skill-list" });
    const name = h("input", { class: "field", maxlength: String(SKILL_NAME_MAX), placeholder: "Nome da skill", "aria-label": "Nome da skill", spellcheck: false });
    const prompt = h("textarea", { class: "field", maxlength: String(SKILL_PROMPT_MAX), rows: 2, placeholder: "Texto do prompt", "aria-label": "Texto da skill", spellcheck: false });
    const msg = h("p", { class: "ai-msg", role: "status", "aria-live": "polite" });
    const paint = () => mount(listEl, savedSkills().map((s, i) => h("div", { class: "skill-item" },
      h("b", null, s.name), h("span", { class: "skill-prompt" }, s.prompt),
      h("button", { class: "btn sm skill-del", "data-act": "skill-del", "aria-label": "Remover " + s.name, onClick: () => { saveSkills(savedSkills().filter((_, k) => k !== i)); paint(); } }, "Remover"))));
    const add = h("button", { class: "btn primary skill-add", "data-act": "skill-add", onClick: () => {
      if (savedSkills().length >= SKILL_MAX) { msg.textContent = "Limite de " + SKILL_MAX + " skills."; msg.dataset.state = "err"; return; }
      const c = cleanSkill(name.value, prompt.value);
      if (c.error) { msg.textContent = c.error; msg.dataset.state = "err"; return; }
      saveSkills(savedSkills().concat([{ name: c.name, prompt: c.prompt }]));
      name.value = ""; prompt.value = "";
      msg.textContent = "Skill salva."; msg.dataset.state = "ok";
      paint();
    } }, "Adicionar skill");
    paint();
    return h("div", { class: "skills-ed" }, listEl,
      h("div", { class: "skill-form" },
        h("label", { class: "ai-field" }, h("span", null, "Nome"), name),
        h("label", { class: "ai-field" }, h("span", null, "Prompt"), prompt),
        h("div", { class: "ai-actions" }, add), msg));
  }

  /* Same rules as ai_automations.rs: host or *.host, action reader/mute, at most 20. */
  const AUTO_MAX = 20;
  const AUTO_ACTIONS = [["reader", "Modo leitura"], ["mute", "Silenciar aba"]];
  function isHost(h) {
    return !!h && h.length <= 253 && h.split(".").every((l) => l && !l.startsWith("-") && !l.endsWith("-") && /^[a-z0-9-]+$/.test(l));
  }
  function cleanHost(pattern) {
    const p = String(pattern || "").trim().replace(/\.+$/, "").toLowerCase();
    if (p.startsWith("*.")) { const rest = p.slice(2); return rest.includes(".") && isHost(rest) ? "*." + rest : null; }
    return isHost(p) ? p : null;
  }
  function sanitizeAutomations(raw) {
    if (!Array.isArray(raw)) return [];
    const out = [];
    for (const r of raw) {
      if (out.length >= AUTO_MAX) break;
      if (!r || typeof r !== "object" || typeof r.match !== "string" || typeof r.action !== "string") continue;
      const host = cleanHost(r.match);
      if (host && AUTO_ACTIONS.some(([id]) => id === r.action)) out.push({ match: host, action: r.action });
    }
    return out;
  }
  const savedAutos = () => sanitizeAutomations(S.settings() && S.settings().automations);
  function saveAutos(list) { S.updateSettings((s) => { s.automations = sanitizeAutomations(list); }); }
  const autoLabel = (id) => (AUTO_ACTIONS.find(([v]) => v === id) || [id, id])[1];

  function automationsCtl() {
    const listEl = h("div", { class: "auto-list" });
    const match = h("input", { class: "field", placeholder: "example.com ou *.example.com", "aria-label": "Site da automação", spellcheck: false });
    const action = h("select", { class: "field", "aria-label": "Ação da automação" }, AUTO_ACTIONS.map(([v, l]) => h("option", { value: v }, l)));
    const msg = h("p", { class: "ai-msg", role: "status", "aria-live": "polite" });
    const paint = () => mount(listEl, savedAutos().map((r, i) => h("div", { class: "auto-item" },
      h("b", null, r.match), h("span", { class: "auto-act" }, autoLabel(r.action)),
      h("button", { class: "btn sm auto-del", "data-act": "auto-del", "aria-label": "Remover " + r.match, onClick: () => { saveAutos(savedAutos().filter((_, k) => k !== i)); paint(); } }, "Remover"))));
    const add = h("button", { class: "btn primary auto-add", "data-act": "auto-add", onClick: () => {
      if (savedAutos().length >= AUTO_MAX) { msg.textContent = "Limite de " + AUTO_MAX + " automações."; msg.dataset.state = "err"; return; }
      const host = cleanHost(match.value);
      if (!host) { msg.textContent = "Site inválido: use example.com ou *.example.com."; msg.dataset.state = "err"; return; }
      if (!AUTO_ACTIONS.some(([id]) => id === action.value)) return;
      saveAutos(savedAutos().concat([{ match: host, action: action.value }]));
      match.value = "";
      msg.textContent = "Automação salva."; msg.dataset.state = "ok";
      paint();
    } }, "Adicionar automação");
    paint();
    return h("div", { class: "automations-ed" }, listEl,
      h("div", { class: "auto-form" }, match, action, add, msg));
  }

  /* Same rules as ai_mcp.rs: https for remote hosts, http only for loopback, no credentials,
     query or fragment; at most 10 servers. */
  const MCP_MAX = 10, MCP_NAME_MAX = 40;
  const mcpLoopback = (h) => h === 'localhost' || h === '[::1]' || /^127(\.\d{1,3}){3}$/.test(h);
  function cleanMcpUrl(text) {
    let u;
    try { u = new URL(String(text || '').trim()); } catch (e) { return null; }
    if (u.protocol !== 'https:' && u.protocol !== 'http:') return null;
    if (u.username || u.password || u.search || u.hash) return null;
    if (u.protocol === 'http:' && !mcpLoopback(u.hostname)) return null;
    if (!u.hostname) return null;
    return u.href;
  }
  function cleanMcpServer(name, url) {
    const n = String(name || '').replace(/[\u0000-\u001f\u007f]+/g, ' ').split(/\s+/).filter(Boolean).join(' ');
    if (!n) return { error: 'Dê um nome ao servidor MCP.' };
    if (Array.from(n).length > MCP_NAME_MAX) return { error: 'O nome do servidor MCP é longo demais (máx. 40).' };
    const href = cleanMcpUrl(url);
    if (!href) return { error: 'Endereço inválido: use https:// (http:// só para este computador), sem usuário, senha, ? ou #.' };
    return { name: n, url: href };
  }
  function sanitizeMcp(raw) {
    if (!Array.isArray(raw)) return [];
    const out = [];
    for (const s of raw) {
      if (out.length >= MCP_MAX) break;
      if (!s || typeof s !== 'object' || typeof s.name !== 'string' || typeof s.url !== 'string') continue;
      const c = cleanMcpServer(s.name, s.url);
      if (!c.error) out.push({ name: c.name, url: c.url });
    }
    return out;
  }
  const savedMcp = () => sanitizeMcp(S.settings() && S.settings().mcpServers);
  function saveMcp(list) { S.updateSettings((s) => { s.mcpServers = sanitizeMcp(list); }); }

  let mcpCurrent = null;
  function mcpCtl() {
    let testing = false, watchdog = 0;
    const listEl = h('div', { class: 'mcp-list' });
    const name = h('input', { class: 'field', maxlength: String(MCP_NAME_MAX), placeholder: 'Nome', 'aria-label': 'Nome do servidor MCP', spellcheck: false });
    const url = h('input', { class: 'field', placeholder: 'https://exemplo.com/mcp', 'aria-label': 'Endereço do servidor MCP', spellcheck: false });
    const msg = h('p', { class: 'ai-msg mcp-msg', role: 'status', 'aria-live': 'polite' });
    const say = (text, state) => { msg.textContent = text; msg.dataset.state = state || ''; };
    const paint = () => mount(listEl, savedMcp().map((s, i) => h('div', { class: 'mcp-item' },
      h('b', null, s.name), h('span', { class: 'mcp-url' }, s.url),
      h('button', { class: 'btn sm', 'data-act': 'mcp-test', disabled: testing, onClick: () => {
        if (testing) return;
        testing = true;
        clearTimeout(watchdog);
        watchdog = setTimeout(() => { finish('A resposta demorou demais. Tente de novo.', 'err'); }, 15000);
        say('Testando o servidor MCP…', 'busy');
        paint();
        T.ipc.send('mcp_test', { url: s.url });
      } }, 'Testar'),
      h('button', { class: 'btn sm mcp-del', 'data-act': 'mcp-del', "aria-label": 'Remover ' + s.name, onClick: () => { saveMcp(savedMcp().filter((_, k) => k !== i)); paint(); } }, 'Remover'))));
    function finish(text, state) {
      clearTimeout(watchdog);
      testing = false;
      say(text, state);
      paint();
    }
    const add = h('button', { class: 'btn primary mcp-add', 'data-act': 'mcp-add', onClick: () => {
      if (savedMcp().length >= MCP_MAX) return say('Limite de ' + MCP_MAX + ' servidores MCP.', 'err');
      const c = cleanMcpServer(name.value, url.value);
      if (c.error) return say(c.error, 'err');
      saveMcp(savedMcp().concat([{ name: c.name, url: c.url }]));
      name.value = ''; url.value = '';
      say('Servidor MCP salvo.', 'ok');
      paint();
    } }, 'Adicionar servidor');
    paint();
    const root = h('div', { class: 'mcp-ed' }, listEl,
      h('div', { class: 'mcp-form' },
        h('label', { class: 'ai-field' }, h('span', null, 'Nome'), name),
        h('label', { class: 'ai-field' }, h('span', null, 'Endereço'), url),
        h('div', { class: 'ai-actions' }, add), msg));
    mcpCurrent = { root, finish, busy: () => testing };
    return root;
  }
  function onMcpTest(res) {
    if (!mcpCurrent || !mcpCurrent.root.isConnected || !mcpCurrent.busy()) return;
    const ok = res && res.status === 'ok';
    mcpCurrent.finish(String((res && res.message) || 'Não consegui testar.'), ok ? 'ok' : 'err');
  }

  /* Extra instruction for the assistant and translation prompts (ai_boost.rs: at most 500 chars). */
  const BOOST_MAX = 500;
  function boostCtl() {
    const area = h('textarea', { class: 'field', rows: 2, maxlength: String(BOOST_MAX), 'aria-label': 'Instrução extra da IA', placeholder: 'Ex.: responda em tópicos curtos.' });
    area.value = (S.settings() && typeof S.settings().aiBoost === 'string') ? S.settings().aiBoost : '';
    const msg = h('p', { class: 'ai-msg boost-msg', role: 'status', 'aria-live': 'polite' });
    const save = h('button', { class: 'btn primary boost-save', 'data-act': 'boost-save', onClick: () => {
      const raw = area.value.replace(/\r\n?/g, '\n').trim();
      if (Array.from(raw).length > BOOST_MAX) { msg.textContent = 'A instrução extra é longa demais (máx. 500).'; msg.dataset.state = 'err'; return; }
      S.updateSettings((s) => { s.aiBoost = raw; });
      msg.textContent = raw ? 'Instrução extra salva.' : 'Instrução extra apagada.';
      msg.dataset.state = 'ok';
      area.value = raw;
    } }, 'Salvar instrução');
    return h('div', { class: 'boost-ed' }, area, h('div', { class: 'ai-actions' }, save), msg);
  }

  /* Theme by description: deterministic PT/EN keywords mapped to existing theme settings. */
  const THEME_RULES = [
    { id: 'light', label: 'Claro', words: ['claro', 'light', 'branco', 'white', 'dia', 'day', 'luminoso', 'bright'], set: { theme: 'light', themeStyle: 'koi', accent: '#ef7d42' } },
    { id: 'dark', label: 'Escuro', words: ['escuro', 'dark', 'noturno', 'night', 'noite', 'preto', 'black'], set: { theme: 'dark', themeStyle: 'koi', accent: '#ef7d42' } },
    { id: 'vivaldi', label: 'Vivaldi (azul)', words: ['vivaldi', 'azul', 'blue'], set: { theme: 'dark', themeStyle: 'vivaldi', accent: '#4d7cfe' } },
    { id: 'warm', label: 'Quente (laranja)', words: ['quente', 'warm', 'laranja', 'orange', 'aconchegante', 'cozy', 'brasa'], set: { theme: 'dark', themeStyle: 'warm', accent: '#e8743b' } },
    { id: 'system', label: 'Sistema', words: ['sistema', 'system', 'automatico', 'auto'], set: { theme: 'system', themeStyle: 'koi', accent: '#ef7d42' } },
    { id: 'green', label: 'Verde musgo', words: ['verde', 'green', 'musgo'], set: { theme: 'dark', themeStyle: 'koi', accent: '#8fb36a' } },
    { id: 'teal', label: 'Maré (teal)', words: ['mare', 'teal', 'agua'], set: { theme: 'dark', themeStyle: 'koi', accent: '#4fa3a5' } },
    { id: 'sky', label: 'Céu (azul-claro)', words: ['ceu', 'sky'], set: { theme: 'dark', themeStyle: 'koi', accent: '#6f9fd8' } },
    { id: 'pink', label: 'Rosa', words: ['rosa', 'pink'], set: { theme: 'dark', themeStyle: 'koi', accent: '#c9788a' } },
    { id: 'clay', label: 'Argila', words: ['argila', 'clay', 'marrom', 'brown'], set: { theme: 'dark', themeStyle: 'koi', accent: '#c27a5a' } },
    { id: 'amber', label: 'Âmbar', words: ['ambar', 'amber', 'amarelo', 'yellow'], set: { theme: 'dark', themeStyle: 'koi', accent: '#d9a441' } },
  ];
  const foldWords = (text) => String(text || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);
  function resolveTheme(text) {
    const words = foldWords(text);
    let best = null;
    THEME_RULES.forEach((rule, ri) => {
      for (const kw of rule.words) {
        const i = words.indexOf(kw);
        if (i >= 0 && (!best || i < best.i || (i === best.i && ri < best.ri))) best = { i, ri, rule };
      }
    });
    if (!best) return { error: 'Não entendi o tema. Tente: escuro, claro, quente, vivaldi, sistema, verde.' };
    return { id: best.rule.id, label: best.rule.label, set: Object.assign({}, best.rule.set) };
  }
  function themeCtl() {
    const input = h('input', { class: 'field', placeholder: 'ex.: escuro azul, claro, quente', 'aria-label': 'Descrição do tema', spellcheck: false });
    const msg = h('p', { class: 'ai-msg theme-msg', role: 'status', 'aria-live': 'polite' });
    const apply = () => {
      const r = resolveTheme(input.value);
      if (r.error) { msg.textContent = r.error; msg.dataset.state = 'err'; return; }
      S.updateSettings((s) => { Object.assign(s, r.set); });
      msg.textContent = 'Tema aplicado: ' + r.label + '.';
      msg.dataset.state = 'ok';
    };
    const btn = h('button', { class: 'btn primary theme-apply', 'data-act': 'theme-apply', onClick: apply }, 'Aplicar tema');
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') apply(); });
    return h('div', { class: 'theme-ai' }, input, h('div', { class: 'ai-actions' }, btn), msg);
  }

  let lastNl = null;
  function onNlCommand(res) { lastNl = res && typeof res === 'object' ? res : null; }

  T.aiTools = {
    cleanSkill, sanitizeSkills, skillsCtl, automationsCtl, sanitizeAutomations,
    mcpCtl, sanitizeMcp, cleanMcpUrl, onMcpTest,
    boostCtl, resolveTheme, themeCtl,
    onNlCommand, lastNl: () => lastNl,
  };
})((window.T = window.T || {}));
