/* Agent bar: "Parar IA", and the banner shown while an agent tab waits for the human. */
(function (T) {
  "use strict";
  const { h, mount } = T.dom, S = T.store;
  const el = () => document.getElementById("agentbar");

  const waitingTab = (tabs) => tabs.find((t) => t.agent && t.agentWaiting && t.active) || tabs.find((t) => t.agent && t.agentWaiting) || null;

  function waitingRow(t) {
    const here = t.active;
    const action = here
      ? h("button", { class: "btn sm primary", onClick: () => T.ipc.send("agent_resume", { id: t.id }) }, "Devolver para a IA")
      : h("button", { class: "btn sm", onClick: () => T.ipc.send("select", { id: t.id }) }, "Ir para a aba");
    const label = t.agentWaitingBy === "godri" ? "Detectado pelo Godri" : "Mensagem da IA (não verificada)";
    const reason = String(t.agentWaiting || "");
    const shown = reason.length > 140 ? reason.slice(0, 139) + "…" : reason;
    const note = h("span", { class: "ab-note" }, label + ": " + shown);
    return [h("span", { class: "ab-tag" }, "IA"), h("span", { class: "ab-msg" }, "A IA pediu sua ajuda nesta aba"), note, action];
  }

  function idleRow(count) {
    const label = count === 1 ? "1 aba da IA aberta" : count + " abas da IA abertas";
    return [h("span", { class: "ab-tag" }, "IA"), h("span", { class: "ab-msg" }, label), h("button", { class: "btn sm danger", onClick: () => T.ipc.send("agent_stop") }, "Parar IA")];
  }

  function stoppedRow() {
    return [h("span", { class: "ab-tag" }, "IA"), h("span", { class: "ab-msg" }, "IA parada. Reinicie o Godri para liberar de novo.")];
  }

  const KIND_LABEL = { camera: "a câmera", microphone: "o microfone", geolocation: "sua localização", notifications: "enviar notificações", clipboard: "ler a área de transferência" };

  let shownPrompt = null;

  /* A site asks for a permission: nothing is granted unless the user says yes. */
  function permissionRow(p) {
    const answer = (allow, remember) => T.ipc.send("permission_answer", { id: p.id, allow, remember });
    const box = h("input", { type: "checkbox", id: "perm-remember", "aria-label": "Lembrar esta escolha para este site" });
    const row = [
      h("span", { class: "ab-tag" }, "SITE"),
      h("span", { class: "ab-msg" }, p.origin + " quer usar " + (KIND_LABEL[p.kind] || p.kind)),
    ];
    if (p.canRemember) row.push(h("label", { class: "ab-note", style: { display: "flex", gap: ".25rem", alignItems: "center", cursor: "pointer" } }, box, "Lembrar"));
    row.push(h("button", { class: "btn sm primary", onClick: () => answer(true, box.checked) }, "Permitir"));
    row.push(h("button", { class: "btn sm", onClick: () => answer(false, box.checked) }, "Bloquear"));
    return row;
  }

  let shownAuth = null;

  /* HTTP authentication: its own box, separate from the site permission prompt. */
  function authRow(p) {
    const user = h("input", { class: "field auth-user", type: "text", placeholder: "Usuário", "aria-label": "Usuário", autocomplete: "off", spellcheck: false });
    const pass = h("input", { class: "field auth-pass", type: "password", placeholder: "Senha", "aria-label": "Senha", autocomplete: "off" });
    const submit = () => T.ipc.send("auth_answer", { id: p.id, username: user.value, password: pass.value });
    const cancel = () => T.ipc.send("auth_cancel", { id: p.id });
    const onKey = (e) => { if (e.key === "Enter") submit(); };
    user.addEventListener("keydown", onKey);
    pass.addEventListener("keydown", onKey);
    return [
      h("span", { class: "ab-tag" }, "HTTP"),
      h("span", { class: "ab-msg" }, p.origin + " pede usuário e senha" + (p.forProxy ? " (proxy)" : "")),
      user,
      pass,
      h("button", { class: "btn sm primary", onClick: submit }, "Entrar"),
      h("button", { class: "btn sm", onClick: cancel }, "Cancelar"),
    ];
  }

  let lastSig = null;

  function render() {
    const bar = el();
    if (!bar) return;
    const st = S.get(), agentTabs = st.tabs.filter((t) => t.agent);
    if (st.authPrompt) {
      bar.hidden = false;
      bar.classList.remove("waiting", "perm");
      bar.classList.add("auth");
      // Same request: keep the inputs as they are, so typed fields survive routine state pushes.
      if (shownAuth !== st.authPrompt.id) mount(bar, ...authRow(st.authPrompt));
      shownAuth = st.authPrompt.id;
      shownPrompt = null;
      lastSig = null;
      return;
    }
    shownAuth = null;
    bar.classList.remove("auth");
    if (st.permissionPrompt) {
      bar.hidden = false;
      bar.classList.remove("waiting");
      bar.classList.add("perm");
      // Same question: keep the bar as it is, so a ticked "Lembrar" survives routine state pushes.
      if (shownPrompt !== st.permissionPrompt.id) mount(bar, ...permissionRow(st.permissionPrompt));
      shownPrompt = st.permissionPrompt.id;
      lastSig = null;
      return;
    }
    shownPrompt = null;
    bar.classList.remove("perm");
    const waiting = waitingTab(agentTabs);
    const sig = st.agent.enabled && !st.agent.active
      ? "stopped"
      : waiting
        ? ["wait", waiting.id, waiting.active, waiting.agentWaitingBy, waiting.agentWaiting, st.agent.active].join("|")
        : (st.agent.enabled && agentTabs.length ? "idle|" + agentTabs.length : "none");
    if (sig === lastSig) return;
    lastSig = sig;
    let rows = null;
    if (st.agent.enabled && !st.agent.active) rows = stoppedRow();
    else if (waiting) rows = waitingRow(waiting);
    else if (st.agent.enabled && agentTabs.length) rows = idleRow(agentTabs.length);
    bar.hidden = !rows;
    bar.classList.toggle("waiting", !!waiting && st.agent.active);
    if (rows) mount(bar, ...rows);
  }

  T.agentbar = { render };
})((window.T = window.T || {}));
