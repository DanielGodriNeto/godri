# Overnight: plano e diário

> **Nota (2026-12-11):** o projeto se chama **Godri**. "Tandem" foi um erro de nome. Os registros abaixo são históricos e mantêm o nome antigo; o que vale hoje está em `HANDOFF-godri.md`.

Ordem combinada com o dono (2026-12-09). Cada fase só começa quando a anterior não tem mais o que melhorar.

1. **Aparência igual ao Vivaldi.** Ícones próprios em SVG (desenho nosso, no estilo do Vivaldi; nunca copiar os arquivos dele), menus, abas (Parte 4A), restos da Parte 3 (segurança).
2. **Performance.** Medir memória, CPU e tempo de abertura contra Vivaldi, Chrome, Edge e Firefox. Mandar para o Servo os sites que ele aguenta.
3. **Configurável + IA.** Propor melhorias, mais opções, modelo local: agrupar abas e hibernar.
4. **Compatibilidade do Servo** com sites famosos (YouTube, WhatsApp, GitHub).
   Aviso: hoje o Servo não roda YouTube nem WhatsApp Web direito. A meta realista é medir, corrigir o que der e manter o Chromium como reserva automática.

## Diário
- 2026-12-09: Partes 3 e 4B no main (439 testes). Começou a fase 1: agentes A (segurança da Parte 3), B (ícones SVG) e C (medição de performance, só leitura).
- 2026-12-09: Ícones (setas, imprimir, tamanho de texto) e segurança da Parte 3 (aviso do agente, limite de 200 MB ao extrair) no main. 442 testes. Rodando: Parte 4A (abas) e medição de performance.
- 2026-12-09: Parte 4A no main (abas limpas, pilha numa aba, aviso discreto de grupo, ícones 20px traço 1.3). Próximo: menus, painel lateral e configurações iguais ao Vivaldi.
- 2026-12-09: Medição no main (docs/PERFORMANCE.md). 5 abas: Tandem 424-553 MB, Chrome 400, Vivaldi 604. Abertura do Tandem ~5 s contra 0,6 s: prioridade 1. Servo gasta mais que o Chromium em site de notícia.
- 2026-12-09: Menus, trilho, configurações, página inicial e barra de status medidos do Vivaldi e no main (27 testes de UI ok). Falta conferir no app real.
- 2026-12-09: BLOQUEIO. O toolchain Rust sumiu e a reinstalação falha com 'Access is denied' ao gravar rustc.exe. Provável causa: Avast (também apagou cópias do tandem.exe). O dono precisa pôr exceção no Avast para ~/.rustup, ~/.cargo e a pasta do projeto, e rodar 'rustup toolchain install stable'. Enquanto isso: só trabalho de UI (JS/CSS). Medida de abertura: ~770 ms dentro do processo; ~4,8 s antes do main(), provavelmente o antivírus examinando o exe de 116 MB.
- 2026-12-09 (noite): toolchain Rust conferido de novo. `rustc --version` sai com código 1: `error: missing manifest in toolchain 'stable-x86_64-pc-windows-msvc'`. `cargo --version` responde (1.100.1), mas só `cargo` e `rust-std` estão instalados; o `rustc.exe` baixado ficou preso em `~/.rustup/tmp`. Sem teste de build, sem abertura rápida, sem hibernação, sem bench: não há números novos. Nada foi tentado contra o antivírus.

### O que o dono precisa fazer no Avast
1. Menu > Configurações > Geral > Exceções: `%USERPROFILE%\.rustup\*`, `%USERPROFILE%\.cargo\*` e a pasta do projeto.
2. Desligar o CyberCapture (Proteção > Módulos principais > Módulo de arquivos) e o Modo reforçado durante a instalação.
3. Ver a Quarentena e restaurar `rustc.exe` ou `tandem.exe`, se estiverem lá.
4. Rodar `rustup toolchain uninstall stable; rustup toolchain install stable` e conferir `rustc --version`. Só então religar o CyberCapture.

A causa ser o CyberCapture é suspeita, não está provada: os logs lidos não mostram o bloqueio.

### Parte 7: pendentes (todos os 23), arquivos e paralelismo
Arquivos em `app/src/` salvo indicação; `settings.js` fica em `app/ui/js/`.

| Item | Arquivos |
|---|---|
| P1 causa dos 4,8 s | nenhum (rastro), docs/PERFORMANCE.md |
| P2 perfil release | Cargo.toml |
| M1 fixture | grouping.rs, grouping/fixtures/ |
| M2 hibernação por uso | hibernate.rs, tabs.rs, memory.rs, settings.rs, webview2_ext.rs, settings.js |
| P4.1 matriz | scripts/compat.ps1, scripts/ui-drive.mjs, docs/COMPAT-SERVO.md |
| P4.2 queda automática | router.rs, rules.rs, tabs.rs, servo_engine.rs, commands.rs |
| S2 privacidade | webview2_ext.rs, site_prefs.rs, servo_engine.rs, settings.js |
| S1 abas | tabs.rs, settings.rs, settings.js, tabs.js |
| P3 build sem Servo | Cargo.toml, servo_engine.rs, tabs.rs, factory.rs |
| P4 cache do bloqueador | blocker.rs, filter_lists.rs |
| P5 sessão preguiçosa | restauração de sessão, tabs.rs |
| M1b melhorias | grouping.rs, tabs.rs |
| M3 explicar grupo | grouping.rs, state.rs, tabs.js |
| S3 páginas web | site_prefs.rs, webview2_ext.rs, servo_engine.rs, settings.js |
| S5 Desempenho | settings.js, settings.rs, hibernate.rs, memory.rs |
| S4 downloads | downloads.rs, folder_picker.rs, settings.rs, settings.js |
| P6 memória baixa | webview2_ext.rs, tabs.rs |
| P7 teto Servo | memory.rs, tabs.rs, rules.rs |
| P8 portão de bench | scripts/ (script curto), bench-baseline.json |
| S6 rede | webview2_ext.rs, servo_engine.rs, winhttp.rs, settings.js |
| S7 gestos e atalhos | gesture.rs, shortcut_keys.rs, settings.js |
| S8 acabamentos | settings.rs, settings.js |
| P4.3 CHROMIUM_HOSTS | router.rs |

Podem rodar em paralelo (trilhas sem arquivo em comum):
- A: P1 > P2 > P8 (medição; Cargo.toml e scripts).
- B: M1 (depois M1b e M3, que esperam a trilha de `tabs.rs`).
- C: P4.1 (depois P4.2 e P4.3).
- D: P4 (cache do bloqueador).

Em série, por disputarem `tabs.rs`, `settings.js` ou `webview2_ext.rs`: M2, P4.2, S2, S1, P3, P5, M1b, M3, S3, S5, S4, P6, P7, S6, S7, S8.

