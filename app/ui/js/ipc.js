(function (T) {
  "use strict";
  const real = !!(window.ipc && typeof window.ipc.postMessage === "function");

  /* PRIVACY, the one send point for typed text. These commands save text to disk or send it to a network service,
     so they are refused while a private tab is active. Returns false when refused. */
  const PRIVATE_REFUSED = new Set(["omnibox_typed", "suggest_query", "nl_command", "assistant_ask", "obscura_run",
    "note_save", "feed_add", "webpanel_add", "session_save", "profile_create", "profile_rename", "group_rename",
    "ext_install", "ai_key_set", "ai_provider_set"]);

  function send(cmd, fields) {
    if (PRIVATE_REFUSED.has(cmd) && T.store && T.store.activeIsPrivate()) {
      if (T.toast) T.toast.show("Indisponível em aba privada");
      return false;
    }
    const msg = Object.assign({ cmd }, fields || {});
    if (real) window.ipc.postMessage(JSON.stringify(msg));
    else T.mock.handle(msg);
    return true;
  }

  T.ipc = { send, isMock: !real };
})((window.T = window.T || {}));
