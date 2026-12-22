# Mapa do Godri

Índice de código: `codegraph init` (pasta `.codegraph/`, local, fora do git). Depois de mudança estrutural: `codegraph sync`.

## Camadas
```mermaid
flowchart TB
  subgraph Janela["Janela Windows (winit)"]
    UI["Interface (WebView2)\napp/ui: abas, painéis, start, settings"]
    Servo["Aba Servo\nservo_engine.rs"]
    Chromium["Aba Chromium\nchromium_engine.rs (wry)"]
  end
  UI -- "IPC JSON (docs/IPC.md)" --> Commands["commands.rs\n(despacha UiCommand)"]
  Commands --> Model["model.rs\nestado completo"]
  Model --> Tabs["tabs.rs\nabas, grupos, workspaces"]
  Model --> Library["library.rs\nfavoritos, histórico, notas, leitura"]
  Model --> Settings["settings.rs"]
  Model --> Downloads["downloads.rs\npasta escolhida: download_dir.rs, folder_picker.rs"]
  Model --> Sites["site_prefs.rs + site_actions.rs\nzoom, imagens e scripts por site"]
  Tabs --> Factory["factory.rs"] --> Servo & Chromium
  Tabs --> Router["router.rs + rules.rs\nescolhe o motor"]
  Tabs --> Grouping["grouping.rs\nnaive Bayes que aprende"]
  Tabs --> Hibernate["hibernate.rs"]
  Tabs --> Tile["tile.rs
layout lado a lado (2 a 4), divisórias arrastáveis (frações)"]
  Model --> TileLayouts["tile_layouts.rs
layouts salvos por workspace"]
  Model --> WebPanels["webpanels.rs
sites fixados no painel"]
  Tabs --> Panel["views Chromium dos painéis web
ficam vivas em segundo plano (selo de não lidas, zoom, UA de celular)"]
  Chromium --> Keys["shortcut_keys.rs
atalhos do Godri com a página em foco"]
  Chromium --> Gesture["gesture.rs
gestos do mouse (script injetado)"]
  Tabs --> Capture["capture.rs
capturas em Imagens\Godri; página inteira via DevTools (webview2_ext.rs)"]
  Model --> Blocker["blocker.rs + filter_lists.rs
EasyList/EasyPrivacy (crate adblock), exceções por site
listas em %APPDATA%\Godri\filters"]
  Chromium -- "WebResourceRequested" --> Blocker
  Servo -- "load_web_resource" --> Blocker
  Chromium --> PageMenu["page_menu.rs
menu de contexto da página (ContextMenuRequested)"]
  PageMenu -- "UserEvent::PageMenuOpen" --> Tabs
  Tabs --> Print["print.rs
Imprimir e salvar PDF (ShowPrintUI, PrintToPdf)"] --> Chromium
  Model -- "state JSON" --> UI
  Store["store.rs\n%APPDATA%\\Godri\\*.json"] --- Library & Settings & Session["session.rs"]
  Protocol["protocol.rs\nhttp://tandem.localhost/ (UI embutida)"] --> UI
```

## Detalhes do lado a lado e dos painéis

- Divisórias: a UI desenha os quadros e as divisórias nas frestas de 6 px; o arraste manda `tile_resize` (silencioso) e o core recalcula as views nativas.
- Foco: o WebView2 avisa `GotFocus`; o core vira `UserEvent::TileFocus` e a aba clicada passa a ser a ativa (a barra de endereço a segue).
- Layouts salvos: URLs e frações em `tilelayouts.json`; abrir um layout cria as abas no workspace ativo.
- Painéis web: cada painel aberto mantém sua view (escondida quando fechada). O selo vem do número no início do `document.title`, como "(3) Chat".
- Captura no Servo: `ServoEngine::capture` usa `WebView::take_screenshot` (espera a página pintar) e `capture::encode_png` (crate `image`, só o recurso `png`, que já estava no `Cargo.lock`). Só a parte visível e só PNG: a página inteira e a miniatura em JPEG continuam só no Chromium.
- Captura da página inteira: `Page.getLayoutMetrics` e `Page.captureScreenshot` (`captureBeyondViewport`) por `CallDevToolsProtocolMethod`; a resposta e a área têm teto de tamanho.

