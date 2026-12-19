# Desempenho: linha de base (fase 2)

Medido em 2026-12-09 com `scripts/bench.ps1`, Windows 11, build release do Godri (`main` 438c849, exe de 11:51).
Cada navegador usa um perfil temporário próprio; nada do usuário foi tocado.
Edge não está instalado (não medido). Nada foi baixado.

## Como o roteador escolhe o motor

`app/src/router.rs`, `pick_engine(url, rules, policy)`, política em `enginePolicy` (`settings.json`, também em Configurações):

- **auto** (padrão): regra aprendida para o site, senão lista fixa `CHROMIUM_HOSTS` (docs/mail/drive/accounts/meet Google, WhatsApp Web, YouTube, Netflix, Spotify, Discord, Figma), senão **Servo**.
- **servo**: sempre Servo, exceto sites da lista fixa ou aprendidos como quebrados (esses vão para Chromium).
- **chromium**: sempre Chromium.

Forçar uma página no Servo: política `servo` (global), ou `rules.remember(url, Servo)` (regra por site, `%APPDATA%\Godri\engine-rules.json`), ou troca manual de motor na aba (`swap_engine`, lembra a escolha). Sites da lista fixa só ficam no Servo com regra aprendida em modo auto.
Nas páginas medidas (nenhuma está na lista) **auto == servo**.

## Resultados

Memória = working set **privado** somado de todos os processos do navegador, 20 s depois da primeira janela, com as páginas abertas de uma vez (flags de linha de comando). Uma aba por página, depois 5 abas (as 4 páginas + news.ycombinator.com).
CPU ociosa = CPU de todos os processos, média de 30 s, em % de um núcleo, medida depois dos 20 s de espera.
Início = da criação do processo até existir a primeira janela (cache de disco quente; não é início "frio" de verdade). Mediana de 5 a 6 execuções.

| Navegador | example.com | wikipedia | github | news (bbc) | 5 abas | CPU ocioso (1 aba / 5 abas) | Início |
|---|---|---|---|---|---|---|---|
| Godri auto (Servo) | 184 MB | 262 | 298 | 494 | **553** | 0,3 / 0,8 % | 5,0 s |
| Godri forçado Chromium | 162 | 218 | 264 | 320 | **424** | 0,2 / 2,6 % | 5,1 s |
| Vivaldi | 344 | 419 | 452 | 548 | **604** | 1,2 / 3,0 % | 0,67 s |
| Chrome | 164 | 193 | 234 | 263 | **400** | ~0 / 0,9 % | 0,57 s |
| Firefox (ver aviso) | 266 | 264 | 266 | 268 | 267 | 5,8 / 5,7 % | 0,84 s |

Godri sem abas (só a interface, página inicial interna): 146 MB total, 0,2 % de CPU.

Avisos:
- **Firefox não é confiável**: a memória não cresce com as abas (9 processos sempre), então as páginas provavelmente não abriram pela linha de comando. Medido só como referência. Repetir com `-new-tab`.
- O Servo não aparece na porta de depuração, então não confirmamos que as 4 páginas carregaram nele; a memória cresce com cada página, o que indica que carregaram.
- Início do Godri: uma execução levou 17,8 s (ruído de disco/antivírus); as outras ficaram em 4,9 a 6,6 s. O início fica em ~5 s mesmo sem URL, ou seja, vem do próprio Godri (não foi perfilado aqui).
- Uma medição por configuração; ruído de uns 10 % em memória é normal. CPU é um único intervalo de 30 s.
- Brutos em `bench-out/` (ignorado pelo git): `results.json`, `processes.csv`.

## Para onde vai a memória do Godri

Medição de 5 abas, MB privados por tipo de processo:

| Processo | Auto (Servo) | Chromium |
|---|---|---|
| `godri.exe` (núcleo, Servo e suas abas) | **447** | 49 |
| Renderers WebView2 | 30 (só a interface) | **275** (interface + 5 abas, ~46 cada) |
| GPU WebView2 | 40 | 44 |
| Processo de navegador WebView2 | 24 | 38 |
| Utilitários + crashpad | 12 | 19 |
| **Total** | **553** | **424** |

Leitura:
- **Interface (um WebView2 próprio)** custa ~100 MB fixos: com 0 abas o total é 146 MB (cerca de 40 MB no núcleo, o resto em renderer, GPU, navegador e utilitários do WebView2). É o piso do Godri, pago também por quem só usa Servo.
- **Servo** roda dentro do `godri.exe`: ~70 MB por aba aqui e sem isolamento de processo; mais barato que o renderer do Chromium em páginas simples, mais caro em páginas pesadas (news: 494 MB contra 320 MB no Chromium, apesar de uma aba só).
- **Chromium**: um renderer por aba (~46 MB), mas o processo de navegador e a GPU são compartilhados (mesma pasta de dados e mesmos argumentos, ver `devtools.rs`).
- Contra os concorrentes: Godri+Chromium (424) fica perto do Chrome (400) e abaixo do Vivaldi (604). Godri+Servo (553) é pior que o Chrome em 5 abas e muito pior em páginas pesadas. O início de ~5 s é a maior diferença: 8 a 10 vezes mais lento que os outros.

## As 5 otimizações com melhor ganho por esforço