### 2026-12-10: abertura rápida e hibernação (retomada)
- Estado ao retomar: árvore limpa, 3 commits locais sem push (hibernação e rastro de abertura), nenhum processo vivo. `rustc 1.100.1` responde; build e testes rodam (o Avast não bloqueou desta vez).
- Testes: 442 passam, 0 falham, 1 ignorado.
- Abertura (TANDEM_TRACE_STARTUP, 6 execuções, perfil temporário): primeira janela em 166-183 ms; app pronto em 849-953 ms (1258 ms na primeira execução fria). Os ~4,8 s antes do main() sumiram; eram o antivírus examinando o exe recém-gerado (não reproduzidos agora). Gasto interno: WebView2 da UI 420-550 ms, host do Servo 330-550 ms. Meta de 1,5 s atingida sem mudar código. Criar o host do Servo sob demanda cortaria ~330 ms, mas exige `ActiveEventLoop` fora dos eventos; ficou como item da Parte 7 (P3). Não foi mexido no perfil release (LTO exige rebuild de horas do Servo; sem ganho provado).
- Hibernação: páginas Chromium escondidas há 1 min (e sem som) recebem TrySuspend; reabrir a aba ou `eval` chama Resume; descarga total cai de 15 para 10 min. Medido: memória privada de 3 abas (2 escondidas) 482 MB aos 25 s e 338 MB aos 195 s (-30%), CPU ociosa 1,6%. Não é um A/B com a função desligada.
- Revisão cruzada (verify.ps1) apontou: o tempo ocioso só era carimbado a cada 30 s, então uma aba podia suspender com ~31 s escondida, e abas lado a lado ficavam com carimbo velho. Corrigido: `touch_shown` carimba as abas na tela em `activate`, `untile` e no tick.
- Limite conhecido: suspender vale mesmo com a hibernação do usuário em 0 (nunca); abas fixadas não são suspensas.

### 2026-12-10: M1 avaliação do agrupamento (entregue)
- Fixture pública e inventada de 158 abas rotuladas em `app/src/grouping/fixtures/tabs.tsv`; módulo de teste `eval` em `grouping.rs` (precisão, recall e cobertura por grupo, lista de confusões, portões). Nenhum código de produção alterado; a ordem é determinística (BTreeMap).
- Números: só sementes P 0,925 / R 0,902; treinado (5 dobras) P 0,855 / R 0,922. Portões logo abaixo disso (sementes 0,90/0,85; treinado 0,82/0,88). Meta de 0,90 de precisão após treino ainda não atingida: abas "-" sem rótulo são absorvidas pelos grupos treinados.
- Testes: 445 passam, 0 falham, 1 ignorado.
- Fica para o M1b: ampliar a fixture para 300 linhas, varrer `MIN_PROBABILITY` e avaliar o `groups.json`.

### 2026-12-10: P4 cache do bloqueador (entregue)
- Tempos: compilar as regras leva 135 ms; carregar do cache leva 6,7 ms. O arquivo do cache tem 8 MB.
- Revisão: adicionado limite de 128 MiB. Um cache maior é recusado e apagado sem ser lido.
- Risco aceito: o adblock 0.13.6 não verifica o flatbuffer. Quem escreve em %APPDATA% pode injetar regras.
- verify.ps1 sem veredito (exit 2, o Antigravity sem permissão de leitura). Substituído por uma revisão Claude.
- Não feito: medir a partida completa do app; refazer o cache em background quando só os scriptlets mudam.

### 2026-12-10: trilha de medição P1, P2, P8 (entregue)
- P1: os ~4,8 s de partida não se reproduzem. O primeiro início de um exe recém-gerado leva 442 ms. Suspeita de antivírus, não provada.
- P2: strip ganha só 42 KB e não foi adotado. LTO e codegen-units não foram medidos, porque recompilam o Servo por horas.
- P8: o bench-gate tem a linha de base e as correções da revisão (exit 2 e limpeza).
- O bench-gate depende de `~/.claude/scripts/stealth-run.ps1`, que fica fora do repo.
- O verify.ps1 falhou duas vezes com exit 2 por erro de aspas no agy. A revisão Claude cobriu.

### 2026-12-10: P4.1 matriz de compatibilidade Servo (entregue)
- YouTube e WhatsApp Web estão vermelhos no Servo. GitHub está amarelo em todas as páginas.
- A nota automática por pixel é pouco confiável: o WhatsApp saiu verde por engano. A coluna "Final" foi corrigida à mão.
- Cada página foi medida uma vez. Detalhes em `docs/COMPAT-SERVO.md`.
- O compat.ps1 também depende de `~/.claude/scripts/stealth-run.ps1`, fora do repo.

### 2026-12-10: M2 (S) e P4.2 (entregue)
- M2: `memoryCeilingMb` (padrão 2048, 0 desliga), `hibernate::plan` (descarga por tempo e por pressão de memória, uma aba por tick), proteção de abas com som e durante downloads, e sinal de formulário sujo por script de página com nonce próprio e `Engine::form_dirty`.
- P4.2: sonda pós-carga do Servo. Cai para o Chromium se a página abre em branco, recusa o navegador (só em páginas curtas) ou precisa de MediaSource.
- Revisão: o script injetado guarda a própria referência de `window.ipc.postMessage` (a página não lê o nonce trocando a função); frases de recusa só valem em página curta, para um artigo não cair para o Chromium.
- Pulado: a camada de probabilidade por host do M2, que guarda histórico por site (dado pessoal), à espera de decisão do dono; os sinais de console e de "sem desenho" do P4.2; o campo do teto na UI.
- Incidente: num teste manual anterior o `session.json` real em %APPDATA% foi reescrito. Nenhum código commitado nesta série lê ou grava o APPDATA real; os testes novos são puros. Abrir o app só com APPDATA isolado.
- Limite conhecido: `memory::app_megabytes` mede só o processo do Tandem, não os processos do WebView2, então o teto vale mais para abas Servo.
- Testes: 475 passam, 0 falham, 2 ignorados.

### 2026-12-10: série 2, "Só HTTPS" e política de abas (entregue)
- Entrou: modo "Só HTTPS" opt-in (`httpsOnly`, padrão desligado) nas abas Chromium. Promove `http://` para `https://` uma vez por endereço. Deixa como está localhost, IP privado, nomes de rede interna e endereço com porta explícita. Abas da IA e painéis ficam fora.
- Entrou: `newTabAt`, `closeTabTo`, `tabCycle`, o módulo `tab_policy.rs` e o carimbo `used_at` nas abas. Todos com padrão que mantém o comportamento antigo; um `settings.json` antigo continua valendo.
- Revisão: um redirecionamento do site de `https://` de volta para `http://` passava sem aviso (downgrade silencioso e possível laço). Agora é bloqueado por 10 s, com aviso; digitar o endereço de novo depois abre como http. Testes novos cobrem IP decimal, `localhost.`, IPv6 mapeado e o bloqueio.
- Pulado, espera decisão do dono: limpar dados ao fechar e permissões por site.
- Pulado: aviso de página insegura, abrir link em segundo plano e dica com miniatura.
- Decisão do dono (2026-12-10): o M2 pode guardar o histórico de uso por site, localmente.
- Testes: 491 passam, 0 falham, 2 ignorados. Nada foi testado no app real; só testes unitários.

