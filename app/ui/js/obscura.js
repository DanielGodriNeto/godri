/* Research panel: a read-only research task run by a hidden helper browser (docs/OBSCURA-STEALTH.md, obscura_run / onObscura).
   The task result is untrusted model text built from web pages. It reaches the DOM only through text nodes
   (dom.js h/mount), never as HTML. The responsibility notice is the core's text, shown as plain text too. */
(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store;
  const send = (c, f) => T.ipc.send(c, f);
  const MAX_TASK = 2000;
  const BINARY_HELP = {
    unpinned: "Esta versão do Godri ainda não tem os hashes do Obscura. Veja docs/OBSCURA-STEALTH.md.",
    missing: "O Obscura não foi encontrado. Baixe você mesmo e rode scripts\\obscura-pin.ps1 (docs/OBSCURA-STEALTH.md).",
  };

  let nextReq = 1;
  let waiting = null;          // {req}
  let result = null;           // {kind: "done"|"captcha"|"error", text}
  let noticeOpen = false;
  let root, taskEl, runBtn, resultEl, stealthBox, noticeEl, helpEl;

  const view = () => S.get().obscura || { stealth: false, needsNotice: true, noticeVersion: 0, noticeText: "", binary: "unpinned" };

  function run() {
    const task = taskEl.value.trim();
    if (!task || waiting || view().binary !== "ready") return;
    const req = nextReq++;
    waiting = { req };
    result = null;
    send("obscura_run", { req, task: task.slice(0, MAX_TASK) });
    paint();
  }

  function onObscura(res) {
    if (!res || !waiting || res.req !== waiting.req) return;
    waiting = null;
    const text = String(res.status === "done" ? res.text || "" : res.message || "Não foi possível pesquisar.");
    result = { kind: res.status === "done" ? "done" : res.status === "captcha" ? "captcha" : "error", text };
    paint();
  }

  function setStealth(on) {
    if (!on) { noticeOpen = false; send("obscura_stealth", { on: false }); return; }
    if (view().needsNotice) { noticeOpen = true; return paint(); }
    send("obscura_stealth", { on: true });
  }

  function acceptNotice() {
    noticeOpen = false;
    send("obscura_stealth", { on: true, accept_version: view().noticeVersion });
    paint();
  }

  function noticeNode() {
    const box = h("input", { type: "checkbox", "aria-label": "Li e aceito o aviso" });
    const ok = h("button", { class: "btn primary sm", "data-act": "notice-ok", disabled: true, onClick: acceptNotice }, "Ligar o modo furtivo");
    box.addEventListener("change", () => { ok.disabled = !box.checked; });
    return h("div", { class: "rs-notice", role: "alertdialog", "aria-label": "Aviso de responsabilidade" },
      h("p", { class: "rs-text" }, String(view().noticeText || "")),
      h("label", { class: "rs-accept" }, box, h("span", null, "Li e aceito o aviso.")),
      h("div", { class: "as-row" }, ok, h("button", { class: "btn sm", "data-act": "notice-cancel", onClick: () => { noticeOpen = false; paint(); } }, "Cancelar")));
  }

  function paint() {
    const v = view();
    stealthBox.checked = !!v.stealth;
    const help = BINARY_HELP[v.binary];
    helpEl.hidden = !help;
    helpEl.textContent = help || "";
    mount(noticeEl, noticeOpen ? noticeNode() : []);
    const nodes = [];
    if (waiting) nodes.push(h("p", { class: "as-wait", role: "status" }, "Pesquisando…"));
    if (result) nodes.push(h("div", { class: "as-msg " + (result.kind === "done" ? "ai" : result.kind === "captcha" ? "note" : "err"), role: result.kind === "done" ? null : "alert" },
      result.text.split(/\n{2,}/).filter((p) => p.trim()).map((p) => h("p", { class: "as-p" }, p.trim()))));
    mount(resultEl, nodes);
    const off = !!waiting || v.binary !== "ready";
    runBtn.disabled = off;
    taskEl.disabled = !!waiting;
  }

  function build() {
    if (root) { paint(); return root; }
    stealthBox = h("input", { type: "checkbox", "data-act": "stealth", "aria-label": "Modo furtivo" });
    stealthBox.addEventListener("change", () => { const want = stealthBox.checked; stealthBox.checked = !want; setStealth(want); });
    noticeEl = h("div", null);
    helpEl = h("p", { class: "as-wait", hidden: true });
    taskEl = h("textarea", { class: "field as-input", rows: 3, maxlength: String(MAX_TASK), placeholder: "O que pesquisar? A pesquisa só lê páginas e devolve texto.", "aria-label": "Tarefa de pesquisa" });
    S.registerTabField(() => { taskEl.value = ""; });
    runBtn = h("button", { class: "btn primary sm", "data-act": "run", onClick: run }, "Pesquisar");
    resultEl = h("div", { class: "rs-result", role: "log", "aria-live": "polite", "aria-label": "Resultado da pesquisa" });
    root = h("div", { class: "as rs" },
      h("label", { class: "rs-switch" }, stealthBox, h("span", null, "Modo furtivo (desligado por padrão)")),
      noticeEl, helpEl, taskEl,
      h("div", { class: "row" }, h("span", { style: { flex: 1 } }), runBtn),
      resultEl);
    paint();
    return root;
  }

  T.obscura = { build, onObscura, repaint: () => root && paint() };
})((window.T = window.T || {}));
