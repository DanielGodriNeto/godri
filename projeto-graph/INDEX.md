# Godri — Mapa do Projeto (`projeto-graph`)

Navegador híbrido Windows em Rust (`app/src/`) + UI WebView2 (`app/ui/`) que combina **Servo 0.8.0** e **Chromium (WebView2)** na mesma janela.

## Arquitetura e Módulos Principais
- **Núcleo & Ciclo de Vida (`app/src/`):**
  - `main.rs`, `model.rs`, `commands.rs`: loop de eventos `winit`, estado reativo e despacho de comandos IPC (`StateCache` / `onStatePatch`).
  - `tabs.rs`, `tabs/` (`invariants.rs`, `hibernate.rs`, `reuse.rs`, `tab_meta.rs`, `tab_policy.rs`, `closed.rs`): gerenciamento de abas, workspaces, pilhas, isolamento privado/agente e hibernação.
  - `factory.rs`, `router.rs`, `rules.rs`, `servo_engine.rs`, `servo_fallback.rs`, `chromium_engine.rs`, `webview2_ext.rs`: seleção de motor (`Auto`/`Servo`/`Chromium`), prewarm isolado (`WarmView`) e fallback rápido.
  - `jumplist.rs`: integração com a Jump List do Windows (tarefas e itens recentes/fixos).
  - `native_ui/`: UI nativa padrão em Rust (sem WebView2 em StartPage/shell).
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
- UI nativa Rust é o padrão; `--webview-ui` é apenas fallback opcional.
- Nunca abrir `godri.exe` sem isolar `APPDATA` e `WEBVIEW2_USER_DATA_FOLDER`.
- Usar `codegraph_explore` antes de ler arquivos >300 linhas; rodar `codegraph sync` após mudanças estruturais.
- Builds/testes sempre com janela oculta e `CARGO_TARGET_DIR` definido; commits atômicos em Conventional Commits sem menção a IA.
- Delegação OpenCode-first (subagentes/rotas OpenCode antes de outros provedores).

## Métricas Verificadas
- StartPage: 1 proc / 3 MB (nativa) vs WebView2: 7 procs / 100 MB.
- Chromium 3 abas: 106.9 MB → 58.2 MB (-45.6%).
- Servo 3 abas: 1476 ms → 1184 ms (-19.8%).
- Vivaldi 30 abas (baseline): 4648.2 MB (29 procs) vs Godri 2 janelas: 596.2 MB (16 procs).
- Vivaldi Top-100: 5296.8 MB (116 procs).
- Testes Rust: 983 passando.

## Estado Atual & Próximo Passo
- **Próximo passo:** abrir abas de CLI em background de forma lazy dentro de `build_model()` para suportar 30–100+ abas em 1 janela.