### 2026-12-10: M2 histórico de reuso por site (entregue)
- Entrou: `memory::tree_megabytes` (soma o WebView2 via Toolhelp), `app/src/reuse.rs` (chance de reuso por eTLD+1, dois contadores e o dia, em `site-reuse.json` no perfil) e o uso dela em `hibernate::plan`. `HistoryClear` apaga o arquivo e as cópias `.corrupt`/`.tmp`; apagar uma entrada do histórico esquece o site inteiro.
- Limites: salva a cada 30 s (tick) e não ao sair; registra só em `select` de aba; sem UI; 500 sites, 256 KB; abas de agente não gravam.
- O teto de 2048 MB agora inclui os processos do WebView2, então dispara antes do que dispararia.
- O app não foi testado de verdade (só `cargo test`, 514 testes).
### 2026-12-10: P3 host do Servo sob demanda (entrou)
- Entrou: o `ServoHost` nasce na primeira aba Servo (`event_scope.rs` guarda o `ActiveEventLoop` só durante cada callback do winit). Fora de callback a aba abre no Chromium. P5 (restauração preguiçosa) já existia.
- Ganho medido: cerca de 10 ms, contra os cerca de 330 ms esperados. A causa não foi investigada.
- Revisão do `unsafe`: o ponteiro é thread_local, o guard restaura o valor anterior (aninhamento) e limpa também em pânico; sem problema médio ou maior. Os caminhos que assumiam o host agora tratam `None`.
- Teste real (APPDATA e LOCALAPPDATA isolados, área de trabalho oculta): com o Chromium como primeira aba, o host não nasce na partida; uma aba Servo criada depois o cria e a página carrega (a requisição chegou ao servidor local); segunda e terceira aba Servo abrem; `window_close` sai sem crash. Com a primeira aba Servo, também sai limpo. O snapshot do framebuffer não foi gerado na área oculta.
- Testes: 515 passam, 0 falham, 2 ignorados.
- Espera decisão do dono: build leve por feature do Cargo.
### 2026-12-10: M1b parcial (afinação do agrupamento) e M3 (explicação da sugestão)
- M1b: fixture de 306 linhas sem URLs repetidas, varredura (`grouping_sweep`, ignorado por padrão), `MIN_PROBABILITY` 0,6 → 0,8 e `USER_WEIGHT` 3×seed → 1×seed. Antes (fixture nova, constantes antigas): treino P 0,881 / R 0,980. Depois: só seeds P 0,958 / R 0,936; treino em 5 dobras P 0,904 / R 0,968. Nos 150 exemplos antigos o treino dava P 0,855 / R 0,922.
- Margem fina: o portão de precisão treinada é 0,90 e o valor medido é 0,904. O teste é determinístico (BTreeMap, sem aleatoriedade, dobras por índice), então não oscila; mas qualquer linha nova na fixture ou mudança de token pode derrubá-lo. Mudou o número, reveja a fixture e a varredura antes de mexer no portão.
- M3: `GroupModel::why`, menu "Sugerido por: …" e "Desfazer sugestão" (chama `set_group` nulo, que desaprende o grupo automático). O texto vira nó de texto e as palavras são só alfanuméricas, sem risco de XSS (teste fixa isso).
- Migração: `groups.json` salvo com o peso antigo (60) deixaria os grupos treinados absorvendo abas e o "Desfazer" não zeraria o aprendizado. O arquivo ganhou `version`; ao carregar um arquivo sem versão, a parte do usuário de cada contagem é dividida por 3 (a parte das seeds fica). Há teste. Aproximação: tokens que o usuário já desaprendeu em parte ficam um pouco imprecisos.
- Correção de teste: `tabstyle.html` falhava de forma intermitente (1 em 7) porque mensagens `overlay` entravam no meio dos `set_group`; o teste agora filtra.
- Espera decisão do dono (restante do M1b): peso por host, sinal de aceite (aceitar sugestão conta como acerto?), decaimento do que foi aprendido, co-abertura de abas e como avaliar um `groups.json` real (o que existe é só a fixture sintética).
- Testes: 520 passam, 0 falham, 3 ignorados. Páginas de UI headless (tabstyle, suggest, smoke) passam. O app não foi aberto.
### 2026-12-10: S2 privacidade (limpar ao fechar e permissões por site) entrou no main
- Entrou: "Limpar ao fechar" (opt-in, desligado por padrão; `ClearBrowsingData` com espera de 6 s na saída, marcador `pending-clear.json` e limpeza antes de restaurar as abas na próxima partida; não roda com outra instância no perfil) e permissões por site (`PermissionRequested`, barra Permitir/Bloquear/Lembrar, `permissions.json` por origem com escrita atômica, seção para revogar). Abas da IA sempre negam; sem resposta em 45 s, nega.
- Revisão: nenhum problema médio ou maior achado, nada corrigido. O merge teve um conflito em `main.rs` (o P3 tirou o `event_loop` do `build_model`); resolvido mantendo os dois lados.
- Teste real do prompt (app com APPDATA e WEBVIEW2_USER_DATA_FOLDER isolados, área de trabalho oculta, página local pedindo geolocalização, `ui-drive`): a barra aparece com a origem certa; Bloquear nega (erro 1) e não grava; Lembrar+Bloquear grava `permissions.json` e o reload nega sem perguntar; `localhost:8765` pergunta separado de `127.0.0.1:8765`. Limpar ao fechar com cookies, dados de sites e permissões: a saída levou 0,3 s, cookie, localStorage e `permissions.json` sumiram e a barra voltou a perguntar. Não testado: o caminho de timeout (marcador) e a segunda instância (só testes unitários).
- Testes: 549 passam, 0 falham, 3 ignorados.
- Riscos: "dados de sites" também zera o localStorage da UI do Tandem, porque o WebView2 não limpa por origem; o bombeamento de mensagens Win32 dentro do winit só foi testado no smoke; o Servo não guarda nada em disco, então não há o que limpar nele. Tipos de permissão fora da lista (MIDI, sensores) seguem o padrão do WebView2, não o do Godri.

### 2026-12-10: S3 (zoom padrão) e S5 (Desempenho e "Liberar memória") entraram no main
- Entrou: S3, zoom padrão para sites novos (`defaultZoom`, aplicado por `set_default_zoom` em `site_prefs`). S5, categoria "Desempenho" nas configurações (teto de memória `memoryCeilingMb`) e a ação "Liberar memória" com proteções.
- Pulado: fonte mínima (o WebView2 não tem API para isso) e "imagens por padrão" (muda o formato dos dados salvos; decisão do dono).
- Merge: conflitos em `app/src/main.rs` (criação de `permissions` do S2 e `set_default_zoom`) e `app/ui/js/state.js` (lista de `DEFAULT_SETTINGS`); mantidos os dois lados.
- Testes: 552 passam, 0 falham, 3 ignorados. Páginas de UI headless perfsettings, vivsettings, smoke, statusbar e app passam. O app não foi aberto.
- Risco: abas já abertas só pegam o novo zoom padrão na próxima navegação.

### 2026-12-10: fix/clear-on-close (corrida na saída e limpeza incompleta) entrou no main
- Corrida: a saída agora salva a sessão (só sem histórico), grava o marcador, esconde a janela, fecha todas as views (abas, painéis, abas da IA; `Engine::destroy` fecha o controller do WebView2) e só então roda `ClearBrowsingData`. O marcador só some quando a limpeza termina; se uma view não fechar ou o motor estourar o tempo, ele fica e a próxima partida limpa antes de criar qualquer view. Depois que a limpeza começa, `user_event` e `window_event` são ignorados (nada regrava arquivos). Achado do verify: o clone `Rc` da view no handler de navegação impedia o fechamento; virou `Weak`.
- Histórico agora apaga também `session.json` (com `.tmp` e `.corrupt`) e `engine-rules.json`. Ficam: favoritos, notas, lista de leitura, sessões e layouts salvos, painéis, `site_prefs.json`, grupos de abas e `agent.log` (auditoria). A UI e `docs/IPC.md` dizem isso e que a sessão não volta.
- Testes: 559 passam, 0 falham, 3 ignorados (novos: arquivos apagados, ordem marcar, destruir, limpar, desmarcar). Smoke real com `APPDATA` e `WEBVIEW2_USER_DATA_FOLDER` temporários, sem janela visível: sem limpeza o cookie sobrevive ao reinício; com limpeza, cookie, localStorage, `session.json` e `engine-rules.json` somem e `agent.log` e `settings.json` ficam.
- Risco: a hibernação de abas também vazava a view pelo mesmo ciclo `Rc` (corrigido junto). Janelas fora de `Tabs` (extensões, DevTools soltos) não entram na destruição.

