# Créditos e Licenças Open-Source

O Godri é um navegador open-source e reconhece os seguintes projetos pelos módulos, bibliotecas, padrões arquiteturais e inspirações adotados (com respeito integral às respectivas licenças):

| Projeto | Licença | Uso / Inspiração no Godri |
|---|---|---|
| [FortoGraphy/prism-download-manager](https://github.com/FortoGraphy/prism-download-manager) | MIT | Segmentação multi-conexão, *work-stealing*, *resume* persistente e escalonamento adaptativo em `app/src/download_accel.rs`. |
| [yt-dlp/yt-dlp](https://github.com/yt-dlp/yt-dlp) | Unlicense | Desenho de integração opcional por binário externo pinado para extração de mídia (`#161`); não adotado no código. |
| [brave/adblock-rust](https://github.com/brave/adblock-rust) | MPL-2.0 | Motor de bloqueio, filtros cosméticos, scriptlets e snapshots binários `.dat` (`app/src/blocker.rs`, `filter_lists.rs`). |
| [tauri-apps/wry](https://github.com/tauri-apps/wry) | Apache-2.0 OR MIT | Integração WebView2 e criação dos webviews (`app/src/chromium_engine.rs`). |
| [microsoft/webview2-com](https://github.com/microsoft/webview2-com) | MIT | Bindings Win32 do WebView2: `ICoreWebView2Environment` compartilhado, controladores e filtros de request (`app/src/chromium_engine.rs`, `webview2_ext.rs`). |
| [rust-windowing/winit](https://github.com/rust-windowing/winit) | Apache-2.0 | Janela e event loop do app e da UI nativa (`app/src/main.rs`, `app/src/native_ui/`, `app/src/servo_engine.rs`). |
| [microsoft/windows-rs](https://github.com/microsoft/windows-rs) | MIT OR Apache-2.0 | WinHTTP, DirectWrite e APIs Win32 (`app/src/download_accel.rs`, `app/src/native_ui/canvas.rs`). |
| [servo/servo](https://github.com/servo/servo) | MPL-2.0 | Motor de renderização em Rust embarcado (crate `servo` 0.8) e fallback híbrido (`app/src/servo_engine.rs`). |
| [easylist/easylist](https://easylist.to/) e [EasyPrivacy](https://easylist.to/) / [uBlockOrigin/uAssets](https://github.com/uBlockOrigin/uAssets) | GPL-3.0 ou CC BY-SA 3.0 / GPL-3.0 | Listas de filtros baixadas em runtime, nunca versionadas no repo (`app/src/filter_lists.rs`, `list_rules.rs`). |
| [zen-browser/desktop](https://github.com/zen-browser/desktop) | MPL-2.0 | Referência de pesquisa para UX/UI de barra de abas vertical, workspaces e *tiling*; nenhum código copiado (`docs/research/onda5-browsers.md`). |
| [Floorp-Projects/Floorp](https://github.com/Floorp-Projects/Floorp) | MPL-2.0 | Referência de pesquisa para painéis laterais web e layouts personalizáveis; nenhum código copiado. |
| [browser-use/browser-use](https://github.com/browser-use/browser-use) | MIT | Padrão de indexação compacta de elementos interativos do DOM para o modo agente (`app/src/agent/script.rs`). |
| [microsoft/playwright](https://github.com/microsoft/playwright) | Apache-2.0 | Inspiração para checagens de *actionability* (visibilidade, geometria e oclusão via `elementFromPoint`) antes de ações do agente (`app/src/agent/script.rs`); não é dependência. |

> Nota sobre [qutebrowser/qutebrowser](https://github.com/qutebrowser/qutebrowser) (GPL-3.0): usado apenas como referência conceitual de atalhos de teclado; nenhum código GPL-3.0 foi copiado.

## Chrome nativo, ícones vetoriais e ferramentas

O conjunto de ícones vetoriais (`icons/icons.txt`, gerado para `chrome/src/icons.rs` e `app/ui/js/icons.js`), o rasterizador de máscara alfa do chrome nativo e o master vetorial do koi (`scripts/make-icon.py`, `app/ui/assets/icon-koi-*.svg`) são arte original deste repositório; nenhum path de terceiros foi copiado. O crate `godri-chrome` e a UI nativa também são código próprio do Godri.

| Projeto / ferramenta | Licença | Uso / referência |
|---|---|---|
| [Chromium](https://github.com/chromium/chromium) | BSD-3-Clause | Referência de arquitetura de chrome (tab strip, omnibox, reconciliação incremental); nenhum código copiado. |
| [Ladybird](https://github.com/LadybirdBrowser/ladybird) | BSD-2-Clause | Referência conceitual de chrome próprio e LibGUI; nenhum código copiado. |
| [Electron](https://github.com/electron/electron) | MIT | Referência de menu/janela nativa; nenhum código copiado. |
| [Vivaldi](https://vivaldi.com) / [mozilla/firefox](https://github.com/mozilla/firefox) | Proprietário (freeware) / MPL-2.0 | Referência de UI, alvo de comparação e baseline de benchmarks (`docs/VIVALDI-GAP.md`, `docs/vivaldi-vault/`, `scripts/bench.ps1`); nenhum código ou asset copiado. |
| Microsoft (Segoe UI / Segoe UI Variable / Bahnschrift / Cascadia Mono) | Proprietária (fontes do sistema) | Tipografia da UI web e nativa, referenciada por nome nas pilhas de fontes; nenhuma fonte distribuída (`app/ui/css/tokens.css`, `app/src/native_ui/canvas.rs`). |
| [sccache](https://github.com/mozilla/sccache) | Apache-2.0 | Ferramenta de cache de compilação avaliada em pesquisa; não adotada no build. |
| [LLVM](https://llvm.org/) (`rust-lld`) | Apache-2.0 WITH LLVM-exception | Linker configurado em `.cargo/config.toml` e perfis de build documentados em `docs/BUILD-PERF.md`. |
| [Lucide](https://github.com/lucide-icons/lucide) | ISC (partes MIT, de Feather, Cole Bemis) | Conjunto de ícones da barra e das abas: os caminhos vetoriais de `icons/icons.txt` vêm do Lucide 0.511.0, convertidos para curvas M/L/C/Z pelo gerador. Tabler Icons: referência de grade 24x24, nenhum ícone copiado. |
| [Pillow](https://python-pillow.org) | MIT-CMU | Dependência de build de `scripts/make-icon.py` e `assets/icons/koi-g/v2/engine.py` para gerar/tratar imagens; não embutida no runtime. |
| [Node.js](https://github.com/nodejs/node) | MIT | Harness de benchmark e checagem da UI com CDP puro via WebSocket nativo (`bench/action-suite.mjs`, `scripts/ui-check.mjs`); não embutido no runtime. |
