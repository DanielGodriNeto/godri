# Créditos e Licenças Open-Source

O Godri é um navegador open-source e reconhece os seguintes projetos pelos módulos, bibliotecas, padrões arquiteturais e inspirações adotados (com respeito integral às respectivas licenças):

| Projeto | Licença | Uso / Inspiração no Godri |
|---|---|---|
| [FortoGraphy/prism-download-manager](https://github.com/FortoGraphy/prism-download-manager) | MIT | Segmentação multi-conexão, *work-stealing*, *resume* persistente e escalonamento adaptativo em `app/src/download_accel.rs`. |
| [yt-dlp/yt-dlp](https://github.com/yt-dlp/yt-dlp) | Unlicense | Desenho de integração opcional por binário externo pinado para extração de mídia (`#161`). |
| [brave/adblock-rust](https://github.com/brave/adblock-rust) | MPL-2.0 | Motor de bloqueio, filtros cosméticos, scriptlets e snapshots binários `.dat` (`app/src/blocker.rs`, `filter_lists.rs`). |
| [tauri-apps/wry](https://github.com/tauri-apps/wry) | Apache-2.0 | Integração WebView2, gerenciamento de `ICoreWebView2Environment` compartilhado e ciclo de vida de controllers (`app/src/chromium_engine.rs`). |
| [servo/servo](https://github.com/servo/servo) | MPL-2.0 | Motor de renderização em Rust embarcado e fallback híbrido (`app/src/servo_engine.rs`). |
| [zen-browser/desktop](https://github.com/zen-browser/desktop) | MPL-2.0 | Inspiração de UX/UI para barra de abas vertical, workspaces, *tiling* e reconciliação incremental sem flicker. |
| [Floorp-Projects/Floorp](https://github.com/Floorp-Projects/Floorp) | MPL-2.0 | Inspiração de UX para painéis laterais web e layouts personalizáveis. |
| [browser-use/browser-use](https://github.com/browser-use/browser-use) | MIT | Padrão de indexação compacta de elementos interativos do DOM para o modo agente (`app/src/agent/script.rs`). |
| [microsoft/playwright](https://github.com/microsoft/playwright) | Apache-2.0 | Checagens de *actionability* (visibilidade, geometria e oclusão via `elementFromPoint`) antes de ações do agente (`app/src/agent/script.rs`). |

> Nota sobre [qutebrowser/qutebrowser](https://github.com/qutebrowser/qutebrowser) (GPL-3.0): usado apenas como referência conceitual de atalhos de teclado; nenhum código GPL-3.0 foi copiado.