### 2026-12-10: S4 e P6 (p7/serie-6) e revisão do fix/clear-on-close entraram no main
- S4: ao baixar, o Godri pode perguntar onde salvar ("Salvar como") e mostrar o arquivo no Explorer ao terminar. As duas opções são opt-in, desligadas por padrão, com chaves nas configurações.
- P6: views do Chromium fora de vista ganham nível de memória baixo e voltam ao normal antes de aparecer. A/B com 3 abas e 2 escondidas: memória privada −4%, working set −9%.
- Revisão independente do fix/clear-on-close (autor tinha feito o próprio merge). Achados médios, corrigidos no main: (1) `agent.log` (e `agent.log.1`) guarda o host de cada ação da IA e sobrevivia ao "Histórico"; agora o histórico apaga os dois. (2) `erase_at` ignorava falha de remoção, então o marcador sumia mesmo com arquivo ainda no disco; agora o arquivo que não saiu mantém o marcador, na saída e na partida. Sem achado de deadlock (toda espera tem prazo: 6 s na saída, `settle` de 300 ms), de uso depois de destruir (a view é fechada, os eventos são ignorados e `Weak` evita o ciclo) nem de aba, painel ou aba da IA que sobreviva.
- Testes: 567 passam, 0 falham, 3 ignorados.
- Riscos: o diálogo real de "Salvar como" não foi exercitado (só testes e o código do seletor). DevTools aberto e janelas soltas não passam por `Tabs`: o popup padrão do WebView2 (`NewWindowRequested` sem tratamento) e extensões podem sobreviver ao fechamento das views e ao `ClearBrowsingData`, que vale para o perfil todo; não testado. Se o marcador não puder ser gravado (disco cheio), a limpeza segue sem rede de segurança.

### 2026-12-10: S6 (rede e proxy) entrou no main; P7, DoH e SOCKS pulados
- Entrou: categoria "Rede" com modo Windows (padrão), nenhum ou manual (`host:port`, só HTTP, sem usuário nem senha). Vale para Chromium (argumento do WebView2), Servo, WinHTTP (sugestões, extensões) e `curl.exe` (listas de filtros). Endereço inválido cai para o modo Windows. Mudar exige reiniciar.
- Revisão: o endereço é lista fechada (host de letras, números, `.` e `-`, mais porta decimal), então espaço, `--`, aspas, `;`, vírgula, nova linha, unicode e `[::1]:8080` são recusados em teste e nenhum valor vira um segundo argumento. Achado médio, corrigido: as listas de filtros baixam com `curl.exe`, que segue só as variáveis de proxy; o modo "nenhum" vazava por elas e o manual era ignorado. Agora recebem `--noproxy *` ou `--proxy`. Teste real: com `https_proxy` apontando para uma porta morta o curl falha (000); com `--noproxy *` dá 200. A IA do Tandem não faz requisição de rede própria (é um pipe local).
- Limites: IPv6 não é aceito no proxy manual. Servo e proxy manual: o conector do Servo usa `CONNECT` para tudo e pede a porta 443 numa URL `http://` sem porta, então o manual só funciona para páginas https no Servo (limitação do Servo 0.8, não corrigida). O WebView2 continua pegando o proxy do sistema ao atualizar o próprio runtime.
- Pulado: P7, que precisa de relatório de memória por aba via `Servo::create_memory_report` e de uma decisão do dono (perguntar ou trocar sozinho; a troca perde o estado da aba). DoH, que só funciona por política no registro e é decisão do dono. SOCKS e proxy com autenticação, para não guardar senha.
- Testes: 575 passam, 0 falham, 3 ignorados. `omnibox::a_full_history_answers_in_under_10_ms` falha por tempo quando o PC está sob carga (compilação em paralelo) e passa isolado e com `--test-threads=2`.

### 2026-12-10: série 8 (S7, S8, P4.3) entrou no main
- Entrou: gestos do mouse remapeáveis (a página manda só os traços `L/R/U/D`, o Rust decide a ação pelo `gestureMap`; nome desconhecido volta ao padrão, `none` desliga; nova ação "recarregar"). Em Configurações: restaurar padrões por categoria (dois cliques, listas do usuário não são tocadas), exportar e importar configurações por texto e destaque das palavras achadas na busca (nós de DOM, nunca HTML). Cada host da lista Chromium agora tem uma razão, e os medidos citam a matriz `COMPAT-SERVO.md`.
- Importação: lista permitida com tipo por caminho. Busca, página inicial, HTTPS, bloqueador, limpar ao fechar, pasta de downloads, cidade, proxy e agente de IA nunca entram nem saem. JSON malformado, `__proto__`, tipos trocados e arrays gigantes não passam (só o que está na lista é copiado para um objeto novo).
- Revisão independente, achado médio corrigido: um atalho importado podia colidir com o padrão de uma ação cujo valor foi descartado (a ação voltava ao padrão e dois comandos dividiam a tecla), e a combinação aceitava texto livre sem limite. Agora cada atalho tem no máximo dois passos e 40 caracteres, e a unicidade é checada depois das quedas, com o primeiro valor vencendo. Teste cobre o caso. Um gesto da página não aciona nada privilegiado: o nonce vale, só traços LRUD de 1 a 4 chegam ao Rust, e a ação sai do mapa salvo.
- Teste instável `omnibox::a_full_history_answers_in_under_10_ms`: agora usa o melhor de 15 rodadas (< 10 ms) e a mediana com folga (< 40 ms), então a carga do PC não derruba o teste.
- Testes: 579 passam, 0 falham, 3 ignorados; cada commit de código da série passou isolado (gestos 569, roteador 571); testes de UI headless de configurações, gestos e página inicial passam. O merge teve conflito em `state.js` e `pages.css` (proxy da S6 contra gestos), resolvido mantendo os dois.

