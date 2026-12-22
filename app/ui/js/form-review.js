/* Form review board: lists field -> value from the local profile and lets the user
   pick which fields to fill. Sensitive fields (password, card, document) and submit
   controls are ignored even if a proposal carries them. The board never sends or
   clicks a submit button; the apply handler receives only the chosen markers, so
   the values stay local and are re-read from the profile by the core. */
(function (T) {
  "use strict";
  const { h } = T.dom;

  const HINTS = [
    "password", "passwd", "pwd", "senha", "contrasena", "passcode",
    "cardnumber", "cardnum", "creditcard", "cardholder", "ccnum", "securitycode",
    "expirydate", "expirationdate", "expdate", "cvv", "cvc", "cartao", "validade",
    "tarjeta", "codigodeseguranca",
    "cpf", "cnpj", "cnh", "documento", "passaporte", "passport", "dni", "cedula",
    "identidade", "identitycard", "identitynumber", "socialsecurity", "ssn", "nif",
    "tituloeleitor", "reservista",
  ];
  const SHORT_HINTS = ["rg"];
  const PASSWORD_AUTOCOMPLETE = ["current-password", "new-password", "one-time-code"];
  const BLOCKED_TYPES = ["submit", "button", "reset", "image", "file", "hidden", "password", "checkbox", "radio"];
  const BLOCKED_TAGS = ["button", "select", "option"];

  function fold(text) {
    return String(text == null ? "" : text)
      .toLowerCase()
      .normalize("NFD")
      .replace(/[\u0300-\u036f]/g, "")
      .replace(/[^a-z0-9]/g, "");
  }

  function shortHit(name) {
    return SHORT_HINTS.some((s) => name === s || name.startsWith(s) || (name.endsWith(s) && name !== "org"));
  }

  function isSensitive(field) {
    if (!field || typeof field !== "object") return true;
    if (field.sensitive === true) return true;
    const type = String(field.type || "").toLowerCase();
    if (type === "password") return true;
    const tokens = String(field.autocomplete || "").toLowerCase().split(/\s+/).filter(Boolean);
    if (tokens.some((t) => PASSWORD_AUTOCOMPLETE.includes(t) || t.startsWith("cc-"))) return true;
    const names = [field.name, field.id, field.ariaLabel, field.label, field.placeholder].map(fold);
    return names.some((n) => HINTS.some((x) => n.includes(x)) || shortHit(n));
  }

  function fillable(field) {
    const tag = String(field.tag || "").toLowerCase();
    if (BLOCKED_TAGS.includes(tag)) return false;
    const type = String(field.type || "").toLowerCase();
    if (BLOCKED_TYPES.includes(type)) return false;
    if (String(field.role || "").toLowerCase() === "submit") return false;
    const marker = String(field.marker == null ? "" : field.marker);
    return /^[A-Za-z0-9_-]{1,32}$/.test(marker);
  }

  function labelOf(field) {
    const raw = field.label || field.ariaLabel || field.placeholder || field.name || field.id || "campo";
    return String(raw).replace(/[\u0000-\u001f\u007f]/g, " ").trim().slice(0, 120) || "campo";
  }

  function clean(fields) {
    const out = [];
    const seen = new Set();
    for (const field of Array.isArray(fields) ? fields : []) {
      if (!field || typeof field !== "object") continue;
      if (!fillable(field) || isSensitive(field)) continue;
      const marker = String(field.marker);
      if (seen.has(marker)) continue;
      seen.add(marker);
      out.push({ marker, label: labelOf(field), value: typeof field.value === "string" ? field.value : String(field.value == null ? "" : field.value) });
    }
    return out;
  }

  function build(proposal, handlers) {
    const rows = clean(proposal && proposal.fields);
    const callbacks = handlers && typeof handlers === "object" ? handlers : {};
    let applied = false;
    const box = h("section", { class: "fr-board", "aria-label": "Revisao de preenchimento" });
    box.appendChild(h("h3", { class: "fr-title" }, "Preenchimento proposto"));
    box.appendChild(h("p", { class: "fr-note" }, "Confira campo e valor. So os campos marcados serao preenchidos; o envio do formulario continua manual."));

    if (!rows.length) {
      box.appendChild(h("p", { class: "fr-empty" }, "Nenhum campo para preencher."));
      return box;
    }

    const entries = rows.map((row) => {
      const check = h("input", { type: "checkbox", "aria-label": "Preencher " + row.label, "data-marker": row.marker });
      check.checked = true;
      const item = h("li", { class: "fr-row" },
        h("label", { class: "fr-pick" }, check, h("span", { class: "fr-field" }, row.label)),
        h("span", { class: "fr-sep", "aria-hidden": "true" }, "->"),
        h("span", { class: "fr-value" }, row.value));
      return { row, box: check, item };
    });
    box.appendChild(h("ul", { class: "fr-list" }, entries.map((e) => e.item)));

    const apply = h("button", { class: "btn primary", type: "button", "data-act": "apply" }, "Aplicar selecionados");
    const cancel = h("button", { class: "btn ghost", type: "button", "data-act": "cancel" }, "Cancelar");

    function update() {
      const any = entries.some((e) => e.box.checked);
      apply.disabled = applied || !any;
    }

    function onApply() {
      if (applied) return;
      const markers = entries.filter((e) => e.box.checked).map((e) => e.row.marker);
      if (!markers.length) return;
      applied = true;
      update();
      if (typeof callbacks.apply === "function") callbacks.apply(markers);
    }

    entries.forEach((e) => e.box.addEventListener("change", update));
    apply.addEventListener("click", onApply);
    cancel.addEventListener("click", () => {
      if (applied) return;
      if (typeof callbacks.cancel === "function") callbacks.cancel();
    });
    update();
    box.appendChild(h("div", { class: "fr-actions" }, apply, cancel));
    return box;
  }

  T.formReview = { build, isSensitive };
})((window.T = window.T || {}));
