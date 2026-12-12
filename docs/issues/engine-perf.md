# Especificação: motor, desempenho e agrupamento

## p7-servo
Teto de memória por aba Servo. `memory.rs` mede o processo (`app_megabytes`) e a árvore do WebView2 (`tree_megabytes`), mas não a aba Servo isolada. Precisa de `Servo::create_memory_report` (crate `servo` 0.8) para somar o relatório por webview. `hibernate::plan` já decide descarga por tempo e pressão de memória; o teto por aba Servo entra nele. A ação ao passar do teto tem decisão pendente: perguntar ao usuário, ou trocar sozinho para o Chromium (`swap_engine`, perde o estado da aba: scroll, formulário, vídeo).

Recomendação: trocar sozinho só se a aba está em segundo plano, sem som, sem formulário sujo (`Engine::form_dirty`), sem download; senão, aviso discreto com botão "Trocar para o Chromium". Registrar a escolha em `settings` (`servoCeilingAction`: `ask` | `auto`).

## m1b
`grouping.rs` (naive Bayes de abas, `GroupModel`, `MIN_PROBABILITY` 0,8, `USER_WEIGHT`), fixture pública `app/src/grouping/fixtures/tabs.tsv` (306 linhas), teste `eval` com portões (treinado P 0,904 / R 0,968; portão de precisão 0,90, margem fina). `groups.json` guarda `version`. Todo ajuste novo é julgado pela fixture: mudou o número, rever fixture e varredura (`grouping_sweep`, ignorado por padrão) antes de mexer no portão.

## scripts de medição
`scripts/bench.ps1` (~25 min), `bench-gate.ps1` (~2 min, `bench-baseline.json`), `compat.ps1` (matriz em `docs/COMPAT-SERVO.md`). Todos chamam `stealth-run.ps1`, hoje fora do repo (issue `stealth-run-in-repo`).
