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

  let lastNl = null;
  function onNlCommand(res) { lastNl = res && typeof res === "object" ? res : null; }

  T.aiTools = { cleanSkill, sanitizeSkills, skillsCtl, onNlCommand, lastNl: () => lastNl };
})((window.T = window.T || {}));
