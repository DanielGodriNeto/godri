# Especificação: UI e Onda 2

Arquivos: `app/ui/js/*.js` (`tabs.js`, `layout.js`, `toolbar` em `addressbar.js`/`menus.js`, `panels.js`, `startpage.js`, `settings.js`, `shortcuts.js`), `app/ui/css/*.css`, núcleo `tabs.rs`, `tile.rs`, `tile_layouts.rs`, `gesture.rs`, `shortcut_keys.rs`, `popup_layer.rs`. Testes de UI: `app/ui/tests/<nome>.html` com `harness.js`, rodados por `node scripts/ui-check.mjs tests/<arquivo>`. Modo simulado: `python -m http.server 8765 -d app/ui` (`js/mock.js`).

Regras de UI do projeto (`docs/AGENT-RULES-UI.md`): nada técnico na tela fora de "Mostrar detalhes técnicos"; todo ícone com dica (nome + atalho); painel vazio com ilustração e uma frase; ícones próprios 20 px traço 1.3; referência visual em `docs/vivaldi-vault/`.

Limite de teste: a WebView nativa cobre a UI em parte da tela; o ponteiro sobre ela não avisa a UI (por isso a barra vertical que expande ao passar o mouse exige teste no app real, em área oculta). Teste real: `GODRI_DEVTOOLS_PORT` + `scripts/ui-drive.mjs`, sempre com APPDATA e WEBVIEW2_USER_DATA_FOLDER isolados.

Já entregue (não refazer): calculadora, cadeias de comandos, presets de layout, apelidos de busca, Ctrl+Tab por uso, paleta, pilhas, barra vertical, tiling de 2 a 4 abas, acordes, anotação de captura, editor de tema, leitor de feeds, tradução, esconder a barra de ferramentas, editor dos botões do campo de endereço, navegação espacial por teclado (opcional, Shift+setas em abas Chromium).
