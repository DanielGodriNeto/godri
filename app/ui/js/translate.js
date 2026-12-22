/* "Traduzir": sends the page text of the active tab to the AI model the user chose (docs/IPC.md, translate / onTranslate)
   and shows the translation in a reading dialog. The page itself is never rewritten. The translation is model
   output, so it reaches the DOM only through text nodes (dom.js h/append), never as HTML. */
(function (T) {
  "use strict";
  const { h } = T.dom, S = T.store;
  const WAIT_MS = 260000;

  let nextReq = 1;
  let waiting = null;         // {req, id, lang}
  let timer = null;
  let closeView = null;

  const isWeb = (t) => !!t && /^https?:\/\//.test(t.url || "");
  const systemLang = () => String(navigator.language || "pt-BR").slice(0, 16);

  function settle() { clearTimeout(timer); waiting = null; }

  function send(id, lang, confirm) {
    const req = nextReq++;
    waiting = { req, id, lang };
    const msg = { req, id, lang };
    if (confirm) msg.confirm = true;
    T.ipc.send("translate", msg);
    clearTimeout(timer);
    timer = setTimeout(() => { if (waiting && waiting.req === req) { settle(); T.toast.show("A tradução não respondeu. Tente de novo."); } }, WAIT_MS);
  }

  /* The only entry point: a deliberate click or command. */
  function start() {
    if (waiting) return T.toast.show("A tradução já está em andamento.");
    const tab = S.activeTab();
    if (!isWeb(tab)) return T.toast.show("Abra uma página da web para traduzir.");
    if (tab.private) return T.toast.show("Tradução indisponível em aba privada: o texto sairia do seu computador.");
    T.toast.show("Traduzindo a página…");
    send(tab.id, systemLang(), false);
  }

  async function askConsent(res, w) {
    const names = (Array.isArray(res.tabs) ? res.tabs : []).map((t) => String(t.title || "esta aba"));
    const yes = await T.dialog.confirm({ title: "Enviar esta aba ao modelo?", text: "\"" + names.join("\", \"") + "\" foi aberta por um agente de IA e pode mostrar contas em que você está logado. Enviar o texto dela ao modelo para traduzir?", ok: "Enviar e traduzir" });
    if (yes) send(w.id, w.lang, true); else { settle(); T.toast.show("Nada foi enviado ao modelo."); }
  }

  function view(res) {
    if (closeView) closeView();
    const body = h("div", { class: "tr-view", lang: String(res.lang || "").slice(0, 16) },
      res.title ? h("h4", { class: "tr-title" }, String(res.title)) : null,
      h("p", { class: "tr-note" }, "Tradução automática feita pelo modelo de IA que você escolheu. Pode ter erros."),
      res.paragraphs.map((p) => h("p", { class: "tr-p" }, String(p))),
      res.truncated ? h("p", { class: "tr-note" }, "A página é longa: só o começo foi traduzido.") : null);
    closeView = T.dialog.open("Tradução", body);
  }

  function onTranslate(res) {
    const w = waiting;
    if (!res || !w || res.req !== w.req) return;
    if (res.status === "consent") return askConsent(res, w);
    settle();
    if (res.status === "done" && Array.isArray(res.paragraphs)) return view(res);
    T.toast.show(String(res.message || "Não foi possível traduzir."));
  }

  T.translate = { start, onTranslate, busy: () => !!waiting };
})((window.T = window.T || {}));
