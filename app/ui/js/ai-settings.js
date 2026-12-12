/* Settings > "Modelo de IA": choose the provider, address, model and API key (docs/AI-PROVIDER.md).
   The key goes to the core once, when saved, and leaves this page at once: the field is wiped, and only the
   mask ("••••1234") that the core sends back is ever shown. Every text here is a text node. */
(function (T) {
  "use strict";
  const { h } = T.dom, S = T.store;

  const KINDS = [
    { id: "ollama", name: "Ollama (neste computador)", url: "http://localhost:11434", remote: false, sample: "llama3.2" },
    { id: "lmstudio", name: "LM Studio (neste computador)", url: "http://localhost:1234", remote: false, sample: "nome do modelo carregado" },
    { id: "openai", name: "OpenAI ou compatível", url: "https://api.openai.com", remote: true, sample: "gpt-4o-mini" },
    { id: "anthropic", name: "Anthropic", url: "https://api.anthropic.com", remote: true, sample: "claude-sonnet-4-5" },
  ];
  const byId = (id) => KINDS.find((k) => k.id === id) || null;
  const MODEL_RE = /^[A-Za-z0-9._:/@-]{1,128}$/;
  const KEY_RE = /^[\x21-\x7e]+$/;
  const KEY_MAX = 2560;
  const TEST_WAIT_MS = 20000;

  /* Same rules as ai_provider.rs: https for remote hosts, http only for this computer, no user name, query or fragment. */
  function isLoopback(host) { return host === "localhost" || host === "[::1]" || /^127(\.\d{1,3}){3}$/.test(host); }

  function urlProblem(kind, text) {
    if (!text) return "";
    let u;
    try { u = new URL(text); } catch (e) { return "O endereço não é válido. Exemplo: " + kind.url; }
    if (u.protocol !== "https:" && u.protocol !== "http:") return "O endereço precisa começar com https://.";
    if (u.username || u.password) return "O endereço não pode ter usuário nem senha.";
    if (u.search || u.hash) return "O endereço não pode ter ? nem #.";
    if (!kind.remote && !isLoopback(u.hostname)) return "Este provedor só funciona neste computador (localhost).";
    if (u.protocol === "http:" && !isLoopback(u.hostname)) return "Para um servidor na internet o endereço precisa começar com https://.";
    return "";
  }

  const modelProblem = (text) => (!text ? "Escreva o nome do modelo." : MODEL_RE.test(text) ? "" : "O nome do modelo só pode ter letras, números e . _ : / @ -.");
  const keyProblem = (text) => (text.length > KEY_MAX ? "A chave é longa demais." : KEY_RE.test(text) ? "" : "A chave tem espaços ou caracteres que não são aceitos.");

  const ai = () => (S.get() && S.get().ai) || {};
  const hintOf = (kind) => (ai().keyHints || {})[kind] || "";
  let current = null; /* the form on screen, if any */

  function hostOf(kind, text) {
    try { return new URL(text || kind.url).hostname; } catch (e) { return ""; }
  }

  function build() {
    const saved0 = ai();
    let testing = false, watchdog = 0;
    const sel = h("select", { class: "field", "aria-label": "Provedor" },
      h("option", { value: "" }, "Desligado (sem IA)"), KINDS.map((k) => h("option", { value: k.id }, k.name)));
    sel.value = byId(saved0.kind) ? saved0.kind : "";
    const url = h("input", { class: "field", "aria-label": "Endereço do provedor", value: saved0.baseUrl || "", spellcheck: false, autocomplete: "off" });
    const model = h("input", { class: "field", "aria-label": "Modelo", value: saved0.model || "", spellcheck: false, autocomplete: "off" });
    const key = h("input", { class: "field", type: "password", "aria-label": "Chave de API", spellcheck: false, autocomplete: "new-password" });
    const host = h("span", { class: "ai-host" });
    const hostLine = h("p", { class: "ai-note" }, "Conecta em ", host);
    const keyLine = h("p", { class: "ai-note" });
    const remoteSlot = h("div");
    const msg = h("p", { class: "ai-msg", role: "status", "aria-live": "polite" });
    const save = h("button", { class: "btn primary", "data-act": "ai-save", onClick: onSave }, "Salvar");
    const test = h("button", { class: "btn", "data-act": "ai-test", onClick: onTest }, "Testar conexão");
    const removeKey = h("button", { class: "btn", "data-act": "ai-remove-key", onClick: onRemoveKey }, "Remover chave");
    const off = h("button", { class: "btn ghost", "data-act": "ai-off", onClick: onOff }, "Desligar a IA");
    const root = h("div", { class: "ai-form" },
      field("Provedor", sel), field("Endereço (deixe vazio para o padrão)", url), hostLine, remoteSlot,
      field("Modelo", model), field("Chave de API", key), keyLine,
      h("div", { class: "ai-actions" }, save, test, removeKey, off), msg);

    function field(label, control) { return h("label", { class: "ai-field" }, h("span", null, label), control); }
    function say(text, state) { msg.textContent = text; msg.dataset.state = state || ""; }
    const kind = () => byId(sel.value);

    function refresh() {
      const k = kind(), mask = k ? hintOf(k.id) : "";
      url.placeholder = k ? k.url : "";
      model.placeholder = k ? k.sample : "";
      key.disabled = !k || !k.remote;
      key.placeholder = !k ? "" : !k.remote ? "Este provedor não usa chave" : mask ? "Salva (" + mask + "). Cole outra para trocar" : "Cole a chave aqui";
      keyLine.textContent = k && k.remote ? (mask ? "Chave salva: " + mask + ". Ela fica no Gerenciador de Credenciais do Windows e nunca volta para esta tela." : "Nenhuma chave salva para este provedor.") : "";
      removeKey.disabled = !mask;
      const name = k ? hostOf(k, url.value.trim()) : "";
      host.textContent = name;
      hostLine.hidden = !name;
      hostLine.querySelector(".ai-host-warn") && hostLine.querySelector(".ai-host-warn").remove();
      if (name.includes("xn--")) hostLine.append(h("span", { class: "ai-host-warn" }, " O nome usa letras fora do alfabeto comum. Confira se é mesmo o site que você espera."));
      remoteSlot.textContent = "";
      if (k && k.remote) remoteSlot.append(h("p", { class: "ai-remote-note" }, "Com este provedor, o texto das páginas que você mandar à IA sai deste computador e vai para " + (name || "o provedor") + "."));
      test.disabled = testing || !k;
      save.disabled = testing || !k;
      off.disabled = !ai().configured;
    }

    function dirty() {
      const s = ai();
      return key.value !== "" || sel.value !== (s.kind || "") || url.value.trim() !== (s.baseUrl || "") || model.value.trim() !== (s.model || "");
    }

    function onSave() {
      const k = kind();
      if (!k) return say("Escolha um provedor, ou use Desligar a IA.", "err");
      const address = url.value.trim(), name = model.value.trim(), typed = key.value.trim();
      const problem = urlProblem(k, address) || modelProblem(name) || (k.remote && typed ? keyProblem(typed) : "") || (k.remote && !typed && !hintOf(k.id) ? "Falta a chave de API deste provedor." : "");
      if (problem) return say(problem, "err");
      key.value = "";
      T.ipc.send("ai_provider_set", { kind: k.id, base_url: address, model: name });
      if (k.remote && typed) T.ipc.send("ai_key_set", { kind: k.id, key: typed });
      say("Salvando…", "");
    }

    function onTest() {
      if (!kind()) return;
      if (dirty()) return say("Salve as mudanças antes de testar.", "err");
      testing = true;
      clearTimeout(watchdog);
      watchdog = setTimeout(() => finishTest("A resposta demorou demais. Tente de novo.", "err"), TEST_WAIT_MS);
      say("Testando a conexão…", "busy");
      refresh();
      T.ipc.send("ai_test");
    }

    function finishTest(text, state) {
      clearTimeout(watchdog);
      if (!testing) return;
      testing = false;
      say(text, state);
      refresh();
    }

    function dropTest() { clearTimeout(watchdog); testing = false; }

    function onRemoveKey() {
      const k = kind();
      if (!k || !hintOf(k.id)) return;
      T.ipc.send("ai_key_clear", { kind: k.id });
      say("Chave removida.", "ok");
    }

    function onOff() { T.ipc.send("ai_provider_clear"); sel.value = ""; refresh(); say("IA desligada.", "ok"); }

    sel.addEventListener("change", () => { dropTest(); say("", ""); refresh(); });
    url.addEventListener("input", () => { dropTest(); refresh(); });
    url.addEventListener("change", refresh);
    refresh();

    current = {
      root, sync: refresh,
      result(res) {
        finishTest(String((res && res.message) || "Não consegui testar."), res && res.status === "ok" ? "ok" : "err");
      },
    };
    return root;
  }

  function onAiTest(res) { if (current && current.root.isConnected) current.result(res); }
  S.subscribe(() => { if (current && current.root.isConnected) current.sync(); });

  T.aiSettings = { build, onAiTest, urlProblem, modelProblem, keyProblem };
})((window.T = window.T || {}));