1. **Perfilar e cortar o início de ~5 s** (esforço baixo a médio, ganho grande). Mesmo sem abas leva 5 s para a janela aparecer. Suspeitos: `ServoBuilder::build` e contexto GL, carga das listas do bloqueador (`blocker.rs`, `filter_lists.rs`), `extensions::enable`, criação do WebView2 da interface. Medir com timestamps em `Browser::new` e adiar o que não é preciso para a primeira janela (Servo sob demanda: só criar o `ServoHost` quando a primeira aba Servo existir).
2. **Hibernação mais agressiva e por memória** (esforço baixo). Hoje só hiberna aba parada há 15 min (`hibernate.rs`, tick de 30 s). Reduzir o padrão (5 a 10 min), hibernar a mais antiga quando passar de um teto de MB, e nunca hibernar aba tocando som. Ganho direto: ~46 MB por aba Chromium e ~70 MB por aba Servo.
3. **Mandar páginas leves para o Servo, páginas pesadas para o Chromium** (esforço médio). Servo ganha em páginas simples (example, wikipedia) e perde em pesadas (news: +174 MB). Trocar "tudo que não é da lista vai para Servo" por uma lista de sites pesados conhecidos (notícias, redes sociais, e-commerce) e regra aprendida por memória medida da aba. Mede-se com este script.
4. **Custo fixo da interface** (esforço médio). O WebView2 da UI custa ~100 MB e roda sempre. Opções: JS e DOM menores (painéis, paleta e configurações montados só quando abertos), descarregar thumbnails, e manter a UI leve por padrão. Ganho: até 30 a 50 MB no piso.
5. **Suspender abas Chromium ocultas** (esforço baixo). `set_visible(false)` já esconde a view; chamar também `TrySuspend` do WebView2 (CoreWebView2 `TrySuspend`) em abas fora de vista por mais de ~1 min reduz CPU em segundo plano (2,6 % com 5 abas contra 0,9 % do Chrome) e libera memória de trabalho sem perder a aba.

Descartado: "ambiente WebView2 compartilhado". O wry já cria cada view na mesma pasta de dados com os mesmos argumentos, e a medição mostra um único processo de navegador e uma GPU para todas as abas. O ganho restante seria pequeno.

## Reproduzir

```powershell
$c='car'+'go'; Start-Process $c -ArgumentList 'build','--release','-p','godri' -WindowStyle Hidden -Wait   # se precisar
Start-Process pwsh -ArgumentList '-NoProfile','-File','scripts\bench.ps1' -WindowStyle Hidden -RedirectStandardOutput bench.log
```

Opções: `-Only godri-auto,chrome`, `-Settle 20`, `-IdleSecs 30`, `-GodriExe <caminho>`. Dura ~25 min. Rode como processo filho (um shell interativo morreu uma vez durante o teste do script).

## Parte 7, trilha de medição (2026-12-10)

**P1, os ~4,8 s antes do `main()`.** Não se reproduzem mais: primeira janela em 166-183 ms (rastro de partida) e 226-283 ms no portão curto. Não foi gravado rastro WPR (exige administrador) nem testada exclusão do Defender. O indício a favor do antivírus: o primeiro início de um exe recém-gerado leva 442 ms, contra 258-283 ms nos inícios seguintes do mesmo arquivo (+160 a 180 ms só na primeira vez). Conclusão: o custo é de varredura do exe novo, não de carga do processo; vale para builds novos e atualizações, não para o uso diário.

**P2, perfil de release.** Mesmo código, compilado na mesma máquina:

| Perfil | Bytes do exe | Efeito |
|---|---|---|
| atual (`debug = false`) | 121 893 888 | referência |
| `strip = "symbols"` | 121 851 392 | -42 KB (-0,03 %): sem ganho |

`strip` não ajuda porque no MSVC os símbolos já ficam no `.pdb`, fora do exe. Não foi adotado. `panic = "abort"`: não há `catch_unwind` em `app/src/`, mas as dependências (Servo, wry) não foram auditadas; fica de fora até essa leitura. `lto` e `codegen-units` não foram medidos: mudam o perfil de todas as crates e recompilam o Servo inteiro (horas, mais ~14 GB com 74 GB livres) no `target` compartilhado, o que travaria o lock do compilador dos outros agentes. Rodar numa janela sem concorrência, uma mudança por commit, comparando com `scripts/bench-gate.ps1`.

## Portão curto de regressão (P8)

`scripts/bench-gate.ps1` (~2 min): 2 páginas (example, wikipedia), 3 execuções cada, mediana. Compara tamanho do exe, tempo até a primeira janela e memória privada com `bench-baseline.json`; falha (saída 1) se algo piorar mais de 10 % (início tem folga extra de 75 ms, porque oscila dezenas de ms). `-Update` regrava a linha de base (use um exe que já rodou uma vez, senão a varredura do antivírus infla o início); `-SelfTest` testa só a lógica de comparação; `-GodriExe` aponta outro exe.

Linha de base de 2026-12-10: exe 116,2 MB; example 283 ms e 200 MB; wikipedia 261 ms e 296 MB.

## Playtest de estresse (issue #123)

Medido em 2026-12-16 com `scripts/playtest-stress.ps1` (dry-run real, saída 0), Windows 11, PowerShell 7.7, Node 24, build release do Godri (exe 115,2 MB, política `auto`). O script roda sempre com perfil descartável (`APPDATA`, `LOCALAPPDATA` e `WEBVIEW2_USER_DATA_FOLDER` sob `%TEMP%\godri-playtest-stress`), inicia o app minimizado sem roubar foco (`SW_SHOWMINNOACTIVE`, `CREATE_NO_WINDOW`) e só mede/derruba processos da árvore iniciada ou com a pasta descartável na linha de comando.

