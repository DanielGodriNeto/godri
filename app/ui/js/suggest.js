(function (T) {
  "use strict";
  const { h } = T.dom, S = T.store;
  const DEBOUNCE_MS = 150, SHOWN = 4, MAX_TEXT = 100;
  let seq = 0, timer = 0, phrases = [], onChange = () => {};
  let pending = false, pendingTab = null;
  /* The tab where the current edit began; tainted once that edit has seen a private tab or left its tab.
     Only reset() clears it, which the address bar calls when the field is emptied. */
  let editTab = null, tainted = false;

  /* A tab switch cancels the wait and taints the edit: the query must belong to the tab that was typed in. */
  S.subscribe(() => {
    const a = S.activeTab();
    const id = a ? a.id : null;
    if (editTab !== null && id !== editTab) { tainted = true; editTab = id; }
    if (pending && (!a || a.id !== pendingTab || a.private)) cancel();
  });

  const enabled = () => !!S.settings().searchSuggest;

  /* Same rule as the core: short text, and no address with a user name or password in it. */
  function sendable(text) {
    const q = text.trim();
    if (!q || q.length > MAX_TEXT) return false;
    const word = q.split(/\s+/)[0];
    const rest = word.includes("://") ? word.slice(word.indexOf("://") + 3) : word;
    return !rest.split(/[/?#]/)[0].includes("@");
  }

  function cancel() {
    clearTimeout(timer);
    seq++;
    pending = false;
    pendingTab = null;
    phrases = [];
  }

  /* Asks the core after a short pause. Only phrases that still start with the new text stay on screen meanwhile.
     Text typed in a private tab, or with no tab at all, is never sent. */
  function ask(text) {
    clearTimeout(timer);
    const q = text.trim().toLowerCase();
    phrases = phrases.filter((p) => p.toLowerCase().startsWith(q));
    const tab = S.activeTab();
    if (!tab || tab.private) tainted = true;
    if (!tab) { editTab = null; phrases = []; pending = false; return; }
    if (tab.private) { phrases = []; pending = false; return; }
    if (editTab === null) editTab = tab.id;
    else if (editTab !== tab.id) tainted = true;
    if (tainted || !enabled() || !sendable(text)) { phrases = []; pending = false; return; }
    const tabId = tab.id;
    pending = true;
    pendingTab = tabId;
    timer = setTimeout(() => {
      const now = S.activeTab();
      if (tainted || !now || now.id !== tabId || now.private) { cancel(); return; }
      pending = false;
      T.ipc.send("suggest_query", { text: text.trim(), seq: ++seq });
    }, DEBOUNCE_MS);
  }

  /* The field was emptied: a new edit starts clean. */
  function reset() {
    cancel();
    editTab = null;
    tainted = false;
  }

  function onSuggest(n, list) {
    if (n !== seq) return;
    phrases = list;
    onChange();
  }

  function rows(text, first) {
    const q = text.trim().toLowerCase();
    return phrases.filter((p) => p.toLowerCase() !== q && p !== first.url).slice(0, SHOWN)
      .map((p) => ({ icon: "search", title: p, sub: "Pesquisar com " + T.util.engineName(S.settings()), url: p }));
  }

  /* The opt-in card, like Vivaldi's: suggestions are off until the user says yes. */
  function card(text) {
    if (enabled() || S.ui.suggestDismissed || !sendable(text)) return null;
    const enable = () => { S.updateSettings((s) => { s.searchSuggest = true; }); ask(text); onChange(); };
    const dismiss = () => { S.setUi({ suggestDismissed: true }, "suggestDismissed"); onChange(); };
    return h("div", { class: "sg-opt" },
      h("span", { class: "sg-opt-t" }, "Ativar sugestões de pesquisa — envia o que você digita ao buscador"),
      h("button", { class: "btn", onClick: enable }, "Ativar"),
      h("button", { class: "btn", onClick: dismiss }, "Dispensar"));
  }

  T.suggest = { ask, cancel, reset, onSuggest, rows, card, sendable, setOnChange: (fn) => { onChange = fn; } };
})((window.T = window.T || {}));
