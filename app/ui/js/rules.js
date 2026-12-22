/* Declarative rules ("quando X, faça Y"): list, create by text and execution log.
   The core validates the rule, refuses risky actions and owns the log; this only sends commands
   and draws what the core returns as text nodes. */
(function (T) {
  "use strict";
  const { h } = T.dom, S = T.store;
  const send = (cmd, fields) => T.ipc.send(cmd, fields || {});

  function rulesCtl() {
    const input = h("input", { class: "field rule-input", maxlength: "200", placeholder: "quando aba aberta há 30 min, fechar aba", "aria-label": "Nova regra", spellcheck: false });
    const add = h("button", { class: "btn primary rule-add", "data-act": "rule-add", onClick: () => {
      const text = input.value.trim();
      if (!text) return;
      send("rules_create", { text });
      input.value = "";
    } }, "Criar regra");
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") add.click(); });
    const note = h("p", { class: "ai-note" }, "Gatilhos: aba aberta há N min, visitar site, horário HH:MM. Ações: fechar aba, mover para pilha Nome, resumir (somente leitura). Clicar, digitar, enviar, baixar ou executar script é recusado na criação. Abas privadas e da IA ficam de fora. Até 50 regras; toda execução fica no log e pode ser revogada.");

    const rules = Array.isArray(S.settings().aiRules) ? S.settings().aiRules : [];
    const list = h("div", { class: "rule-list" }, rules.length ? rules.map((r) => {
      const text = String(r.text || "");
      const enabled = r.enabled !== false;
      return h("div", { class: "rule-item" },
        h("b", null, text),
        h("button", { class: "btn sm rule-toggle", "data-act": "rule-toggle", "aria-label": (enabled ? "Desligar " : "Ligar ") + text, onClick: () => send("rules_toggle", { id: r.id, enabled: !enabled }) }, enabled ? "Desligar" : "Ligar"),
        h("button", { class: "btn sm rule-del", "data-act": "rule-del", "aria-label": "Remover " + text, onClick: () => send("rules_remove", { id: r.id }) }, "Remover"));
    }) : h("div", { class: "mono-note" }, "Nenhuma regra."));

    const log = Array.isArray(S.settings().aiRulesLog) ? S.settings().aiRulesLog : [];
    const logList = h("div", { class: "rule-log" }, log.length ? log.slice().reverse().map((e) => {
      const action = String(e.action || "");
      const undone = !!e.undone;
      return h("div", { class: "rule-log-item", "data-undone": String(undone) },
        h("span", { class: "rule-log-act" }, action + (undone ? " (revogada)" : "")),
        undone ? null : h("button", { class: "btn sm rule-revoke", "data-act": "rule-revoke", "aria-label": "Revogar execução de " + action, onClick: () => send("rules_log_revoke", { id: e.id }) }, "Revogar"));
    }) : h("div", { class: "mono-note" }, "Nenhuma execução."));
    const clear = log.length ? h("button", { class: "btn sm rule-clear", "data-act": "rule-clear", onClick: () => send("rules_log_clear") }, "Limpar log") : null;

    return h("div", { class: "rules-ed" },
      h("div", { class: "rule-form" }, input, add),
      note,
      h("div", { class: "rule-sec" }, h("b", null, "Regras"), list),
      h("div", { class: "rule-sec" }, h("b", null, "Log de execuções"), logList, clear));
  }

  T.rules = { ctl: rulesCtl };
})((window.T = window.T || {}));
