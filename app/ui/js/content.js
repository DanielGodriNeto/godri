(function (T) {
  "use strict";
  const { h, mount } = T.dom, U = T.util;
  let internal, mock, startRoot, setRoot, readRoot, shown = "", mockKey = "", held = false;

  function kindOf(tab) {
    if (!tab) return "none";
    if (tab.url.indexOf("godri://start") === 0) return "start";
    if (tab.url.indexOf("godri://settings") === 0) return "settings";
    if (T.reader.has(tab)) return "reader";
    return "web";
  }

  function showInternal(kind) {
    if (shown !== kind) {
      mount(internal, kind === "start" ? startRoot : kind === "reader" ? readRoot : setRoot);
      internal.scrollTop = 0;
      shown = kind;
    }
    internal.classList.add("on");
  }

  function mockPage(tab) {
    const key = tab.id + "|" + tab.url + "|" + tab.title + "|" + tab.engine + "|" + tab.hibernated;
    if (key === mockKey) return;
    mockKey = key;
    const bars = [92, 78, 96, 64, 88, 72].map((w) => h("div", { class: "bar", style: { width: w + "%" } }));
    mount(mock, h("div", { class: "mp" },
      h("small", null, (tab.engine === "servo" ? "Servo" : "Chromium") + " · " + U.host(tab.url) + " · conteúdo simulado"),
      h("h1", null, tab.title || tab.url),
      h("p", null, "Em produção, esta área é coberta pela visão nativa do motor. No modo simulado, ela mostra um espaço reservado para a página."),
      bars, tab.hibernated ? h("p", null, "Aba hibernada: será recarregada ao selecionar.") : null));
  }

  function render() {
    const tab = T.store.activeTab();
    const kind = kindOf(tab);
    internal.classList.remove("on");
    mock.classList.remove("on");
    T.reader.prune();
    if (kind === "reader") {
      showInternal(kind);
      T.reader.update(tab);
    } else if (kind === "start" || kind === "settings") {
      showInternal(kind);
      (kind === "start" ? T.startpage : T.settingsPage).update();
    } else if (kind === "web" && T.ipc.isMock) {
      mock.classList.add("on");
      mockPage(tab);
    }
    mock.classList.toggle("held", held);
  }

  function init() {
    internal = document.getElementById("internal");
    mock = document.getElementById("mock-page");
    startRoot = T.startpage.build();
    setRoot = T.settingsPage.build();
    readRoot = T.reader.build();
  }

  /* Mock-mode counterpart of the core hiding engine views when layout height is 0. */
  function onLayout(m) {
    held = m.height === 0;
    if (mock) mock.classList.toggle("held", held);
  }

  T.content = { init, render, onLayout };
})((window.T = window.T || {}));
