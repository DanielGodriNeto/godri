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

## Chrome nativo, ícones vetoriais e ferramentas

O conjunto de ícones vetoriais (`icons/icons.txt`, gerado para `chrome/src/icons.rs` e `app/ui/js/icons.js`), o rasterizador de máscara alfa do chrome nativo e o master vetorial do koi (`scripts/make-icon.py`, `app/ui/assets/icon-koi-*.svg`) são arte original deste repositório; nenhum path de terceiros foi copiado. O crate `godri-chrome` e a UI nativa também são código próprio do Godri.

| Projeto / ferramenta | Licença | Uso / referência |
|---|---|---|
| [Chromium](https://github.com/chromium/chromium) | BSD-3-Clause | Referência de arquitetura de chrome (tab strip, omnibox, reconciliação incremental); nenhum código copiado. |
| [Ladybird](https://github.com/LadybirdBrowser/ladybird) | BSD-2-Clause | Referência conceitual de chrome próprio e LibGUI; nenhum código copiado. |
| [Electron](https://github.com/electron/electron) | MIT | Referência de menu/janela nativa; nenhum código copiado. |
| [egui](https://github.com/emilk/egui) | MIT OR Apache-2.0 | Referência para CLI/ferramenta headless de medição; não linkado. |
| [sccache](https://github.com/mozilla/sccache) | Apache-2.0 | Ferramenta de cache de compilação avaliada em pesquisa; não adotada no build. |
| [Tabler Icons](https://github.com/tabler/tabler-icons) / [Lucide](https://github.com/lucide-icons/lucide) | MIT / ISC | Referência de grade 24x24 e traço; nenhum ícone copiado (arte original). |
| [Pillow](https://python-pillow.org) | MIT-CMU | Dependência de build de `scripts/make-icon.py` para gerar o `.ico` multi-DPI; não embutida no runtime. |
