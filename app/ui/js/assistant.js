/* Assistant panel: chat about the current page or several selected tabs (docs/IPC.md, assistant_ask / onAssistant).
   Page text and model text are untrusted. Every piece of it reaches the DOM through text nodes (dom.js h/append),
   never as HTML, and a citation opens only when the core's link is http(s). The thread lives in memory only. */
(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store;
  const send = (c, f) => T.ipc.send(c, f);
  const MAX_TABS = 6;

  let nextReq = 1;
  let thread = [];            // {kind: "user"|"ai"|"err"|"note", text, citations?, skipped?}
  let waiting = null;         // {req, mode, ids, question, confirm}
  let consent = null;         // {req, tabs:[{id,title}]} shown until answered
  let plan = null;            // {req, ops:[{op,ids,arg}], cloud, state, confirming, confirmCount}
  let planWaiting = null;     // request number of the plan being built
  let multi = false;
  let picked = new Set();
  let root, ctxEl, tabsEl, threadEl, skillsEl, input, sendBtn, sumBtn, planInput, planBtn;

  const isWeb = (t) => /^https?:\/\//.test(t.url || "");
  const webLink = (u) => typeof u === "string" && /^https?:\/\//.test(u);
  const titleOf = (t) => t.title || t.url || "Sem título";
  const tabById = (id) => S.get().tabs.find((t) => t.id === id);
  const workspaceTabs = () => S.wsTabs().filter(isWeb);

  /* ---------- sending ---------- */
  function targetIds() {
    if (!multi) { const t = S.activeTab(); return t && isWeb(t) ? [t.id] : []; }
    return workspaceTabs().map((t) => t.id).filter((id) => picked.has(id)).slice(0, MAX_TABS);
  }

  function ask(mode, question, confirm) {
    if (waiting) return;
    const ids = targetIds();
    if (!ids.length) { add({ kind: "err", text: multi ? "Marque ao menos uma aba." : "Abra uma página da web para conversar sobre ela." }); return paint(); }
    const req = nextReq++;
    waiting = { req, mode, ids, question, confirm: confirm || null };
    consent = null;
    const msg = { req, mode, ids, question: mode === "ask" ? question : null };
    if (confirm) msg.confirm = confirm;
    send("assistant_ask", msg);
    armTimeout(req);
    paint();
  }

  /* A tab that closes or crashes before it answers would leave the panel waiting forever. */
  const WAIT_MS = 130000;
  let waitTimer = null;
  function armTimeout(req) {
    clearTimeout(waitTimer);
    waitTimer = setTimeout(() => {
      if (!waiting || waiting.req !== req) return;
      waiting = null;
      consent = null;
      add({ kind: "err", text: "Sem resposta. Tente de novo." });
      paint();
    }, WAIT_MS);
  }

  function submit() {
    const q = input.value.trim();
    if (!q || waiting) return;
    add({ kind: "user", text: q });
    input.value = "";
    resize();
    ask("ask", q);
  }

  function summarize() {
    if (waiting) return;
    add({ kind: "user", text: multi ? "Resumir as abas escolhidas" : "Resumir esta página" });
    ask("summary", "");
  }

  function answerConsent(yes) {
    const c = consent;
    consent = null;
    if (!c || !waiting) return paint();
    if (!yes) { waiting = null; add({ kind: "note", text: "Nada foi enviado ao modelo." }); return paint(); }
    const w = waiting;
    waiting = null;
    ask(w.mode, w.question, c.tabs.map((t) => t.id));
  }

  /* ---------- the core's reply ---------- */
  function onAssistant(res) {
    if (!res || !waiting || res.req !== waiting.req) return;
    if (res.status === "consent") {
      consent = { req: res.req, tabs: Array.isArray(res.tabs) ? res.tabs.slice(0, MAX_TABS).map((t) => ({ id: Number(t.id), title: String(t.title || "") })) : [] };
      return paint();
    }
    waiting = null;
    if (res.status === "done") add({ kind: "ai", text: String(res.text || ""), citations: Array.isArray(res.citations) ? res.citations : [], skipped: Array.isArray(res.skipped) ? res.skipped : [] });
    else add({ kind: "err", text: String(res.message || "Não foi possível responder."), action: res.action === "open_settings" ? "open_settings" : null });
    paint();
  }

  function add(m) { thread.push(m); if (thread.length > 60) thread = thread.slice(-60); }

  /* ---------- natural-language tab commands (plan, Aplicar, Desfazer) ---------- */
  const closeCountOf = (ops) => new Set((Array.isArray(ops) ? ops : [])
    .filter((o) => o && o.op === "close")
    .flatMap((o) => (Array.isArray(o.ids) ? o.ids : []).map(Number))
    .filter(Number.isFinite)).size;
  const tabLabel = (id) => { const t = tabById(id); return t ? titleOf(t) : "#" + id; };
  const namesOf = (ids) => (Array.isArray(ids) ? ids : []).map(tabLabel).join(", ");

  function stepText(s) {
    const names = namesOf(s.ids);
    const arg = String(s.arg == null ? "" : s.arg);
    switch (s.op) {
      case "group": return "Agrupar em \u201c" + arg + "\u201d: " + names;
      case "name_group": return "Renomear o grupo para \u201c" + arg + "\u201d: " + names;
      case "move_workspace": return "Mover para o espaço \u201c" + arg + "\u201d: " + names;
      case "pin": return (arg === "false" ? "Desafixar: " : "Fixar: ") + names;
      case "close": return "Fechar: " + names;
      case "archive": return "Arquivar: " + names;
      default: return String(s.op || "?") + ": " + names;
    }
  }

  function requestPlan() {
    const text = planInput.value.trim();
    if (!text || planWaiting != null) return;
    const req = nextReq++;
    planWaiting = req;
    plan = null;
    send("assistant_tabs_plan", { req, text });
    paint();
  }

  function applyPlan() {
    if (!plan || plan.state !== "plan") return;
    const closes = closeCountOf(plan.ops);
    if (closes > 10 && !plan.confirming) {
      plan.confirming = true;
      plan.confirmCount = closes;
      return paint();
    }
    plan.confirming = false;
    plan.state = "applying";
    send("assistant_tabs_apply", { req: plan.req });
    paint();
  }

  function confirmApply() {
    if (!plan) return;
    plan.confirming = false;
    plan.state = "applying";
    send("assistant_tabs_apply", { req: plan.req, confirm: true });
    paint();
  }

  function discardPlan() { plan = null; paint(); }

  function undoPlan() {
    if (!plan || plan.state !== "applied") return;
    plan.state = "undoing";
    send("assistant_tabs_undo", { req: plan.req });
    paint();
  }

  function planNode() {
    const p = plan;
    const ops = Array.isArray(p.ops) ? p.ops : [];
    const items = ops.length ? ops.map((s) => h("li", null, stepText(s))) : [h("li", null, "Nenhuma ação.")];
    const warn = p.cloud
      ? h("p", { class: "as-plan-warn", role: "note" }, "Provedor de nuvem: os títulos e endereços das abas saem deste computador.")
      : null;
    let controls;
    if (p.state === "applied") {
      controls = h("div", { class: "as-row" },
        h("span", { class: "as-wait" }, "Plano aplicado."),
        h("button", { class: "btn sm", "data-act": "undo-plan", onClick: undoPlan }, "Desfazer"));
    } else if (p.state === "undone") {
      controls = h("p", { class: "as-wait" }, "Plano desfeito.");
    } else if (p.state === "applying" || p.state === "undoing") {
      controls = h("p", { class: "as-wait", role: "status" }, p.state === "applying" ? "Aplicando…" : "Desfazendo…");
    } else if (p.confirming) {
      controls = h("div", { class: "as-row" },
        h("span", { class: "as-wait" }, "Fechar " + p.confirmCount + " abas? Confirme."),
        h("button", { class: "btn primary sm", "data-act": "confirm-apply", onClick: confirmApply }, "Confirmar fechamento"),
        h("button", { class: "btn sm", "data-act": "cancel-apply", onClick: () => { p.confirming = false; paint(); } }, "Cancelar"));
    } else {
      controls = h("div", { class: "as-row" },
        h("button", { class: "btn primary sm", "data-act": "apply-plan", onClick: applyPlan }, "Aplicar"),
        h("button", { class: "btn sm", "data-act": "discard-plan", onClick: discardPlan }, "Descartar"));
    }
    return h("div", { class: "as-msg note as-plan", role: "group", "aria-label": "Plano de abas" },
      h("p", { class: "as-p" }, "Plano para as abas:"), h("ul", { class: "as-plan-list" }, items), warn, controls);
  }

  /* The core's answer to assistant_tabs_plan / apply / undo. */
  function onAssistantPlan(res) {
    if (!res) return;
    if (res.status === "plan") {
      if (planWaiting !== res.req) return;
      planWaiting = null;
      const ops = Array.isArray(res.ops) ? res.ops.slice(0, 80).map((s) => ({
        op: String(s && s.op || ""),
        ids: Array.isArray(s && s.ids) ? s.ids.map(Number).filter(Number.isFinite) : [],
        arg: String(s && s.arg != null ? s.arg : ""),
      })) : [];
      plan = { req: res.req, ops, cloud: !!res.cloud, state: "plan", confirming: false, confirmCount: 0 };
      if (planInput) planInput.value = "";
      return paint();
    }
    if (plan && res.req === plan.req) {
      if (res.status === "confirm") {
        plan.state = "plan";
        plan.confirming = true;
        plan.confirmCount = Number(res.count) || closeCountOf(plan.ops);
        return paint();
      }
      if (res.status === "applied") { plan.state = "applied"; plan.confirming = false; return paint(); }
      if (res.status === "undone") { plan.state = "undone"; return paint(); }
      if (res.status === "error") {
        plan = null;
        add({ kind: "err", text: String(res.message || "Não foi possível aplicar o plano."), action: res.action === "open_settings" ? "open_settings" : null });
        return paint();
      }
    }
    if (res.status === "error" && res.req === planWaiting) {
      planWaiting = null;
      add({ kind: "err", text: String(res.message || "Não foi possível montar o plano."), action: res.action === "open_settings" ? "open_settings" : null });
      return paint();
    }
  }

  /* ---------- drawing ---------- */
  /* Text with [n] markers: markers backed by a citation with an http(s) link become buttons, everything else stays text. */
  function withCitations(line, byN) {
    const out = [];
    let last = 0;
    line.replace(/\[(\d{1,4})\]/g, (m, n, at) => {
      const c = byN.get(Number(n));
      out.push(line.slice(last, at));
      out.push(c && webLink(c.url) ? h("button", { class: "as-cite", title: String(c.title || c.url), "aria-label": "Fonte " + n + ": " + (c.title || c.url), onClick: () => T.actions.navigate(c.url, true) }, String(n)) : m);
      last = at + m.length;
      return m;
    });
    out.push(line.slice(last));
    return out;
  }

  function answerNodes(m) {
    const byN = new Map(m.citations.map((c) => [Number(c.n), c]));
    const paras = m.text.split(/\n{2,}/).filter((p) => p.trim()).map((p) => h("p", { class: "as-p" }, withCitations(p.trim(), byN)));
    const used = m.citations.filter((c) => webLink(c.url));
    const sources = used.length ? h("div", { class: "as-src" }, used.map((c) => h("button", { title: c.url, onClick: () => T.actions.navigate(c.url, true) }, h("i", { class: "as-n" }, String(c.n)), h("span", null, String(c.title || T.util.host(c.url) || c.url))))) : null;
    const skipped = (m.skipped || []).map((id) => tabById(id)).filter(Boolean);
    const note = skipped.length ? h("p", { class: "as-wait" }, "Sem texto legível: " + skipped.map(titleOf).join(", ")) : null;
    return [paras, sources, note];
  }

  function msgNode(m) {
    if (m.kind === "ai") return h("div", { class: "as-msg ai" }, answerNodes(m));
    const fix = m.action === "open_settings"
      ? h("div", { class: "as-row" }, h("button", { class: "btn sm", "data-act": "open-settings", onClick: () => T.actions.openInternal("godri://settings", "modelo-ia") }, "Abrir configurações de IA"))
      : null;
    return h("div", { class: "as-msg " + m.kind, role: m.kind === "err" ? "alert" : null }, m.text, fix);
  }

  function consentNode() {
    const names = consent.tabs.map((t) => t.title || "Sem título").join(", ");
    return h("div", { class: "as-msg note", role: "alertdialog", "aria-label": "Confirmar envio ao modelo" },
      h("p", { class: "as-p" }, "Estas abas são da IA ou privadas. O texto delas só vai ao modelo se você permitir: " + names),
      h("div", { class: "as-row" },
        h("button", { class: "btn primary sm", "data-act": "consent-yes", onClick: () => answerConsent(true) }, "Enviar mesmo assim"),
        h("button", { class: "btn sm", "data-act": "consent-no", onClick: () => answerConsent(false) }, "Cancelar")));
  }

  /* Skills are prompt snippets from settings. Picking one appends its text to the question field only. */
  function skills() {
    const raw = T.store.settings && T.store.settings() ? T.store.settings().aiSkills : null;
    return Array.isArray(raw) ? raw.filter((s) => s && typeof s.name === "string" && typeof s.prompt === "string" && s.name.trim() && s.prompt.trim()).slice(0, 20) : [];
  }

  function useSkill(skill) {
    const cur = input.value.trim();
    input.value = cur ? cur + "\n\n" + skill.prompt : skill.prompt;
    resize();
    input.focus();
  }

  function paintSkills() {
    if (!skillsEl) return;
    const list = skills();
    skillsEl.hidden = !list.length;
    mount(skillsEl, list.length ? [h("span", { class: "as-skills-h" }, "Skills:"), list.map((s) => h("button", { class: "btn sm as-skill", "data-act": "skill", title: s.prompt, onClick: () => useSkill(s) }, s.name))] : []);
  }

  function tabsNode() {
    const web = workspaceTabs();
    if (!web.length) return h("p", { class: "as-wait" }, "Nenhuma página da web neste espaço.");
    return web.map((t) => {
      const box = h("input", { type: "checkbox", checked: picked.has(t.id), "aria-label": titleOf(t) });
      box.addEventListener("change", () => {
        if (box.checked && picked.size >= MAX_TABS) { box.checked = false; return T.toast.show("No máximo " + MAX_TABS + " abas por pergunta"); }
        if (box.checked) picked.add(t.id); else picked.delete(t.id);
        paintCtx();
      });
      return h("label", null, box, h("span", { title: t.url }, titleOf(t)), t.agent ? h("em", { class: "as-tag" }, "IA") : null);
    });
  }

  function paintCtx() {
    const t = S.activeTab();
    ctxEl.textContent = multi ? picked.size + " de " + MAX_TABS + " abas escolhidas" : (t && isWeb(t) ? "Lendo: " + titleOf(t) : "Abra uma página da web para começar.");
  }

  function paint() {
    root.querySelectorAll(".as-scope button").forEach((b) => b.setAttribute("aria-pressed", String((b.dataset.act === "multi") === multi)));
    paintCtx();
    paintSkills();
    if (multi) { tabsEl.hidden = false; mount(tabsEl, tabsNode()); } else tabsEl.hidden = true;
    const keep = threadEl.scrollTop;
    const nodes = thread.map(msgNode);
    if (consent) nodes.push(consentNode());
    if (plan) nodes.push(planNode());
    if (waiting && !consent) nodes.push(h("p", { class: "as-wait", role: "status" }, "Lendo as páginas e pensando…"));
    mount(threadEl, nodes.length ? nodes : h("div", { class: "as-empty" }, T.icon("sparkle", 32), h("b", null, "Pergunte sobre a página"), h("p", null, "Resuma, tire dúvidas ou compare abas. As respostas trazem fontes que levam ao trecho.")));
    threadEl.scrollTop = nodes.length > thread.length || !keep ? threadEl.scrollHeight : keep;
    const busy = !!waiting;
    sendBtn.disabled = busy; sumBtn.disabled = busy;
    input.disabled = busy;
    if (planBtn) planBtn.disabled = planWaiting != null;
    if (planInput) planInput.disabled = planWaiting != null;
  }

  function resize() { input.style.height = "auto"; input.style.height = Math.min(input.scrollHeight, 112) + "px"; }

  function setScope(m) { multi = m; paint(); }

  /* "Resumir abas abertas": the workspace's web tabs are picked and the scope is "Várias abas". Nothing is sent
     until the user presses "Resumir"; tabs from an agent are left unpicked (they would ask for consent). */
  function startMulti() {
    multi = true;
    picked = new Set(workspaceTabs().filter((t) => !t.agent).slice(0, MAX_TABS).map((t) => t.id));
    if (root) paint();
  }

  function build() {
    if (root) { paint(); return root; }
    ctxEl = h("div", { class: "as-ctx" });
    tabsEl = h("div", { class: "as-tabs", hidden: true });
    skillsEl = h("div", { class: "as-skills", hidden: true });
    threadEl = h("div", { class: "as-thread", role: "log", "aria-live": "polite", "aria-label": "Conversa com o assistente" });
    input = h("textarea", { class: "field as-input", rows: 1, placeholder: "Pergunte sobre a página…", "aria-label": "Pergunta ao assistente" });
    input.addEventListener("input", resize);
    input.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); submit(); } });
    sendBtn = h("button", { class: "btn primary sm", "data-act": "send", onClick: submit }, "Enviar");
    sumBtn = h("button", { class: "btn sm", "data-act": "summary", onClick: summarize }, T.icon("note", 14), "Resumir");
    const clear = h("button", { class: "btn ghost sm", title: "Apagar a conversa", onClick: () => { clearTimeout(waitTimer); waiting = null; thread = []; consent = null; plan = null; planWaiting = null; paint(); } }, "Limpar");
    planInput = h("input", { class: "field as-plan-input", type: "text", placeholder: "Ex.: junte as abas de viagem num grupo", "aria-label": "Pedido sobre abas" });
    planInput.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); requestPlan(); } });
    planBtn = h("button", { class: "btn sm", "data-act": "plan-tabs", onClick: requestPlan }, "Ver plano");
    root = h("div", { class: "as" },
      h("div", { class: "as-scope", role: "group", "aria-label": "O que o assistente lê" },
        h("button", { "data-act": "page", onClick: () => setScope(false) }, "Esta página"),
        h("button", { "data-act": "multi", onClick: () => setScope(true) }, "Várias abas")),
      ctxEl, tabsEl, skillsEl, threadEl,
      h("div", { class: "as-plan-cmd" }, planInput, planBtn),
      h("div", { class: "as-comp" }, input, h("div", { class: "row" }, sumBtn, clear, h("span", { style: { flex: 1 } }), sendBtn)));
    paint();
    return root;
  }

  T.assistant = { build, onAssistant, onAssistantPlan, startMulti };
})((window.T = window.T || {}));
