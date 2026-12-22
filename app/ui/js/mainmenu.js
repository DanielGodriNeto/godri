/* Main menu (logo button): Vivaldi-style top level with submenus. Every item runs an existing action. */
(function (T) {
  "use strict";
  const S = T.store, U = T.util;

  const send = (cmd, data) => T.ipc.send(cmd, data);

  function fileMenu(A, t, internal) {
    const C = T.caps;
    return [
      { label: "Nova aba", icon: "plus", kbd: "Ctrl+T", onClick: () => A.newTab() },
      { label: "Nova aba privada", icon: "lock", kbd: "Ctrl+Shift+N", onClick: () => A.newPrivateTab() },
      { label: "Fechar aba", icon: "close", kbd: "Ctrl+W", disabled: !t, onClick: () => A.run("close-tab") },
      { label: "Reabrir aba fechada", icon: "undo", kbd: "Ctrl+Shift+T", disabled: !S.get().closedCount, onClick: () => A.run("reopen") },
      { sep: true },
      { label: "Salvar na lista de leitura", icon: "reading", disabled: internal, onClick: () => send("reading_add", { url: t.url, title: t.title }) },
      C.item(t, "savePdf", { label: "Salvar como PDF", icon: "download", disabled: internal, onClick: () => A.run("save-pdf") }),
      C.item(t, "print", { label: "Imprimir…", icon: "print", kbd: "Ctrl+P", disabled: internal, onClick: () => A.run("print") }),
      ...(C.can(t, "print") && C.can(t, "savePdf") ? [] : [C.openInChromium(t)]),
    ];
  }

  function editMenu(A, internal) {
    return [
      { label: "Localizar na página", icon: "search", kbd: "Ctrl+F", disabled: internal, onClick: () => A.run("find") },
      { label: "Anotar esta página", icon: "note", disabled: internal, onClick: () => A.togglePanel("notes") },
      { sep: true },
      { label: "Comandos rápidos", icon: "cmd", kbd: "Ctrl+K", onClick: () => T.palette.open() },
    ];
  }

  function viewMenu(A, t, internal) {
    const C = T.caps;
    return [
      { label: "Modo leitura", icon: "reader", kbd: "F9", disabled: internal, onClick: () => T.reader.toggle() },
      C.item(t, "translate", { label: "Traduzir a página", icon: "globe", disabled: internal, onClick: () => T.translate.start() }),
      ...(C.can(t, "translate") ? [] : [C.openInChromium(t)]),
      { sep: true },
      { label: "Aumentar zoom", icon: "zoom", kbd: "Ctrl++", disabled: internal, onClick: () => A.zoomBy(0.1) },
      { label: "Diminuir zoom", icon: "zoom", kbd: "Ctrl+-", disabled: internal, onClick: () => A.zoomBy(-0.1) },
      { label: "Zoom padrão", icon: "zoom", kbd: "Ctrl+0", disabled: internal, onClick: () => A.run("zoom-reset") },
      { sep: true },
      { label: "Mostrar ou ocultar o painel lateral", icon: "panel", kbd: "F4", onClick: () => A.run("toggle-panel") },
      { label: "Mostrar ou ocultar a barra de status", icon: "layout", onClick: () => A.run("status") },
      { label: "Página inicial", icon: "home", onClick: () => A.run("start") },
    ];
  }

  function bookmarksMenu(A, internal) {
    return [
      { label: "Adicionar ou remover favorito", icon: "star", kbd: "Ctrl+D", disabled: internal, onClick: () => A.run("bookmark") },
      { sep: true },
      { label: "Favoritos", icon: "bookmark", kbd: "Ctrl+B", onClick: () => A.togglePanel("bookmarks") },
      { label: "Lista de leitura", icon: "reading", kbd: "Ctrl+Shift+L", onClick: () => A.togglePanel("reading") },
    ];
  }

  function toolsMenu(A, internal) {
    return [
      { label: "Histórico", icon: "history", kbd: "Ctrl+H", onClick: () => A.togglePanel("history") },
      { label: "Downloads", icon: "download", kbd: "Ctrl+J", onClick: () => A.togglePanel("downloads") },
      { sep: true },
      { label: "Capturar a página visível", icon: "camera", kbd: "Ctrl+Shift+S", disabled: internal, onClick: () => A.run("capture-page") },
      { label: "Capturar uma área", icon: "camera", kbd: "Ctrl+Shift+A", disabled: internal, onClick: () => A.run("capture-area") },
      { label: "Capturar a página inteira", icon: "camera", disabled: internal, onClick: () => A.run("capture-full") },
      { sep: true },
      { label: "Organizar abas lado a lado", icon: "layout", onClick: () => A.run("tile") },
      { label: "Separar abas lado a lado", icon: "layout", onClick: () => A.run("untile") },
      { sep: true },
      { label: "Configurações", icon: "sliders", kbd: "Ctrl+,", onClick: () => A.openInternal("godri://settings") },
    ];
  }

  function windowMenu(A, t) {
    return [
      { label: "Janelas e abas", icon: "window", kbd: "Ctrl+Shift+Y", onClick: () => A.togglePanel("window") },
      { label: "Novo espaço de trabalho", icon: "layers", onClick: () => A.run("new-workspace") },
      { sep: true },
      { label: "Hibernar aba atual", icon: "moon", disabled: !t, onClick: () => A.run("hibernate") },
      { label: "Fechar abas duplicadas", icon: "close", onClick: () => A.run("close-duplicates") },
      { label: "Painel de memória", icon: "memory", onClick: () => A.togglePanel("memory") },
    ];
  }

  function helpMenu(A) {
    return [{ label: "Atalhos de teclado", icon: "keyboard", onClick: () => A.openInternal("godri://settings", "atalhos") }];
  }

  /* Vivaldi's top level has no icons, only the label and (here) a chevron. */
  function items(t, internal) {
    const A = T.actions;
    return [
      { label: "Arquivo", sub: fileMenu(A, t, internal) },
      { label: "Editar", sub: editMenu(A, internal) },
      { label: "Exibir", sub: viewMenu(A, t, internal) },
      { label: "Favoritos", sub: bookmarksMenu(A, internal) },
      { label: "Ferramentas", sub: toolsMenu(A, internal) },
      { label: "Janela", sub: windowMenu(A, t) },
      { label: "Ajuda", sub: helpMenu(A) },
    ];
  }

  function open(anchor) {
    const t = S.activeTab(), internal = !t || U.isInternal(t.url);
    T.menus.showAt(anchor, items(t, internal), "right");
  }

  T.mainmenu = { open, items };
})((window.T = window.T || {}));
