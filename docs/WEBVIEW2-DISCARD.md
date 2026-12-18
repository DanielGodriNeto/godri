# WebView2: descartar e suspender abas em segundo plano (10 a 100 abas)

Pesquisa e protótipo do ramo `perf/discard` (2026-12-17). Objetivo: reduzir a RAM total da
árvore de processos do Godri com muitas abas Chromium abertas sem quebrar as abas restauradas.

## O que a documentação da Microsoft diz

- **`ICoreWebView2_3.TrySuspend` / `Resume` / `IsSuspended`**
  (https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2_3):
  o controlador precisa estar invisível (`IsVisible == FALSE`), senão falha com
  `ERROR_INVALID_STATE`. Pausa timers e animações do renderer e permite ao SO reutilizar a
  memória. É *best effort*: um script em execução termina antes; abas tocando som ou com
  downloads podem recusar. A view é retomada automaticamente ao ficar visível; chamar `Resume`
  antes de `TrySuspend` de novo serve para sincronizar páginas.
- **`ICoreWebView2_19.SetMemoryUsageTargetLevel(Normal | Low)`**: dica de memória; `Low` em
  aba escondida faz o WebView2 tentar reduzir o working set; `Normal` ao mostrar. Não fecha o
  renderer nem substitui o descarte.
- **Modelo de processos**
  (https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/process-model): um
  `CoreWebView2Environment` corresponde a uma pasta de dados (um processo de navegador e um
  grupo de processos). Várias instâncias no mesmo ambiente compartilham o navegador; cada
  origem distinta costuma ganhar um renderer próprio por causa do Site Isolation. Criar vários
  ambientes para a mesma pasta com opções diferentes falha. `Close()` no controlador encerra o
  renderer daquela view.
- **Descarte (destroy + restore)**: fechar o controlador libera renderer e DOM. Recriar a view
  pela URL mantém cookies, storage e login do perfil, mas perde estado JS, formulários e scroll.
  Por isso o descarte só é seguro para abas sem formulário sujo (já protegidas por
  `form_guard`), e o protótipo salva URL, título e scroll antes de fechar.

## O que o código já fazia e o que este ramo acrescenta

Já existia em `main`: ambiente WebView2 compartilhado (`shared_environment`), `TrySuspend` ao
esconder, `SetMemoryUsageTargetLevel(Low/Normal)`, `hibernar` removendo o motor e recriando pela
URL ao ativar, e trim de working set da árvore (`memory::trim_tree_working_set`).

Neste ramo:

1. **Scroll preservado no descarte** (`app/src/scroll_memory.rs`, `chromium_engine.rs`,
   `tabs.rs`): script de inicialização em abas de usuário posta `sc:<nonce>:<x>,<y>` no IPC
   (mesmo canal e nonce por view de `gesture`/`form_guard`), no máximo a cada 200 ms, no load,
   no scroll e no `pagehide`. O motor guarda o último par em `PageInfo`; ao descartar,
   `remember_page` sincroniza URL/título/scroll no `Tab`; ao recriar, `Engine::scroll_to`
   aplica `window.scrollTo` quando a página termina de carregar. Navegar para outra URL zera o
   scroll. O scroll fica só em memória (nunca em disco; abas privadas também não persistem).
2. **Destruição explícita** ao descartar (`unload` chama `engine.destroy()` antes do drop),
   para o controlador WebView2 fechar e o renderer sair antes do próximo tick.
3. **Limite de processos** (`LEAN_BROWSER_FLAGS` em `chromium_engine.rs`):
   `--renderer-process-limit=4` e `--process-per-site`, para 10–100 abas de um mesmo site
   dividirem um pool pequeno de renderers. Trade-off: reduz isolamento entre abas da mesma
   origem e pode disputar CPU entre muitas abas vivas; o descarte continua sendo o que mais
   libera memória.
4. **Sonda headless** (`bench/discard-probe.ps1` + `bench/discard-probe.mjs`): sobe o Godri
   num desktop Win32 oculto, perfil temporário isolado, UI WebView2 e DevTools só em
   127.0.0.1; abre N abas de um fixture rolável, rola cada uma via CDP, mede a árvore de
   processos inteira (privado MB e nº de processos), descarta todas menos a ativa via IPC
   `hibernate`, mede de novo, restaura uma amostra e confere URL, título, scroll e clique
   no botão. Só processos descendentes do PID raiz desta execução são medidos/encerrados.

## Números (árvore inteira, perfil isolado, desktop oculto)

Sonda: `pwsh -NoProfile -File bench\discard-probe.ps1 -Tabs 10|100 -GodriExe ...`.
Perfil temporário, UI WebView2 (`GODRI_WEBVIEW_UI=1`) + DevTools em loopback; cada aba é uma
origem `127.0.0.x` distinta (como navegação real); RAM = soma de `PrivateUsage` (MB) de todos os
processos descendentes do PID raiz; "vivo" já inclui `TrySuspend` + `MemoryUsageTargetLevel(Low)`
nas abas escondidas.

| abas | vivo (suspenso) | descartado (1 aba viva) | redução | por aba liberada | restauração |
|---:|---:|---:|---:|---:|---|
| 10 | 647,6 MB / 18 proc | 401,4 MB / 9 proc | 38,0% | 24,6 MB | 3/3 scroll (700/750/780), título, URL, clique; thumbnail antes/depois |
| 100 | 3498,7 MB / 108 proc | 503,2 MB / 9 proc | 85,6% | 30,0 MB | 3/3 scroll (700/1200/1680), título, URL, clique |

Descarte das 99 abas em ~3,8 s (101 `hibernate` em lote). O piso após o descarte (~400–500 MB)
é o app + UI WebView2 + processos auxiliares do navegador; a UI nativa fica perto de 140 MB.

Observações medidas:
- `TrySuspend` + memória `Low` sozinhas mantêm os 108 processos e ~3,5 GB com 100 abas: é o
  descarte (`Controller.Close` + recriar pela URL) que libera os renderers (108 → 9 proc).
- `--renderer-process-limit=4` não teve efeito observável no WebView2: 100 origens distintas
  continuaram com 108 processos (1 renderer por aba). `--process-per-site` parece agrupar abas
  da mesma origem (10 abas em `127.0.0.1` ficaram em 9 proc), mas não limita abas de sites
  diferentes. O ganho real vem do descarte.
- O cache de thumbnails da UI é limitado a 40 (`app/ui/js/thumbs.js`): com 100 abas o snapshot
  da primeira aba já tinha sido descartado do cache; com 10 abas o thumbnail sobreviveu.

## Limites e riscos

- O snapshot de imagem para a UI continua sendo o thumbnail em memória (só é capturado para
  aba ativa); o que o descarte preserva de "snapshot" é URL + título + scroll. Abas nunca
  ativadas não têm thumbnail.
- `--renderer-process-limit` e `--process-per-site` são switches do Chromium/WebView2 sem
  garantia de contrato; se uma versão do runtime ignorar, nada quebra, só não economiza.
- Restaurar scroll depende do `PageLoadEvent::Finished`; páginas que crescem depois do load
  (lazy content) podem precisar de reaplicação futura.
- O scroll não sobrevive a reinício do app (não vai para `session.json`).