## Bloqueador, menu da página e PDF

- Bloqueador: modo `off`, `trackers` ou `ads` (padrão `off`, porque ligar baixa listas). Regras de rede em todas as abas; filtro cosmético só em abas Chromium no modo `ads`. As listas vêm por HTTPS (`curl.exe` do Windows, oculto, limite de 12 MB, validação por cabeçalho e contagem de regras) ao ligar e a cada 7 dias, em `%APPDATA%\Godriilters\`. Uma lista mínima própria (`app/assets/filters/fallback.txt`) vale enquanto as listas não chegam. Sem regras carregadas, nada é bloqueado.
- Chromium: filtro `WebResourceRequested` em todas as abas normais; pedido bloqueado recebe 403 vazio. O `NavigationStarting` marca o documento principal, que nunca é bloqueado e zera o contador. Abas de IA e painéis web não são filtrados.
- Filtro cosmético (Chromium, modo `ads`): `Blocker::cosmetic_css` pede ao motor os seletores do site e os genéricos (classes e ids da página, coletados por script); só seletores simples passam (`is_plain_selector`). O CSS entra como `adoptedStyleSheets` em `DOMContentLoaded` e no fim da carga, e é descartado se a URL mudou no meio. Um observador na página (`MutationObserver`, no máximo uma vez a cada 1,5 s e 40 vezes por documento) avisa o núcleo por `postMessage`, que repete só a passagem genérica; o núcleo também limita a 1 por segundo. Abas de IA não recebem.
- Servo: `Delegate::load_web_resource` cancela os pedidos que não são do quadro principal. O filtro cosmético roda por `evaluate_javascript` quando o cabeçalho termina de ser lido e no fim da carga, só no documento principal e sem observador (o `UserContentManager` do servo 0.8 só vale após recarregar).
- Scriptlets (`scriptlets.rs`, modo `ads`): recursos próprios do Godri (`set-constant`, `abort-on-property-read` e `-write`, `remove-attr`, `remove-class`, `no-setTimeout-if` e apelidos) entram no motor por `use_resources`; `Blocker::scriptlet_js` devolve o script do site (só quadro de topo, até 100 KB, nunca em host com exceção). No Chromium o script é registrado em cada navegação (`ScriptSlot`, `AddScriptToExecuteOnDocumentCreated`), antes dos scripts da página; no Servo roda cedo demais para isso, depois do cabeçalho. Só as listas do uBlock Origin (`filters.min.txt` e `quick-fixes.min.txt`, GPL-3, baixadas em tempo de execução por `filter_lists.rs`, nunca guardadas no repositório) podem pedir scriptlets: `list_rules.rs` tira as regras `##+js()` da EasyList e da EasyPrivacy e tira das listas do uBlock as regras com `redirect` (sem o recurso de troca, elas bloqueariam em vez de trocar). Além dos primeiros, o Godri sabe `abort-current-script` (`acs`), `no-window-open-if` (`nowoif`) e `addEventListener-defuser` (`aeld`); um scriptlet desconhecido é ignorado. Também existem `remove-node-text` (`rmnt`), `replace-node-text` (`rpnt`), `no-fetch-if` e `no-xhr-if` (implementações próprias: um observador de nós de texto compartilhado, e um teste de requisição por endereço, `method:` e `body:`; sem condição, `rmnt` e `no-*-if` não fazem nada). Padrões `/regex/` vindos das listas passam por `godriSafePattern`: máximo de 200 caracteres, sem referência de volta e sem grupo com quantificador repetido, e só os primeiros 20000 caracteres do texto são testados. Os scriptlets são testados num Chrome headless (`scriptlet_browser.rs`, só em `cargo test`; o teste é pulado se o Chrome não existir, e `CHROME` aponta outro caminho).
- Ações por site: `site_prefs.rs` guarda por host (minúsculo, sem `www`) o zoom, imagens desligadas e scripts desligados em `site_prefs.json`, no máximo 500 sites. Imagens desligadas descartam pedidos do tipo imagem nos dois motores (`site_actions::drops_for_site`); scripts desligados usam `SetIsScriptEnabled` no `NavigationStarting` (só Chromium). O zoom passou a ser por site: ao chegar num host a aba recebe o zoom guardado ou 100%.
- Download de arquivo executável: `risky_download::is_runnable` vê a última extensão (exe, msi, bat, cmd, ps1, scr, vbs, js, lnk e parecidas, sem diferenciar maiúsculas, ignorando ponto e espaço no fim, e cortando tudo depois do primeiro `:` para que `a.exe::$DATA` valha como `a.exe`; a lista também tem imagens de disco, documentos com macro e scripts como iso, vhd, docm, chm, py, jnlp) e o Chromium pergunta Sim/Não (padrão Não, `winsec::confirm`) antes de salvar. Downloads de abas de IA já têm a própria pergunta. O Servo não tem manipulador de download.
- Link sob o mouse: `Engine::hover_url` (Chromium: `StatusBarTextChanged`; Servo: `notify_status_text_changed`), limpo por `hover::clean`, vai como `hoverUrl` só na aba ativa.
- Voltar e avançar: `Engine::can_go_back` e `can_go_forward` (Servo: `WebView`; Chromium: `CanGoBack` e `CanGoForward`) viram `canBack` e `canForward` em cada aba; a UI apaga o botão sem histórico naquela direção.
- Pasta de downloads: `download_dir::validate` aceita só caminho absoluto com letra de unidade, sem UNC, `\\?\`, `..`, `:` extra, nomes reservados ou caracteres proibidos; `resolve` ainda exige pasta existente e recusa unidade de rede (o caminho canônico de uma unidade mapeada vira `\\?\UNC`). `folder_picker.rs` abre o `IFileOpenDialog` numa thread própria e o núcleo valida de novo o que volta. Se a pasta sumir, vale a pasta Downloads do Windows. O nome único e o `create_new` não mudaram.
- Exceções por site valem para o host e seus subdomínios, comparados com a URL da página de topo. Sufixos públicos (`com`, `co.uk`) são recusados (crate `psl`).
- Menu da página (só abas Chromium normais): `page_menu.rs` decide as entradas (abrir link em nova aba, em segundo plano ou na pilha, copiar endereço, pesquisar a seleção, inspecionar) e quais entradas nativas ficam (editar, imagem, voltar, avançar, recarregar, imprimir). Só links http(s) são aceitos; texto selecionado vira sempre uma busca, nunca um endereço. Inspecionar liga o DevTools da aba na hora e o desliga na navegação seguinte.
- Menu da página no Servo: `servo_menu.rs` (lógica pura) monta as entradas a partir do `ContextMenu` que o Servo entrega (voltar, avançar, recarregar, links, imagens, editar, selecionar tudo). O texto selecionado vem de um script (o Servo não o informa), então o menu aparece depois da resposta; a entrada de busca é sempre uma URL de busca. A UI só devolve o índice (`page_menu_pick`) e avisa o fechamento (`page_menu_close`); ações do Servo rodam nele (`menu.select`), abrir e copiar rodam no Godri.
- PDF: `print` abre o diálogo do WebView2; `save_pdf` imprime a aba ativa em `Downloads`. O arquivo é reservado com `create_new` antes (nunca sobrescreve), só o erro "já existe" passa para o nome seguinte, no máximo 1000 tentativas, e nomes reservados do Windows são trocados por `pagina`. Orientação, margens, fundos, papel e cabeçalho e rodapé vêm das opções `pdfOrientation`, `pdfMargins`, `pdfBackgrounds`, `pdfPaper` e `pdfHeaderFooter` (`PdfOptions`), aplicadas por `ICoreWebView2PrintSettings`. Downloads usam o mesmo filtro de nomes reservados.

## Navegação espacial por teclado

- Opção `spatialNav` (desligada por padrão; Configurações > Motores, booleana na importação/exportação). Shift+setas move o foco para o elemento focável mais próximo na direção, escolhido pela geometria de `getBoundingClientRect` (distância no eixo da seta mais o dobro da distância perpendicular ao intervalo do elemento atual). Só reage a eventos confiáveis (`isTrusted`), ignora Ctrl/Alt/Meta e não captura teclas em campos de texto (`input`, `textarea`, `select` e `contenteditable`).
- O script é um IIFE isolado (`app/ui/js/spatial-nav.js`, embutido em `spatial_nav.rs`): não lê nem envia dados da página (sem mensagens, rede, storage ou cookies) e só usa a posição dos elementos. Entra nas abas do usuário (normais e privadas) em Chromium, nunca em abas da IA ou painéis; `on_page_script` registra em cada navegação enquanto a opção está ligada e o fim da carga reaplica como garantia. Mudar a opção vale na hora nas abas abertas (`Engine::set_spatial_nav`), removendo ou reinstalando o listener.
- Testes: `app/ui/tests/spatial-nav.html` (grade de amostra, direções, campos de texto, eventos sintéticos, desligar e configuração) e testes Rust em `spatial_nav.rs`/`settings.rs`.

## Modo IA
```mermaid
flowchart LR
  IA["IA / script"] --> CLI["Godri.exe agent ..."]
  CLI -- "named pipe + token" --> Pipe["agent/pipe.rs\n(winsec.rs: ACL do usuário)"]
  Pipe --> Proto["agent/proto.rs\nJSON por linha, limites"]
  Proto --> Gate["agent/mod.rs\nopt-in, sites aprovados, bloqueio de rede local"]
  Gate --> Exec["agent/exec.rs\nopen, read, click, type, eval, wait"]
  Exec --> AgentTabs["tabs/agent.rs\nsó o workspace Agentes"]
  Exec --> Rules["agent/rules.rs\nhandoff: senha, cartão, captcha, pagamento"]
  Rules -- "waiting_human" --> UIBar["UI: faixa + Devolver para a IA"]
  Exec --> Log["agent/log.rs\nhora, comando, aba, host"]
