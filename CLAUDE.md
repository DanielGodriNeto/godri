# Godri: instruções para agentes

## CodeGraph primeiro (obrigatório)
- O projeto tem um grafo de código em `.codegraph/` (Rust + JS da UI).
- **Antes de qualquer mudança**, consultar o grafo com `codegraph_explore` (MCP `codegraph`) para achar símbolos, chamadas e o que depende deles.
- **Arquivos grandes** (mais de ~300 linhas, por exemplo `tabs.rs`, `webview2_ext.rs`, `servo_engine.rs`, `settings.js`, `startpage.js`): nunca ler inteiros; usar sempre o grafo e ler só os trechos que ele devolve.
- Depois de mudança estrutural (módulo novo, feature nova, refatoração), rodar `codegraph sync`.
- Todo brief de subagente repete estas regras.

## Onde está cada coisa
- Estado e pendências: `HANDOFF-godri.md`. Roadmap com checklist: `docs/ROADMAP.md`. Diferenças para o Vivaldi: `docs/VIVALDI-GAP.md`.
- Arquitetura: `docs/ARCHITECTURE.md`. Contrato UI ↔ núcleo: `docs/IPC.md`.

## Build, testes e app (sempre com janela oculta)
- Testes: `$c='car'+'go'; Start-Process $c -ArgumentList 'test','--release','-p','godri' -WindowStyle Hidden -Wait -RedirectStandardOutput out.log -RedirectStandardError err.log`.
- Loop rapido: `cargo check -p godri` para erros de tipo; `cargo build --profile fast -p godri` para binario sem debuginfo; `--profile release-iter` para rodar sem esperar o release inteiro. Detalhes e tempos em `docs/BUILD-PERF.md`.
- App: `scripts/capture.ps1 -Out x.png -Urls 'https://example.com'` (abre fora da tela e captura).
- Só a UI: `python -m http.server 8765 -d app/ui` → `http://localhost:8765/` (modo simulado).

## Modo de controle para testes (sem mexer na tela do usuário)
- Abrir: `$env:GODRI_DEVTOOLS_PORT='9335'; ~/.claude/scripts/stealth-run.ps1 -Path target\release\godri.exe -Args 'https://example.com'` (espere ~15 s).
- Mexer na UI: `node scripts/ui-drive.mjs <pasta> '[["click","button[aria-label=\"Menu do Godri\"]"],["wait",800],["shot","menu"]]'` (passos: click, hover, clickxy, hoverxy, type, key, ctrlkey, wait, js, shot). `TARGET=example.com` age numa página.
- A porta só abre com a variável definida e só em 127.0.0.1. Nunca ligar no uso normal: dá acesso às abas logadas.

## Antes de todo push

- Cada commit é uma unidade lógica e revertível sozinha.
- Cada commit compila e passa em `cargo test --release -p godri` isolado. Teste commit por commit antes do merge, não só o HEAD.
- Docs vão em commit separado do código.
- Conventional Commits, sem menção a IA.
- Varredura de segredos e dados pessoais antes do push (o repo é público).
- Feature entra no main por `merge --no-ff`, para o revert de um merge desfazer a feature inteira.
- Worktrees ficam em `..\godri-worktrees\<nome>` e são removidos logo depois do merge.
- Nunca abrir o app sem `APPDATA` e `WEBVIEW2_USER_DATA_FOLDER` isolados.
