(function (T) {
  "use strict";
  const { h } = T.dom, S = T.store;
  const COLS = { min: 3, max: 8 };
  const WIDGETS = [["showClock", "Relógio"], ["showWeather", "Clima"], ["showBookmarks", "Favoritos"], ["showHistory", "Recentes"], ["showStats", "Estatísticas"]];

  const sp = () => S.settings().startPage;
  /* The Godri stats widget shows engines and memory, so it belongs to the technical details. */
  const widgets = () => WIDGETS.filter(([k]) => k !== "showStats" || S.settings().showTechDetails);
  const setPage = (key, value) => S.updateSettings((s) => { s.startPage[key] = value; });

  /* Everything the sheet shows; the start page repaints it when this changes. */
  const stateKey = () => {
    const p = sp();
    return [p.background, p.columns, p.showSearch, p.showClock, p.showWeather, p.showBookmarks, p.showHistory, p.showStats, S.settings().showTechDetails].join("|");
  };

  function toggleRow(label, key) {
    const b = h("button", { class: "toggle", role: "switch", "aria-label": label, "aria-checked": String(sp()[key] !== false) });
    b.addEventListener("click", () => setPage(key, b.getAttribute("aria-checked") !== "true"));
    return h("div", { class: "qs-row" }, h("span", null, label), b);
  }

  function backgrounds() {
    const cur = sp().background || "default";
    const swatches = T.startpage.BGS.map(([v, n]) => h("button", { class: "bg-sw", dataset: { bg: v }, title: n, "aria-label": "Fundo " + n, "aria-pressed": String(cur === v), onClick: () => setPage("background", v) }));
    const own = h("button", { class: "btn", onClick: () => T.startpage.chooseBg() }, T.icon("paint", 14), "Usar minha imagem…");
    const drop = localStorage.getItem(T.startpage.BG_KEY) ? h("button", { class: "btn ghost", onClick: () => T.startpage.removeBg() }, "Tirar a imagem") : null;
    return h("div", { class: "qs-sec" }, h("h3", null, "Fundo"), h("div", { class: "bg-opts" }, swatches), h("div", { class: "qs-acts" }, own, drop));
  }

  function columns() {
    const val = h("span", { class: "num" }, String(sp().columns));
    const input = h("input", { type: "range", min: COLS.min, max: COLS.max, step: 1, value: sp().columns, "aria-label": "Atalhos por linha" });
    input.addEventListener("input", () => { val.textContent = input.value; });
    input.addEventListener("change", () => setPage("columns", Number(input.value)));
    return h("div", { class: "qs-sec" }, h("h3", null, "Atalhos por linha"), h("div", { class: "qs-row" }, input, val));
  }

  function build(close) {
    return h("aside", { class: "qs", role: "dialog", "aria-label": "Ajustes rápidos" },
      h("div", { class: "qs-head" }, h("h2", null, "Ajustes rápidos"),
        h("button", { class: "ibtn qs-close", title: "Fechar", "aria-label": "Fechar", onClick: close }, T.icon("close", 16))),
      backgrounds(), columns(),
      h("div", { class: "qs-sec" }, h("h3", null, "Mostrar"), toggleRow("Mostrar a busca", "showSearch"), widgets().map(([k, n]) => toggleRow(n, k))));
  }

  T.startSheet = { build, stateKey, COLS };
})((window.T = window.T || {}));