### 2026-12-11: BYOM (p8/byom, camada de provedor de IA) entrou no main
- Entrou: escolha do provedor (Ollama, LM Studio, OpenAI, Anthropic) em `settings.json` (`aiProvider`: tipo, endereço, modelo), chaves só no Gerenciador de Credenciais do Windows, uma chamada `ai_chat::complete` para os formatos OpenAI e Anthropic e os comandos IPC `ai_provider_set/clear` e `ai_key_set/clear`. A UI vê só `keyHints` ("••••1234"). Detalhes em `docs/AI-PROVIDER.md`.
- Revisão independente (lente de segurança e privacidade), sem achado médio ou maior. Conferido: a chave só existe em `Secret` (Debug oculto, sem Serialize), `UiCommand` não tem Debug e o corpo da mensagem da UI tem Debug oculto; `scrub` tira qualquer campo extra de `aiProvider` ao carregar e importar; erros trazem só código de status, nunca texto do servidor; prompt e resposta não vão para log. URL: userinfo, query, fragmento, esquema e IPv4 abreviado ou decimal são tratados pelo parser `url`; http só para IP loopback literal ou o nome `localhost`, que é resolvido uma vez e o connect vai para o IP; chave com http é erro (`KeyNeedsHttps`). Redirects e cookies ficam desligados no WinHTTP.
- Lacuna fechada: faltava teste de que o redirect não é seguido. Novo teste (`fix(ai)`) sobe dois servidores locais, o primeiro responde 302 para o segundo e o teste exige status 302 e nenhum contato com o destino.
- Superfície do `base_url`: só muda pelo IPC da UI própria (`ai_provider_set`, `settings_set`); páginas e o agente não têm caminho para ele e o agente não despacha `UiCommand`. Mesmo um `settings_set` com endereço inválido é descartado na leitura (`from_settings`).
- Testes: cada commit de código passou isolado (572, 582, 594, 603, 604, 611, 612); no main após o merge, 624 passam, 0 falham, 3 ignorados.
- Riscos: o IPC da UI não confere a origem da mensagem (`req.uri()`); hoje só a UI embutida tem `ipc`, então a defesa em profundidade fica como melhoria. `base_url` aparece como digitado, sem punycode (homógrafo só confunde quem digita). A chave não é zerada na memória ao descartar o comando. Chave em texto claro continua legível por outros processos do mesmo usuário, como qualquer item do Gerenciador de Credenciais.

### 2026-12-11: ai-guard (p8/ai-guard) e assistente de páginas (p8/assistant) entraram no main
- ai-guard: o texto de página que o agente lê volta dentro de um bloco marcado como dado não confiável (delimitador com id aleatório que a página não conhece; cópias do delimitador dentro do texto são reescritas). Título limpo de controle e de marcas de direção. O agente pergunta ao usuário, numa caixa nativa que a página não alcança, antes de clique que envia, compra ou sai do site, antes de sair do site da tarefa e antes de `eval` que lê cookies ou storage, envia formulário, abre janela ou manda rede. Páginas de injeção de teste (texto escondido, `alt`, "ignore as instruções") ficam como dado e os pedidos que elas tentam exigem o sim. Limites do guard de `eval` em `docs/AI-MODE.md`.
- Assistente: painel lateral que resume ou responde sobre 1 a 6 abas (`assistant_ask`, resposta em `onAssistant`). Páginas de aba do agente exigem consentimento. As citações só valem se apontam para uma passagem real e viram link só com http(s). Uma chamada de modelo por vez; aba que não responde não trava o painel.
- Fiação (commit `feat(assistant): use provider layer`): `assistant_model::ask_model` agora recebe o provedor de `settings.ai_provider()` (lido na thread principal, a chamada roda na thread de trabalho) e chama `ai_chat::complete` com mensagem de sistema e de usuário, 1024 tokens. Sem provedor continua "Nenhum modelo de IA está configurado". Erro do provedor vira só o código (por exemplo `Status(401)`), sem texto do servidor. O assistente já tinha cerca própria com nonce aleatório (`<<<DATA nonce>>>`, marcadores nas passagens quebrados) e regra de dado não confiável no sistema; ficou essa cerca em vez do delimitador do ai-guard, porque o texto é de outro formato (passagens numeradas). Testes novos: sem provedor nada é enviado, o prompt chega como duas mensagens intactas, erro do provedor mapeado.
- Merge: o ai-guard entrou sem conflito. O assistente teve um só conflito, na lista `mod` de `app/src/main.rs` (módulos `ai_*` do BYOM e `assistant*`); mantidos os dois lados. `docs/IPC.md` e `commands.rs` mesclaram sozinhos.
- Testes: 663 passam no merge, 665 depois da fiação, 0 falham, 3 ignorados; 35 páginas de UI headless passam. Varredura de segredos e dados pessoais no diff: nada. O app não foi aberto.
- Riscos: a resposta real de um provedor ao prompt do assistente não foi exercida (só testes com provedor falso). Um modelo local pequeno pode ignorar a regra de dado não confiável; a defesa depende também de o assistente não ter ferramenta nenhuma (só devolve texto). A mensagem de erro de provedor mostra o código técnico, não texto amigável.

### 2026-12-11: renomeação Tandem para Godri (chore/rename-godri) entrou no main
- Entrou: pacote `godri` e binário `godri.exe`; `window.godri`; páginas internas `godri://` (o `tandem://` antigo é reescrito na barra de endereço, nas sessões salvas e na restauração, e é recusado pelo guarda de links e pela checagem de URL do agente); variáveis `GODRI_*`; textos, scripts e docs. Detalhes e o que ficou com o nome antigo estão em `HANDOFF-godri.md`.
- Migração (testes escritos junto com o código, só em pastas temporárias): `%APPDATA%\Tandem` vira `Godri` por rename atômico; se falhar, copia, confere byte a byte e só então apaga; se as duas existem, vale a nova e a antiga fica intacta; falha parcial mantém a antiga e o app continua nela. O perfil `tandem.exe.WebView2` segue o mesmo caminho. Chaves de IA: `Tandem/ai/x` é lido, regravado como `Godri/ai/x`, conferido e só então apagado. Resultado em `migration.log`, sem caminhos.
- Decisões: a origem interna `tandem.localhost` e o prefixo `tandem.` do localStorage ficam (senão o usuário perde temas, fundo e layout); `%LOCALAPPDATA%\Tandem\extensions` não é movida (o WebView2 guarda o caminho das extensões).
- Revisão independente (contexto limpo): sem achado médio ou maior; risco baixo apontado (perfil do WebView2 criado vazio se o rename falhar) foi corrigido em `fix(data)`.
- Testes: 680 passam em cada ponto testado e no main; 0 falham, 3 ignorados; 0 páginas de UI headless falham. Varredura de segredos no diff: nada novo; um caminho pessoal que já estava no HANDOFF foi trocado por um marcador. O app não foi aberto.
- Riscos: a migração nunca rodou contra um perfil real (só testes com pastas temporárias); os chamadores externos do caminho local `Documents\Github\tandem` precisam ser atualizados quando a pasta for renomeada.

### 2026-12-11: fix/agent-eval-confirm (confirmação em todo eval do agente) entrou no main
- Problema (revisão de segurança anterior): a guarda de cookie e storage do `eval` só cobre código síncrono, então `setTimeout`, `Promise` e `await` escapavam; `dispatchEvent`, `location=` e handlers da página também.
- Correção, sem remendo por palavra-chave: todo `eval` pede o sim do usuário numa caixa nativa (padrão Não) que a página não alcança. A caixa mostra o host e o código exato, com controles, marcas de direção e caracteres invisíveis escritos, espaços repetidos reduzidos e, em script longo, começo e fim com o aviso do trecho omitido. Recusa devolve `denied_by_user`. O "sim por site" e a lista `agentEvalHosts` saíram (Rust, Configurações e estado da UI). As guardas antigas continuam como defesa extra.
- Revisão independente (contexto limpo, lente de segurança): nenhum achado médio. Três baixos corrigidos: caixas na fila depois de "Parar IA", página que muda de local enquanto a caixa está aberta (agora relê a página após o sim e devolve `page_changed`) e caracteres invisíveis fora da lista de escape.
- Testes: 686 passam no main, 0 falham, 3 ignorados; cada commit de código passou isolado; testes de UI de configurações passam. Varredura de segredos: nada. O app não foi aberto.
- Riscos: a renderização da MessageBox com ~1.200 caracteres não foi vista na tela. Um script aprovado continua com poder amplo sobre a página: a segurança agora depende de o usuário ler o código.

