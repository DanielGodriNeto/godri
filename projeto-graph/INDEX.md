# Godri — Mapa do Projeto (`projeto-graph`)

Navegador híbrido Windows em Rust (`app/src/`) + UI WebView2 (`app/ui/`) que combina **Servo 0.8.0** e **Chromium (WebView2)** na mesma janela.

## Arquitetura e Módulos Principais
- **Núcleo & Ciclo de Vida (`app/src/`):**
  - `main.rs`, `model.rs`, `commands.rs`: loop de eventos `winit`, estado reativo e despacho de comandos IPC (`StateCache` / `onStatePatch`).
  - `tabs.rs`, `tabs/` (`invariants.rs`, `hibernate.rs`, `reuse.rs`, `tab_meta.rs`, `tab_policy.rs`, `closed.rs`): gerenciamento de abas, workspaces, pilhas, isolamento privado/agente e hibernação.
  - `factory.rs`, `router.rs`, `rules.rs`, `servo_engine.rs`, `servo_fallback.rs`, `chromium_engine.rs`, `webview2_ext.rs`: seleção de motor (`Auto`/`Servo`/`Chromium`), prewarm isolado (`WarmView`) e fallback rápido.
- **Rede, Bloqueio & Segurança:**
  - `blocker.rs`, `cosmetic.rs`, `scriptlets.rs`, `filter_lists.rs`, `https_only.rs`, `net_guard.rs`, `net_proxy.rs`, `ipc_gate.rs`.
  - `download_accel.rs`, `downloads.rs`, `http_get.rs`: gerenciador de downloads paralelo segmentado com *work-stealing* e *resume* persistente (`.godri-dl.json`).
- **Armazenamento, IA & Agrupamento:**
  - `library.rs` (`VecDeque` histórico/favoritos/notas), `store.rs`, `session.rs`, `saved_sessions.rs`, `omnibox.rs`.
  - `grouping.rs`, `grouping/`: agrupamento inteligente de abas (M1b) e avaliação local offline.
  - `agent/` (`mod.rs`, `guard.rs`, `pipe.rs`, `proto.rs`, `rules.rs`, `script.rs`, `token.rs`): controle autenticado via pipe com aprovação humana em `eval`, *defang* e isolamento de campos sensíveis.
  - `obscura/`: pesquisa privada com rate-limit por eTLD+1 e pinagem de binário.
- **Interface (`app/ui/`):**
  - `js/` (`tabs.js`, `state.js`, `actions.js`, `panels.js`, `startpage.js`, `addressbar.js`, `window.js`, etc.) + `css/` + `tests/` (`ui-check.mjs`).
- **Testes & Benchmarks:**
  - `proptest.rs`, `proptest_net.rs`, `proptest_agent.rs`, `prop_tests.rs`: property tests determinísticos em stdlib pura.
  - `scripts/playtest-stress.ps1`, `scripts/sim-actions.ps1`, `scripts/bench-gate.ps1`.

## Regras Fixas
- Nunca abrir `godri.exe` sem isolar `APPDATA` e `WEBVIEW2_USER_DATA_FOLDER`.
- Usar `codegraph_explore` antes de ler arquivos >300 linhas; rodar `codegraph sync` após mudanças estruturais.
- Builds/testes sempre com janela oculta e `CARGO_TARGET_DIR` definido; commits atômicos em Conventional Commits sem menção a IA.

## Estado Atual & Próximo Passo
- Sprint paralelo (2026-12-16) em worktrees dedicadas (`..\godri-worktrees\*`) resolvendo performance (`< 100 ms`), redução de codebase/warnings (`0` warnings), property tests determinísticos, hardening do agente IA, simulador `sim-actions.ps1` e downloader paralelo estilo Prism.
- **Próximo passo:** integrar as branches validadas via `merge --no-ff` no `main` após commitar ou isolar alterações locais em andamento no `main`.