```

## Abas privadas

`Tab.private` (`app/src/tabs.rs`, regras em `tabs/private.rs`) vale `false` para abas normais. `Tab::persists()` (`!private`) é a regra única: todo gravador a consulta.

- Abre com o comando `new_private_tab` (`Tabs::open_private`). Link, popup e menu da página abertos a partir de uma aba privada herdam a marca (`open_next_to`).
- Motor: sempre Chromium, com `ViewRole::Private`, que liga `with_incognito` do wry (perfil WebView2 InPrivate, em memória, apagado quando a última aba privada fecha). Sem autofill, sem cookies trazidos ou levados, sem troca de motor. O Servo não isola cookies entre abas, por isso a aba privada nunca usa o Servo.
- Permissões: `Asker::Private` pergunta sempre, ignora o que o perfil normal lembra e nunca grava a resposta.
- Não gravam nada de aba privada: histórico (`refresh_tab`), contagem de digitação (`typed_dirty`), sessão e sessões salvas (`session_of`), pilha de reabrir (`closed_entry`), `reuse`, `grouping`, miniaturas, zoom e preferências por site, motor lembrado por site, layouts de tile. Hibernar nunca descarrega aba privada. O assistente exige consentimento (`needs_consent`).
- `Tabs::active_persists()` (falso em aba privada ou de agente) guarda os comandos que gravam algo ligado à aba ativa.
- A interface (atalho, indicador, aviso) é a issue 27; até lá nenhum botão envia `new_private_tab`.

## Fluxo de uma navegação
```mermaid
sequenceDiagram
  participant U as Usuário
  participant UI as Interface
  participant C as commands.rs
  participant T as tabs.rs
  participant R as router.rs
  participant E as Motor
  U->>UI: digita endereço
  UI->>C: {cmd:"navigate"}
  C->>T: navigate(id, url)
  T->>R: pick_engine(url, regras, política)
  R-->>T: Servo ou Chromium
  T->>E: load(url)
  E-->>T: PageChanged / falha
  Note over T,E: Servo falhou ou página vazia → troca para Chromium, leva cookies, lembra o site
  T-->>UI: onState(state)
```