### 2026-12-11: Onda 2 de UI (feat/onda2-ui): calculadora, presets de layout e cadeias de comandos
- Conferido antes (CodeGraph e leitura): já existiam apelidos de busca ("g termo"), sugestões, pilhas de abas (em linha, dois níveis, sanfona), barra vertical, tiling de 2 a 4 abas, Ctrl+Tab por uso recente e paleta (abas, favoritos, histórico, configurações, ações). Não foram refeitos.
- Entrou: (1) calculadora na barra de endereço (`calc.js`, analisador próprio, sem eval; Enter copia o resultado e não navega); (2) presets de layout (`presets.js`: Clássico, Barra lateral, Compacto, Foco), em Configurações > Aparência e na paleta ("Layout: ..."); (3) cadeias de comandos (`chains.js`): lista de ações que roda em ordem pela paleta, criada em Configurações > Atalhos; até 20 cadeias de 10 passos; "limpar histórico" não entra; não entram na importação de configurações (fora da lista permitida).
- Revisão independente (contexto limpo, Sonnet): achado médio, o Enter da linha da calculadora ainda navegava em vez de copiar (o teste só checava a linha). Corrigido junto com o commit original, com teste de Enter. Baixos corrigidos: datas como 11/12/2024 não viram conta; `Object.hasOwn` nas tabelas de funções.
- Testes escritos antes do código: `calc.html`, `presets.html`, `chains.html`. Todas as páginas de UI headless passam; cada commit de código passou isolado nas páginas relevantes; Rust: 686 passam, 0 falham, 3 ignorados.
- Ficou para depois: barra vertical que expande ao passar o mouse (o ponteiro sobre a WebView nativa não avisa a UI que saiu; precisa de teste no app real), Follower Tab, tiling por arrastar e soltar e grade livre (`tabs.rs`, `tile.rs`), auto-ocultar a UI, editor de barras, gestos de trackpad, navegação espacial, instalar PWA. O app não foi aberto; nada aqui foi visto na tela real.

### 2026-12-12: Onda 3 (feat/onda3): leitor de feeds, tradução de páginas e ajustes da barra
- Conferido antes (CodeGraph e leitura): `ai_chat::complete` e o assistente já existiam; o atalho de resumo de várias abas não existia na paleta.
- Entrou: (1) leitor RSS/RDF/Atom: parser próprio (`feed_parse.rs`, sem DTD nem entidades externas, entrada de até 2 MiB, 60 itens, campos cortados em 64 KiB, tempo linear), assinatura pela página (`<link rel=alternate>`), busca só por https e nome público, painel com não lidos, atualização a cada 30 minutos, itens como texto; o cache sai com "limpar histórico" e as assinaturas ficam; (2) botão Traduzir (`translate.rs`): texto da página vai cercado como dado não confiável, em pedaços numerados, para o idioma do sistema; aba de agente ou privada só com consentimento; sem provedor, mensagem clara e nada enviado; resultado em diálogo de leitura, sem mexer no DOM; (3) paleta: "Resumir abas abertas"; (4) sobras da Onda 2: opção de esconder a barra de ferramentas (faixa fina que expande ao passar o mouse, focar ou abrir menu) e editor simples dos botões do campo de endereço (mostrar, esconder, reordenar).
- Revisão independente (contexto limpo, Sonnet, lente de segurança): um achado médio, SSRF por redirecionamento (o WinHTTP seguia redirecionamentos sem rechecar o destino). Corrigido em `fix(feeds)`: `http_get::get_no_redirect` não segue, e `feeds.rs` segue até 5 saltos e passa cada destino por `check_url` (https, nome público, sem IP nem rede local); teste novo. Sem achado em XXE, XSS nem envio ao modelo.
- Ficou de fora: o editor de barra não move os botões fora do campo de endereço (painel, voltar, avançar, recarregar); a faixa de esconder não foi vista no app real.

### 2026-12-12: feat/obscura (Obscura como auxiliar da pesquisa só leitura) entrou no main
- Entrou: módulo `app/src/obscura/`: fixação do binário por SHA-256 (`pin.rs`, `pin.json`, `scripts/obscura-pin.ps1`), auxiliar oculto só em loopback com perfil temporário e Job Object (`process.rs`), cliente MCP que só chama `browser_navigate` e `browser_markdown` (`mcp.rs`), interruptor de stealth com aviso versionado (`consent.rs`), limite por domínio e log de auditoria só com host e hora (`rate.rs`, `audit.rs`, apagado pelo "limpar histórico"), agente de pesquisa com as três ferramentas `search`/`fetch`/`read` (`research.rs`, `session.rs`) e o painel "Pesquisa" na interface.
- O Godri não baixa nada. O usuário baixa o zip 0.2.9 (hash do zip no `pin.json`), roda `scripts\obscura-pin.ps1 -Zip ...`, faz commit do `pin.json` e recompila. Até lá o painel mostra "não encontrado" ou "sem hashes" e nada roda. Passos completos em `docs/OBSCURA-STEALTH.md`.
- Testes: servidor MCP falso em loopback; o binário real nunca rodou. O app não foi aberto.
- Riscos: protocolo real do Obscura não exercido; defeito possível na versão fixada; redirecionamento para outro host não aparece no log.


### 2026-12-12: fix/issue-5-obscura-port-owner (corrida de porta do auxiliar do Obscura, issue 5)
- Problema: `free_loopback_port` solta a porta antes de o filho escutar; outro processo local podia ocupá-la e receber o token no primeiro pedido.
- Correção: `process::listener_pids` lê `GetExtendedTcpTable` (listeners IPv4 de loopback e 0.0.0.0) e `process::verify_owner` espera até o PID do filho ser o único dono da porta, sem enviar nenhum byte. `session::start_helper` chama a verificação antes de `HttpMcp::connect`; outro dono mata o filho (Drop), e `first_verified` repete com porta, token e perfil novos até 3 vezes, depois `StartError::PortTaken` com mensagem própria. A opção `--port 0` não foi usada (binário real ausente); a defesa do dono basta.
- Revisão independente (contexto limpo, Sonnet, lente de segurança): nenhum achado médio. Risco residual apontado: um processo do mesmo usuário pode fazer bind com SO_REUSEADDR depois da checagem.
- Testes escritos antes do código: parser da tabela, dono do próprio listener, porta ocupada pelo teste com filho `ping` (recusa e nenhuma conexão recebida), espera e fim se o filho morre, repetição de 3 tentativas. 788 passam no main, 0 falham, 3 ignorados; cada commit de código passou isolado. Varredura de segredos: nada. O app não foi aberto.
- Riscos: se o Obscura real reexecutar um processo filho que escuta, o PID não bate e a pesquisa recusa (falso positivo); o binário real não foi exercido.