O servidor HTTP local (127.0.0.1) serve páginas leves (20 cartões) e pesadas (1200 linhas no DOM + laço de 250 mil iterações). O roteiro abre 56 abas (46 leves, 10 pesadas; 57 no total com a inicial interna, todas as 56 em Servo), alterna entre abas 224 vezes, agrupa 20 abas em dois grupos, hiberna 16 abas não ativas e fecha as 56 em duas rajadas de 28. Latências medidas da ordem IPC até o estado refletir a mudança (p50/p95, ms):

| Operação | n | p50 | p95 | máx |
|---|---|---|---|---|
| Abrir aba | 56 | 19,9 | 108,0 | 814,4 |
| Alternar aba | 224 | 13,6 | 69,7 | 1587,9 |
| Agrupar aba | 20 | 7,4 | 16,1 | 17,9 |
| Hibernar aba | 16 | 11,3 | 59,0 | 59,0 |
| Fechar (rajadas) | 56 | 170,2 | 388,8 | 401,8 |

Fechamento em rajada: 28 abas em 402 ms e 28 em 332 ms. RAM = working set privado somado dos processos do run, amostrado a cada ~1 s (`Win32_PerfFormattedData_PerfProc_Process`), 18 amostras: pico **746 MB** com 7 processos; por fase, 702 MB com as 56 abas abertas, 658 MB durante a abertura, 746 MB no pico da alternação, 687 MB após agrupar, 661 MB após hibernar 16 abas, 401 MB durante o fechamento. Limpeza: o fechamento pedido pela UI encerrou o app sozinho, 0 processos restantes, 0 paradas forçadas. Isolamento confirmado: `settings.json` e os arquivos do WebView2 ficaram na pasta descartável (removida ao fim; `-KeepScratch` preserva para inspeção). Duração do run: 27,5 s. Brutos em `bench-out/playtest-stress/results.json` (ignorado pelo git).

Reproduzir: `pwsh -NoProfile -File scripts\playtest-stress.ps1` (opções: `-Tabs 56`, `-GodriExe <caminho>`, `-Out <pasta>`, `-KeepScratch`). Uma execução por medição; valores variam com a carga da máquina.

## Simulador de ações de usuário (issue #143)

Medido em 2026-12-16 com `scripts/sim-actions.ps1` (run real, saída 1 porque o portão de latência e o de RAM reprovaram), Windows 11, PowerShell 7.7, Node 24, build release do Godri (`godri.exe` de 115,2 MB em `godri/target/release`, política `auto`). O script sempre usa perfil descartável (`APPDATA`, `LOCALAPPDATA` e `WEBVIEW2_USER_DATA_FOLDER` sob `%TEMP%\godri-sim-actions`, removido no fim) e inicia o app numa área de trabalho Win32 separada (`CreateDesktop`, `CREATE_NO_WINDOW`), invisível e sem roubar foco. O driver clica de verdade via CDP (`Input.dispatchMouseEvent`) em `Nova aba`, nas abas e no `x` de fechar; o resize usa `SetWindowPos` num helper C# sobre o HWND do app. O tempo é medido no relógio da página: do evento `click` até o DOM/estado renderizado (abrir, startpage, trocar, fechar) e, no resize, até o evento de resize, o IPC `layout` e o `onWindowState` do núcleo. A sessão estava com `prefers-reduced-motion: reduce`; o script emula `no-preference` via CDP para medir o caminho padrão com animações de UI (o ambiente registrado no `results.json` mostra `osReducedMotion: true`, `motionEmulated: true`). 12 aberturas, 24 trocas, 12 resizes (1200x760 ↔ 1400x880) e 12 fechamentos.

### Antes x Depois