### 2026-12-12: fix/issue-1-net-guard (issue 1)
- Entrou: `app/src/net_guard.rs` com `is_public_ip` (loopback, privado, link-local, ULA, site-local, CGNAT, 0/8, multicast, broadcast, documentação, 192.0.0/24, benchmarking, reservado, `::ffff:v4`, v4-traduzido, NAT64, 6to4, Teredo, `::/96`, `100::/64`), trait `Resolver` com `SystemResolver` (`ToSocketAddrs`, porta 443) e `resolve_public` (lista vazia, erro ou qualquer IP não público = recusa). `agent::rules::is_blocked_ip` delega a ele: uma fonte só.
- Revisão independente (contexto limpo, Sonnet, lente de segurança): nenhum achado médio. Dois baixos corrigidos (`::ffff:0:a.b.c.d` e `100::/64`), com teste.
- Testes escritos antes do código: tabela de recusados e aceitos, nome com IP misto, resolvedor que erra ou devolve lista vazia. 799 passam no main, 0 falham, 3 ignorados; os testes antigos de `agent::rules` não mudaram.
- Risco: o chamador impõe o tempo limite do resolvedor do sistema; a conferência sozinha não impede rebinding (issues 2 e 3).

### 2026-12-12: feat/issue-16-ai-friendly-errors (erros do provedor de IA em frases claras, issue 16)
- Problema: `ModelError::Failed` mostrava `Status(401)` cru na UI.
- Entrou: `AiError::user_message()` devolve `UserMessage { text, action }` com frase fixa em português (`&'static str`: nenhum trecho do corpo, do prompt ou da chave chega nela) e ação opcional `OpenSettings`. Novo `AiError::TooBig` (resposta grande demais deixou de virar `Network`). `ModelError::Provider(AiError)` substitui `Failed(String)`; `assistant::model_error_json` manda `{message, action}` ao painel e à tradução. O painel mostra o botão "Abrir configurações de IA" só para a ação `open_settings` (lista permitida). Tabela em `docs/AI-PROVIDER.md`.
- Revisão independente (contexto limpo, Sonnet, lente de segurança e UX): um achado médio, o botão abria a categoria "ia", que é a de agentes, sem campo de chave. Corrigido: o botão aponta para a categoria `modelo-ia`, criada na issue 15. Sem achado de vazamento nem XSS.
- Testes escritos antes do código: tabela de mensagens, mensagem sem corpo nem chave (servidor falso devolvendo 401 com a chave no corpo), mapeamento do transporte, JSON com e sem ação, `assistant.html` com botão e ação desconhecida. Um teste com servidor de 1 MiB falhou de forma intermitente e foi trocado por transporte falso. 799 passam no main, 0 falham, 3 ignorados. Varredura de segredos: nada. O app não foi aberto.
- Riscos: até a issue 15 entrar, o botão abre as configurações sem a seção `modelo-ia`; timeout do WinHTTP aparece como erro de rede.

### 2026-12-12: fix/issue-8-ipc-origin (origem do IPC da UI, issue 8)
- Problema: `with_ipc_handler` da UI ignorava `req.uri()`. Uma página que navegasse a UI herdava o canal (chaves, configurações, permissões, extensões).
- Entrou: `protocol::ui_origin_ok` (esquema `http`, host exato `tandem.localhost`, sem userinfo, porta padrão). Novo `ipc_gate.rs`: negado por padrão, lista de exceções vazia, `match` exaustivo sem curinga em `UiCommand`, `ExtCommand` e `WindowCommand` (comando novo não compila sem classe). `UiBody` leva o flag de origem; a mensagem recusada soma num contador e vai para o log só como total. Regra em `docs/IPC.md`.
- Mudança de rumo: a primeira versão tinha lista de comandos sensíveis. A revisão automática achou que `SavePdf`, `Capture`, `SitePref`, `SessionSave`, `NoteSave`, `HistoryRemove*` e outros ficaram de fora, então a lógica foi invertida para negar tudo.
- Revisão independente (contexto limpo, Sonnet, lente de segurança) sobre a versão final: nenhum achado médio ou maior.
- Testes escritos antes do código: origens aceitas e recusadas (13 casos), 40 mensagens de origem estrangeira recusadas, a UI própria roda todas. 808 passam no main, 0 falham, 3 ignorados. Varredura de segredos: nada.
- Riscos: não rodei o app nem o `ui-drive` (a UI própria é coberta só por teste unitário de `INDEX_URL`); se o WebView2 reportar outra origem para a UI, ela ficaria muda. Um comando novo em `UiCommand` agora quebra a compilação até entrar no `match` de `ipc_gate.rs` (conflito esperado com a UI de IA). Quem navegar a UI para fora ainda recebe `evaluate_script` do núcleo: falta bloquear a navegação.

### 2026-12-12: fix/issue-7-mcp-limits-busy-guard (limites do MCP e obscura_busy preso, issue 7)
- Problema: `read_chunked` somava `body.len() + size` sem checagem (um tamanho do auxiliar podia estourar a soma e furar o limite de 4 MiB, com pânico ou alocação enorme em release); e, se a thread da pesquisa entrasse em pânico, `ObscuraDone` nunca saía e `obscura_busy` ficava preso.
- Correção: `checked_add` filtrado por `MAX_REPLY_BYTES` antes de qualquer `resize`. Novo `obscura::run_reported` com guard `DoneOnDrop` e `catch_unwind`: o resultado sai exatamente uma vez; pânico vira "A pesquisa parou por um erro interno." sem texto do pânico. `obscura_run` em `main.rs` usa isso, então `obscura_busy` sempre volta a `false`.
- Revisão independente (contexto limpo, Sonnet, lente de segurança): nenhum achado médio. Baixo, não corrigido: o laço de cabeçalhos de `read_reply` não limita a quantidade nem o tempo total (auxiliar local com token).
- Testes escritos antes do código (o de tamanhos falhou em release antes da correção): tamanhos `usize::MAX`, quase-máximos e somas acima do limite; pânico na thread entrega um erro e uma só mensagem; guard solto sem concluir envia erro; guard concluído não reenvia. 808 passam no main, 0 falham, 3 ignorados; cada commit passou isolado. Varredura de segredos: nada. O app não foi aberto.
- Riscos: o caminho do pânico foi testado com canal, não com o `EventLoopProxy` real.

### 2026-12-12: fix/smoke-favicon (primeiro teste de fumaça no app real depois das Ondas 1 a 3, do rename e do gate de IPC)
- Como: build release do main (9d2979f), perfil FALSO (APPDATA, LOCALAPPDATA e WEBVIEW2_USER_DATA_FOLDER em pastas temporárias), janela numa área de trabalho virtual (`stealth-run.ps1 -Desktop`), controle por CDP (`scripts/ui-drive.mjs`), capturas pela porta de controle.
- Funcionou: a UI abre e responde, então o gate de IPC aceita a origem real (`http://tandem.localhost`) e o risco principal não se confirmou. Nova aba, navegar (digitar no endereço + Enter) e Configurações abrem e gravam no disco. Migração Tandem→Godri com perfil falso: `settings.json` idêntico byte a byte, `session.json` com as abas e os espaços preservados e `tandem://start` reescrito para `godri://start`, pasta `Tandem` removida, `migration.log` com "appdata moved". Faixa de auto-ocultar: a barra cai para 6 px e volta (40 px) ao passar o mouse. Presets de layout (Clássico, Barra lateral, Compacto, Foco) mudam as quatro opções e `T.presets.current()` acompanha. Calculadora da barra de endereço: `12*3+4` mostra `= 40`. Painel assistente sem provedor: "Nenhum modelo de IA está configurado. Escolha um nas configurações." com o botão "Abrir configurações de IA". Caixa nativa do eval do agente: abre (título "Godri: a IA quer executar um script", código visível, Sim/Não); "Não" devolve `denied_by_user` e grava `deny_run_script` no log do agente.
- Bug achado: a UI própria pedia `/favicon.ico` a cada carga e recebia 404, um erro de console em todo início. Correção: `<link rel="icon" href="data:,">` em `app/ui/index.html`, com teste em `protocol.rs` (a página precisa declarar o ícone e nenhum `favicon.ico` é embutido).
- Revisão independente (contexto limpo, Sonnet): nenhum achado médio. Baixo, não corrigido: o teste confere `rel="icon"`, não o `href`.
- Testes escritos antes do código (falhou antes da correção). 809 passam, 0 falham, 3 ignorados. Varredura de segredos: nada.
- Observações sem bug: o assistente só lê abas Chromium (aba Servo responde "Só dá para ler páginas web abertas em abas Chromium"); o log do app só tem o aviso do surfman sobre a seleção de GPU.
- Riscos: capturas por CDP não mostram o conteúdo da página (webview filho); a caixa do eval foi testada só com "Não".

### 2026-12-12: feat/issue-15-ai-settings (seção "Modelo de IA" nas Configurações, issue 15)
- Problema: o provedor de IA só podia ser escolhido por IPC; não havia tela.
- Entrou: categoria `modelo-ia` em Configurações (`ai-settings.js`): provedor, endereço, modelo, chave e "Testar conexão". A UI repete as regras do Rust (https para remoto, http só em loopback, sem usuário, query nem fragmento; modelo `[A-Za-z0-9._:/@-]`). O host aparece em destaque, com aviso para punycode; provedor remoto mostra o aviso de que o texto das páginas sai do computador. A chave vai uma vez, o campo é limpo e a tela mostra só "••••1234". Núcleo: comando `ai_test` numa thread (um por vez, guard liberado mesmo com pânico), pedido mínimo de 8 tokens com limite de 15 s por fase, resposta `onAiTest` só com frase fixa.
- Revisão independente (contexto limpo, Sonnet, segurança e UX): sem vazamento de chave nem XSS. Achados corrigidos: resultado de teste velho ou perdido travava o formulário (agora há cancelamento ao mudar provedor ou endereço e um limite de 20 s na UI); flag de ocupado preso em pânico (guard `Free`).
- Testes escritos antes: `ai-settings.html` (validação sem envio, chave ausente do DOM, estado e storages, máscara, teste, remoção) e 4 testes Rust com transporte falso. Após o merge, `AiTest` entrou no `match` do `ipc_gate.rs` (da issue 8). 812 passam no main, 0 falham, 3 ignorados; todas as páginas de UI passam. Varredura de segredos: nada. O app não foi aberto.
- Riscos: o limite de 15 s vale por fase (resolver, conectar, enviar, receber), não no total; um servidor lento pode passar disso, e a UI desiste em 20 s. Visual não conferido no app real, só no modo simulado.

### 2026-12-12: feat/issue-25 + fix/issue-25-private-isolation (abas privadas: modelo e estado, issue 25)
- Entrou: `Tab.private` e `Tab::persists()`; comando `new_private_tab` (`Tabs::open_private`, `TabView.private`). Cada gravador consulta a regra: histórico, digitação na barra (`OmniboxTyped`), sessão e sessões salvas, reabrir fechada, reuse, grouping, miniaturas, zoom e preferência por site, motor lembrado por site, layouts de tile. Hibernação nunca descarrega aba privada (desvio da spec, que dizia fechar). Abas abertas de uma privada herdam a marca.
- Isolamento (pedido da revisão): `ViewRole::Private` usa `with_incognito` do wry (perfil WebView2 InPrivate em memória), sempre Chromium, sem autofill nem cookies entre perfis; `Asker::Private` pergunta sempre e não grava permissão. Servo não isola cookies: aba privada nunca usa Servo (documentado em `docs/ARCHITECTURE.md`).
- Revisão independente (contexto limpo, Sonnet, lente de privacidade): nenhum achado médio na versão final; dois baixos corrigidos (reconstrução do view a cada navegação e reuso de aba privada em tile). 835 passam no main, 0 falham, 3 ignorados. Varredura de segredos: nada. O app não foi aberto.
- Riscos: não verifiquei no app real que o InPrivate do WebView2 apaga os dados ao fechar a última aba privada nem como extensões e downloads se comportam nele; a lista de downloads em memória ainda mostra o arquivo; nenhum botão da UI abre aba privada até a issue 27; a issue 26 (perfil/Servo) fica parcialmente coberta por este isolamento e deve ser reavaliada.

## Issue #6: Obscura, arquivos extras e cópia verificada

- `pin.rs`: a pasta do `obscura.exe` com outro programa ou biblioteca além dos fixados barra a partida (`Unexpected`). Subpastas e arquivos sem código não contam; maiúsculas e minúsculas não enganam.
- O auxiliar roda de uma cópia verificada em pasta nova só do usuário (`install_copy`), mantida aberta sem troca e apagada ao fim. Falha na cópia: nada executa.
- Testes: 3 novos em `pin.rs`; suíte do crate com 838 passando.
- Docs: `docs/OBSCURA-STEALTH.md`, seção "Como funciona".

### 2026-12-18: issue #74: app real com caixa do eval e faixa de auto-ocultar
- Como: build release do worktree g6/74 (3cc420b), perfil falso (`APPDATA`, `LOCALAPPDATA` e `WEBVIEW2_USER_DATA_FOLDER` temporários), `stealth-run.ps1 -Desktop` (área oculta, sem roubar foco), `GODRI_DEVTOOLS_PORT` (9341/9342) e `--webview-ui`; UI via `scripts/ui-drive.mjs`, caixa nativa via PrintWindow; nenhum perfil do usuário tocado.
- Faixa de auto-ocultar: `autoHideUi` ligado pela própria UI (`T.store.updateSettings`, gravou em `settings.json`); `#toolbar` mediu 40 px → 6 px (`#app.autohide`), mouse sobre a faixa → 40 px (`peek`), mouse fora (700,500) + 900 ms → 6 px; 0 erros de console; capturas `bar-hidden.png`, `bar-shown.png`.
- Caixa do eval (aba Agentes 2, `https://example.com`): `eval 2 "1+1"` abriu "Godri: a IA quer executar um script" com host, código e aviso, foco padrão em Não; "Não" devolveu `denied_by_user` e gravou `deny_run_script`; "Sim" devolveu `{"value":2,"untrusted":...}` e gravou `allow_run_script`; capturas `eval-no-dialog.png`, `eval-yes-dialog.png`.
- Achados: (1) a UI padrão (chrome nativo) não tem a faixa JS nem CDP; `ui-drive` e `autoHideUi` só funcionam com `--webview-ui` (`GODRI_WEBVIEW_UI=1`), então a faixa não existe na UI nativa. (2) perfil novo: `agent open` ainda pede confirmação de site com "tem cookies ... ou não conseguiu conferir" (`has_cookies` = `None` enquanto não há view Chromium), exigindo um Sim extra.
- Testes: 1165 passam, 0 falham, 7 ignorados (`test --release -p godri --locked`). Uma tentativa anterior do cargo saiu -1 antes de compilar (outro agente/contenção de lock); nada no diff de código.