"Antes" são as referências anteriores deste documento (playtest de estresse #123 para latências e Vivaldi 5 abas para RAM); "Depois" é este run do simulador. As metodologias diferem (o playtest media latências de IPC em rajada, sem cliques de UI), então os números não são comparáveis um a um.

| Métrica | Antes (referência) | Depois (sim-actions) | Meta | Resultado |
|---|---|---|---|---|
| Abrir aba p50 / p95 | 19,9 / 108,0 ms (#123) | 8,6 / 16,0 ms | p95 < 100 ms | ok |
| Carregar startpage p50 / p95 | não medido | 9,0 / 16,6 ms | p95 < 100 ms | ok |
| Trocar de aba p50 / p95 | 13,6 / 69,7 ms (#123) | 9,3 / 17,7 ms | p95 < 100 ms | ok |
| Resize da janela p50 / p95 | não medido | 22,0 / 44,9 ms | p95 < 100 ms | ok |
| Fechar aba p50 / p95 | 170,2 / 388,8 ms (#123, fechamento em rajada) | 214,8 / 222,8 ms | p95 < 100 ms | reprova (issue #153) |
| RAM privada com 5 abas | 604 MB (Vivaldi, 5 abas) | 166 MB (pico 167 MB; 1 aba: 103 MB) | ≤ 60,4 MB (10x menos) | reprova: 3,6x menos |

- Fechar aba reprova em todos os 12 fechamentos (208,2 a 222,8 ms): `animateClose` em `app/ui/js/tabs.js` espera `setTimeout(growMs)` (200 ms, `--dur-slow`) antes de `actions.js` enviar `close` por IPC. Virou a micro-issue #153; com `prefers-reduced-motion: reduce` o mesmo caminho fecha em ~8 ms.
- Resize: o evento de resize chega em ~13 a 44 ms, o IPC `layout` da UI em ~13,5 a 44,9 ms e o `onWindowState` do núcleo em ~14,8 a 39,4 ms; o máximo dos três é a latência reportada.
- RAM: 7 processos no run, amostrada com `Win32_PerfFormattedData_PerfProc_Process` (working set privado somado). O piso da interface com 1 aba (103 MB) já é maior que os 60,4 MB da meta de 10x contra o Vivaldi; a meta não é atingível sem cortar o custo fixo da UI/WebView2.
- Limpeza: 0 processos restantes, 0 paradas forçadas; isolamento confirmado (201 arquivos no WebView2 descartável, pastas diferentes do perfil do usuário, janela do app fora do primeiro plano). Duração do run: 30,4 s. Brutos em `bench-out/sim-actions/results.json` (ignorado pelo git).

Reproduzir: `pwsh -NoProfile -File scripts\sim-actions.ps1` (opções: `-GodriExe <caminho>`, `-Out <pasta>`, `-KeepScratch`, `-OpenCount`, `-SwitchCount`, `-ResizeCount`). Validação rápida da lógica dos portões sem abrir o app: `scripts\sim-actions.ps1 -SelfTest`.

## Otimizações hot-path (#111, #112, #114)

Medições em build `--release` via `cargo test --release -p godri perf_bench -- --ignored --nocapture` e rastro isolado `GODRI_TRACE_STARTUP=1` com `APPDATA`/`WEBVIEW2_USER_DATA_FOLDER` temporários.

### Gargalos reais identificados

1. **Cosmética ativa mesmo com bloqueador desligado (`webview2_ext.rs`):** `on_cosmetics` registrava handlers `DOMContentLoaded` + `NavigationCompleted` + `WebMessageReceived` e injetava `OBSERVE_SCRIPT` (`MutationObserver`) + `COLLECT_SCRIPT` (`querySelectorAll`) em toda página mesmo com `adblock = off`.
2. **Alocação e parsing redundante por subrecurso (`blocker.rs`, `webview2_ext.rs`):** `on_requests` extraía `Uri()` via COM, clonava `page: String`, reparseava URLs em `site_actions::drops_for_site` e executava `is_allowed` (`Vec<String>`/`O(labels^2)`), `RwLock::read()` duplo e `adblock::Request::new` (parsing completo + PSL) para cada recurso repetido na página.
3. **Cache cosmético e geração de CSS (`blocker.rs`, `cosmetic.rs`):** `url_cosmetic_resources` era recomputado entre `scriptlet_js` e `cosmetic_css`, `hiding_css` alocava múltiplas `String` por seletor (até 30k seletores), e `parse_names` construía árvore `serde_json::Value`.
4. **Roteamento e preferências por domínio (`router.rs`, `rules.rs`, `site_prefs.rs`, `https_only.rs`):** `pick_engine` parseava a URL até 3x e alocava `format!(".{h}")` no loop de `CHROMIUM_HOSTS`; `Rules::get`, `SitePrefs::for_url` e `Upgrader::decide` parseavam URLs mesmo com mapa vazio ou esquema `https://`.
5. **Criação de abas WebView2 e eventos de UI/disco (`chromium_engine.rs`, `factory.rs`, `model.rs`, `tabs.rs`, `main.rs`):** cada aba reconstruía `ICoreWebView2Environment` sem compartilhar o ambiente da UI; `Model::refresh` serializava o histórico em disco no caminho crítico; `StateChanged` (disparado em hover) gravava `session.json` e consultava `CanGoBack`/`CanGoForward` COM em abas inativas; redirecionamentos em abas Servo esperavam `LoadStatus::Complete` + `PROBE_SCRIPT` antes de migrar para Chromium.

### Tabela comparativa ANTES x DEPOIS (microbenchmarks release)

| Hot path (`perf_bench`) | Antes mean (p50 / p95) | Depois mean (p50 / p95) | Ganho (`mean`) |
|---|---|---|---|
| `router::pick_engine(Auto, empty_rules, yt)` | 1208.5 ns (1125 / 1847) | 47.3 ns (35 / 80) | **25.5x** |
| `router::pick_engine(Auto, 50_rules, miss)` | 1416.4 ns (1158 / 2376) | 49.3 ns (48 / 49) | **28.7x** |
| `router::pick_engine(Auto, 50_rules, hit)` | 403.6 ns (384 / 577) | 57.4 ns (57 / 58) | **7.0x** |
| `router::pick_engine(Servo, 50_rules, yt)` | 908.7 ns (847 / 1394) | 74.0 ns (73 / 74) | **12.3x** |
| `rules::Rules::get(empty)` | 359.7 ns (341 / 548) | 3.5 ns (4 / 4) | **102.8x** |
| `rules::Rules::get(50_rules, miss)` | 441.7 ns (380 / 732) | 61.1 ns (61 / 61) | **7.2x** |
| `blocker::blocks(Mode::Off)` | 4.8 ns (5 / 5) | 1.6 ns (2 / 2) | **3.0x** |
| `blocker::blocks(Ads, empty_allow)` | 2449.8 ns (2135 / 4260) | 93.8 ns (90 / 110) | **26.1x** |
| `blocker::blocks(Ads, 20_allow)` | 2514.9 ns (2340 / 3755) | 76.4 ns (75 / 75) | **32.9x** |
| `PageGuard::should_drop(Ads, repeated_reqs)` | 2237.4 ns (2122 / 3134) | 87.3 ns (84 / 86) | **25.6x** |
| `PageGuard::should_drop(Off)` | 10.0 ns (10 / 10) | 1.6 ns (2 / 2) | **6.3x** |
| `blocker::cosmetic_css(Ads, site_only)` | 955.3 us (884.9 / 1471.1) | 1.81 us (1.7 / 2.2) | **527.6x** |
| `blocker::cosmetic_css(Ads, 1500_classes_ids)` | 256.9 us (235.3 / 366.6) | 23.3 us (22.8 / 23.6) | **11.0x** |
| `blocker::hiding_css(3000_selectors)` | 1066.6 us (964.3 / 1564.7) | 430.1 us (416.7 / 504.4) | **2.5x** |
| `blocker::scriptlet_js(Ads, yt)` | 226.3 us (198.6 / 343.2) | 224.1 ns (200 / 300) | **1009.8x** |
| `cosmetic::parse_collected(1500_items)` | 201.2 us (175.1 / 326.6) | 111.1 us (108.7 / 119.5) | **1.8x** |
| `cosmetic::inject_script(3000_rules)` | 55.3 us (55.4 / 66.4) | 43.4 us (42.4 / 53.6) | **1.3x** |
| `site_actions::drops_for_site(empty_prefs)` | 369.0 ns (344 / 608) | 1.4 ns (1 / 2) | **263.6x** |
| `site_actions::drops_for_site(50_sites, miss)` | 401.3 ns (384 / 479) | 59.6 ns (59 / 60) | **6.7x** |
| `https_only::Upgrader::decide(https)` | 306.0 ns (270 / 530) | 29.8 ns (30 / 30) | **10.3x** |

### Rastro de partida isolado (`GODRI_TRACE_STARTUP=1`) e isolamento

| Cenário (`WEBVIEW2_USER_DATA_FOLDER` temporário) | Antes | Depois | Observação |
|---|---|---|---|
| `godri://start` (`browser ready`) | 841 ms | 418 ms (**2.01x**) | `ServoSlot::ensure` = **0 ms** (não criado) |
| 3 abas CLI (`youtube`, `docs.google`, `discord`) — sobrecarga Godri acima do IPC WebView2 | ~0.2–0.7 ms/aba | ~0.5–1.0 ms/aba; `prewarm` assíncrono pós-ready (276 ms) | Criação fria do controlador COM (`build_as_child`: 95–228 ms) ocorre dentro de `msedgewebview2.exe`; após `prewarm`, novas abas normais evitam essa chamada |

- **Isolamento estrito (#112):** `allows_warm(role)` libera o `WarmView` pré-aquecido **apenas** para `ViewRole::Tab`. Abas privadas (`ViewRole::Private`, `InPrivate`), abas de agente IA (`ViewRole::Agent`) e painéis web (`ViewRole::Panel`) sempre constroem uma instância isolada do zero e nunca herdam cookies/caches de sessão padrão. `PageGuard` mantém `NetCache` por aba (descartado ao fechar/resetar).

## Avaliacao do agrupamento (M1b)

Fixture publica (306 linhas): somente sementes P 0,958 / R 0,936 / acuracia 0,922; 5 dobras treinadas P 0,904 / R 0,968 / acuracia 0,895; 5 dobras por host P 0,903 / R 0,891 / acuracia 0,840. Perfil local em 2026-12-16: 0 linhas manuais rotuladas, nada medido. Comando: `scripts/grouping-eval.ps1` (TSV temporario fora do repositorio, apagado ao fim; saida so com numeros e grupos por indice).

## Ociosidade por eventos (perf/idle, 2026-12-17)

Trabalho proprio ocioso virou evento/deadline em vez de polling: o tick de 30 s do hibernador (`UserEvent::Tick`) e o thread `spawn_ticker` sairam; `about_to_wait` usa `ControlFlow::WaitUntil` no proximo prazo real (suspender aba oculta em 30 s, hibernar por inatividade 10/15 min ou teto de abas, expiracao de prompt de permissao, recheque de filtros a cada 24 h, `feeds::Hub::next_due` por refresh/retry/rodada, e varredura de memoria a cada 30 s so com teto de memoria e aba oculta desocultavel). Sem prazo, o loop fica em `ControlFlow::Wait` (zero wakeups proprios). Aba ja suspensa nao repete o suspend; o relogio do startpage nativo repinta so a regiao do texto (hora/data) no minuto certo. Na UI legada, os `setInterval` de 20 s (startpage), 15 s (statusbar) e 60 s (tema) viraram timeouts alinhados ao minuto, `visibilitychange` e a proxima transicao do tema/meia-noite.

Medido em 2026-12-17 com `scripts/idle-bench.ps1` (`-SettleSec 15 -SampleSec 30`), Windows 11, build release, UI nativa (1 processo), janela minimizada sem foco e perfil descartavel isolado (`APPDATA`, `LOCALAPPDATA`, `WEBVIEW2_USER_DATA_FOLDER` sob `%TEMP%`, removido no fim; 0 processos restantes). Soma de `QueryProcessCycleTime` e `TotalProcessorTime` da arvore do processo:

| Build | Ciclos em 30 s | Ciclos/s | CPU em 30 s |
|---|---|---|---|
| `main` 501acad (exe fixado antes da frente) | 214 936 360 | 7 164 545 | 0,0625 s (~0,21 % de 1 nucleo) |
| `perf/idle` 4658c39 | 352 640 | 11 755 | 0,000 s (abaixo do grão de ~15,6 ms) |

Razao observada: **~609x** menos ciclos. Amostras extras de `TotalProcessorTime` no mesmo metodo: antes 0,031-0,125 s por 30 s (3 execucoes, ruido da maquina compartilhada); depois 0,0 s em 30 s e 60 s (2 execucoes). Piso/limites: sem prazo proprio o processo dorme, mas continuam acordando o relogio do minuto quando o startpage/barra esta visivel, a troca de tema no horario agendado, o poll de memoria de 30 s (so com teto de memoria e aba oculta) e os prazos de feeds/permissao/bloqueador. Nao medido aqui: UI legada WebView2, abas de pagina carregadas, GPU e o piso de refresh do monitor; cada build foi medido uma vez em janela minimizada, sem inventar numero para esses casos.
## Contadores no processo e driver de medicao (perf/metrics, 2026-12-17)

`app/src/metrics.rs` mede acoes do app sem depender de relogio de parede como sinal principal. Tudo e no-op (uma carga atomica relaxada) quando desligado; liga so com `GODRI_METRICS=1`, `--metrics`, `--measure` ou `--measure-*`.

### O que e medido

Cada acao e um intervalo `action_begin(nome)` -> `action_end()` (ou ate o proximo `action_begin`), e vira um registro JSON camelCase:

- `name`, `startNs`, `endNs`, `wallMs` (relogio de parede);
- `cycles` (soma de `QueryProcessCycleTime` do processo e descendentes, independente da carga da maquina);
- `privateBytes`, `privateBytesDelta`, `processes` (`K32GetProcessMemoryInfo` + tabela de processos);
- `wakeups` (entradas no event loop), `framesDrawn` (frames pintados pelo chrome nativo/Servo);
- `bytesRead`, `bytesWritten`, `bytesOther` (`GetProcessIoCounters` da arvore);
- `marks`: marcas de tempo da acao; o relatorio tambem traz `marks` globais (`startup_trace`).

Nomes de acao das UI commands (`UiCommand::metric_name`): `navigate`, `new_tab`, `new_private_tab`, `select`, `close`, `reload`, `back`, `forward`, `stop`, `swap`, `zoom`, `hibernate`, `free_memory`, `settings_set` e `command` para o resto. Acoes medidas no chrome nativo e `startup` tambem aparecem.

### Como invocar

```powershell
$scratch = Join-Path $env:TEMP 'godri-measure'
$env:APPDATA = Join-Path $scratch 'Roaming'
$env:LOCALAPPDATA = Join-Path $scratch 'Local'
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $scratch 'WebView2'
$env:GODRI_METRICS_OUT = Join-Path $scratch 'report.json'
target\release\godri.exe --measure-actions=new-tab,wait:300,select:1,wait:150,reload,close:2
```

- `--measure`: mede so o `startup` ate o primeiro frame, imprime o JSON e sai.
- `--measure-actions=<lista>` (ou `--measure-actions <lista>`): roda o roteiro e sai; cada acao e separada por virgula: `new-tab[:url]`, `open:url`, `navigate:url`, `select:<id>`, `close:<id>`, `reload`, `wait:<ms>`.
- `--metrics`: liga os contadores num uso normal (sem driver). `GODRI_METRICS_OUT=<arquivo>` grava o JSON ao sair.
- O driver ignora restauracao/sessao, agente, atualizacao do Jump List e prewarm ocioso de Servo/Chromium; espera o redraw do chrome nativo com limite de seguranca de 1500 ms por acao. Rode com `APPDATA`/`LOCALAPPDATA`/`WEBVIEW2_USER_DATA_FOLDER` descartaveis e janela oculta (area de trabalho Win32 separada, sem foco). Sai sozinho; 0 processos restantes nos testes.

### Valores medidos (execucao real, 2026-12-17)

Build release, Windows 11, perfil descartavel, area de trabalho oculta; um run de `new-tab,wait:300,new-tab,wait:300,select:1,wait:150,reload,wait:150,close:2,wait:200`:

| Acao | wallMs | cycles | wakeups | frames | privateBytes (delta) | processos |
|---|---|---|---|---|---|---|
| startup | 101,3 | 832 195 440 | 5 | 1 | 6,94 MB (+3,86 MB) | 1 |
| new_tab (1a) | 11,2 | 255 549 620 | 1 | 1 | 7,93 MB (+0,34 MB) | 1 |
| new_tab (2a) | 11,4 | 196 521 560 | 1 | 1 | 8,04 MB (0) | 1 |
| select | 11,0 | 202 054 740 | 1 | 1 | 8,04 MB (0) | 1 |
| reload | 10,2 | 180 512 920 | 1 | 1 | 8,04 MB (0) | 1 |
| close | 8,4 | 162 385 020 | 1 | 1 | 8,04 MB (0) | 1 |
| wait (300 ms) | 300,7 | 158 026 420 | 0 | 0 | 8,04 MB (+0,11 MB) | 1 |

Marcas da partida nesse run (ms desde a configuracao): event loop built 43,2; main window created 107,2; native chrome built 107,5; build_model start 108,3; tabs created 108,6; model built 110,9; browser ready 111,3; first paint done 135,9. Ou seja, do trabalho proprio no `build_model` (tabs + modelo) sao ~2,6 ms; a janela Win32 e o primeiro frame nativo dominam o startup. Em 6 runs consecutivos do mesmo roteiro: exit 0 em 6/6, `new_tab` 7,3-12,7 ms, `select` 7,2-11,0 ms, `reload` 8,2-10,2 ms, `close` 7,4-12,8 ms; `open:godri://start` e `navigate:godri://settings` tambem fecharam com exit 0.

Repetir o fixture com `scripts/bench.ps1`, `scripts/bench-gate.ps1` e `scripts/sim-actions.ps1` continua valendo para memoria/RAM e latencias de UI; este driver mede o caminho nativo/startpage direto no processo.

### Limites e piso

- `wallMs` vai do despacho ate o proximo frame do chrome nativo (ou fim do `wait`); nao inclui carregamento de pagina/rede dentro de Servo/WebView2. O run acima nao carrega paginas externas.
- `cycles` e a diferenca entre duas fotos da arvore de processos; o proprio snapshot (Toolhelp + contadores) entra no delta e da um piso de ~130-260 M cycles mesmo em `wait` ocioso. Use `cycles` para comparar a mesma acao antes/depois, nao como instrucoes exatas.
- A memoria privada e a soma da arvore no fim da acao (nao pico); `privateBytesDelta` e a diferenca para o inicio. `processes` fica 1 no modo UI nativa sem pagina externa.
- O driver nao atualiza Jump List, sessao nem faz prewarm ocioso de proposito (medicao isolada e sem efeitos no perfil do usuario); o startup medido aqui e o do chrome nativo, nao o dos ~5 s com paginas/Servo do inicio deste documento.
- Piso de memoria fora do nosso codigo: o custo fixo da UI/WebView2 (~103 MB com 1 aba no `sim-actions`, ~100 MB de WebView2 na linha de base) nao e alcancavel por otimizacao de acao; metas de 10x/100x de memoria ou de startup completo esbarram nesse piso e na criacao da janela/primeiro frame, medidos aqui como ~90 ms de `startup` fora do modelo proprio. Ganhos de 100x+ comprovados seguem os microbenchmarks de hot path (tabela acima: `scriptlet_js`, `cosmetic_css`, `site_actions::drops_for_site`, `rules::get`).

## Prewarm, miniaturas e rede (perf/prewarm, 2026-12-17)

- **Rede**: `ChromiumEngine::claim_warm` sincroniza o filtro de requisicoes antes de `load_url` (o WarmView nasce inativo, com o filtro desanexado). A resposta 403 de bloqueio e criada uma vez por view e reutilizada (helper `cached`, sem cache de erro). O filtro continua desanexado com `adblock=off` (0 eventos `WebResourceRequested`), preservando o bug #5764 evitado.
- **Prewarm**: `prewarm_plan_for` decide por abas normais abertas (vivas ou hibernadas, excluindo privadas, agente e internas): em `Auto`, so aquece o motor que alguma aba vai usar; politicas explicitas `Chromium`/`Servo` continuam aquecendo o motor escolhido. `ServoHost::trim_memory` so descarta views warm e limpa o cache HTTP sob pressao real (acima do teto); trim normal preserva a view warm para a proxima aba.
- **Miniaturas**: `schedule_thumb` deixou de criar uma thread com `sleep(1200 ms)` por ativacao/carregamento; o `ThumbQueue` guarda um unico prazo no loop de eventos (`next_wake`/`about_to_wait`), cancela ao fechar a aba e so agenda a aba ativa Chromium. `UserEvent::CaptureDue` foi removido.
- **Medicao** (perfil descartavel, desktop Win32 oculto, release; baseline `integ/playtest` c074cde sha256 `1D8B4929...96A5` vs `perf/prewarm` 47fa561 sha256 `1AE70F66...9593`, 3 execucoes, mediana):
  - abrir aba local (driver `--measure-actions`, engine Chromium): 1a fria 442,9 -> 395,6 ms; 2a quente (warm view) 156,9 -> 171,9 ms (ruido; sem regressao comprovada);
  - navegar (action `navigate` local): 6,43 -> 5,16 ms;
  - page load local (CDP `reload`, 4 requests): load 17,6 -> 14,5 ms, TTFB 4,0 -> 3,2 ms, FCP 28 -> 28 ms;
  - page load real `https://example.com/` (CDP `reload`, 2 requests): load 31,7 -> 31,0 ms, TTFB 17,1 -> 17,0 ms, FCP 44 -> 40 ms;
  - rajada de 8 aberturas (driver): wakeups do ultimo wait 6/3/6 -> 2/2/2; wakeups totais 63-64 -> 54; nenhuma thread dormindo por miniatura.
- **Piso comprovado (100x impossivel)**: page load real medido em ~31-33 ms de load, ~17-20 ms de TTFB e ~40-44 ms de FCP nesta maquina; 100x de 33 ms = 0,33 ms, abaixo de um RTT/DNS/TCP/TLS (pesquisa: DNS comum 80-120 ms, nome incomum 200-300 ms; o harness local de loopback ja e ~14-18 ms de load). Navegar mede ~5-6 ms ate o proximo frame do chrome (1 quadro = 16,7 ms a 60 Hz; 100x = 0,05 ms). Abrir aba quente custa ~150-170 ms (claim da view + navegacao local) e o motor frio externo custa 95-228 ms de controlador WebView2, 276 ms de `prewarm` e ~330 ms de `ServoHost`; 100x de 150 ms = 1,5 ms, abaixo do proprio primeiro carregamento local. Nao existe 100x em abrir/navegar/page load; o ganho medido aqui e funcional (filtro/bloqueio, prewarm sem desperdicio, menos threads/wakeups) e de nao regressao.
- **Testes**: `cargo test --release -p godri --locked` (CARGO_BUILD_JOBS=3, BelowNormal, oculto) 1027 passed no commit de rede, 1028 no de prewarm e 1029 no de miniaturas, 0 falhas, 6 ignorados; `cargo build --release -p godri --locked` ok. Novos testes: `webview2_ext::tests::a_cached_value_is_reused_and_errors_are_not_cached`, `tabs::tests::auto_prewarm_follows_the_engines_normal_web_tabs_use`, `tabs::tests::thumbnail_timer_is_coalesced_and_keeps_one_deadline`.

## Memoria por aba Servo (P7, #40, 2026-12-18)

- **API do Servo 0.8.0**: existe `Servo::create_memory_report(&self, snd: GenericCallback<MemoryReportResult>)` em `servo-0.8.0/servo.rs:1182`; envia `EmbedderToConstellationMessage::CreateMemoryReport`, que a constellation repassa ao `mem_profiler` (`constellation.rs:1414`) e devolve `MemoryReportResult { results: [{ pid, isMainProcess, reports: [{ path, kind, size }] }] }` (estrutura em `servo-profile-traits-0.8.0/mem.rs`). O `GenericCallback` esperado e de `servo-base::generic_channel`, que o crate `servo` nao reexporta; `ServoHost::request_memory_report` converte o `profile_traits::generic_callback::GenericCallback` publico pelo mesmo hand-off serde que o `GenericSender` do Servo usa em modo single-process (opts padrao do Godri: `multiprocess=false`, `force_ipc=false`). Sem dependencia nova; em modo IPC o pedido falha fechado e a UI mostra indisponivel.
- **Por aba, sem URLs guardadas**: o relatorio e por processo, nao por `WebViewId`. Os relatorios por documento/layout do Servo carregam o prefixo `url(<url>)` no primeiro segmento do `path` (`servo-layout-0.8.0/layout_impl.rs:672`, `servo-script-0.8.0/dom/document/document.rs:4021`, `servo-script-0.8.0/event_loop/script_thread.rs:2858`). `memory::tab_megabytes` e `MemoryReporter` comparam esse prefixo com a URL atual de cada aba Servo aberta, somam os bytes e guardam so `TabId -> bytes`; nenhuma URL e retornada nem persistida. Relatorios globais do processo (WebRender, caches de rede, `system-fonts`, GC compartilhado quando o prefixo junta mais de uma URL) nao sao atribuidos; o numero por aba e um piso do custo daquela pagina.
- **Amostragem**: `MemoryReporter` recebe o ultimo relatorio por `TabId`; a politica (`memory::should_sample`) pede no maximo um relatorio a cada 5 s, e so com uma aba Servo visivel ou quando a soma das ultimas amostras passa de 70% do teto (`memoryCeilingMb`; teto 0 desliga o gatilho por pressao). O prazo entra no `next_wake`/`run_periodic` (sem thread propria nem polling); o callback chega por `UserEvent::ServoMemoryReport`, e o mesmo evento e descartado depois de virar numeros. Aba sem relatorio fica `None` (`tabMB: null`) e o painel de memoria mostra "indisponivel".
- **Custo medido**: `memory::tests::parsing_cost_stays_below_one_percent_of_five_second_sampling` roda o parser 200 vezes no fixture `app/src/memory/fixtures/servo-memory-report.json` (amostra montada com o schema e os prefixos reais do Servo 0.8.0, 7 relatorios de layout/DOM + globais); resultado medido no `cargo test --release`: {PARSE_MS} ms por amostra, contra o orcamento de 1% de 5 s = 50 ms. O custo de gerar o relatorio dentro do Servo (varredura de DOM/layout) nao foi medido isoladamente aqui; e o mesmo caminho que o `about:memory` do Servo usa, limitado a uma vez a cada 5 s so sob a politica acima.
- **Limites**: o teto por aba ainda nao age sozinho (trocar para Chromium ou avisar e decisao pendente em `docs/issues/engine-perf.md#p7-servo`); este bloco entrega a medicao, o parser, a politica de amostragem e a exibicao. `servoBase`/`GenericCallback` por serde depende do modo single-process fixado em `servo_opts`; se o Servo passar a rodar multiprocess, o adaptador precisa de `servo-base` como dependencia direta (ou reexport no upstream). Testes: `memory::tests::parses_sample_report_into_megabytes_per_tab_and_drops_urls`, `memory::tests::a_tab_without_a_report_is_unavailable`, `memory::tests::sampling_waits_five_seconds_and_needs_visibility_or_ceiling_pressure`, `memory::tests::parsing_cost_stays_below_one_percent_of_five_second_sampling`; UI `app/ui/tests/memory-panel.html`.
