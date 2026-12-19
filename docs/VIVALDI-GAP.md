# Godri x Vivaldi: diferenças e plano por feature

Data: 2026-12-09. Fontes: print do Vivaldi do usuário e captura do Godri (YouTube aberto, janela 1600x1000). Recortes com dados pessoais foram removidos; os que ficaram estão em `vivaldi-gap/`.


## Como ler

Cada feature tem: **como deve ficar** (recorte do Vivaldi), **função**, **estado no Godri**, **como implementar**, **arquivos**, **teste de aceite** e **risco**. Prioridade: P0 = básico de navegador, P1 = cara do Vivaldi, P2 = acabamento.

Arquitetura atual (para as seções "como implementar"):
- Janela `winit` 0.30 + interface em HTML/JS dentro de um `wry` WebView (`app/ui`), falando com o núcleo Rust por IPC (`docs/IPC.md`).
- Páginas rodam em WebView2 (Chromium, `webview2_ext.rs` / `chromium_engine.rs`) ou Servo (`servo_engine.rs`), escolhido pelo `router.rs`.

## Lista de diferenças (resumo)

| # | Área | Vivaldi | Godri hoje | Prioridade |
|---|---|---|---|---|
| 1 | Escala / layout cortado | Tudo cabe na janela | Interface sai cortada à direita e embaixo (botões da janela, busca do YouTube, barra de status somem) | P0 |
| 2 | Moldura | Sem barra de título do Windows; abas no topo | Barra de título padrão do Windows ("Godri") | P0 |
| 3 | Controles da janela | Min/max/fechar na linha das abas | Do Windows, fora da nossa UI | P0 |
| 4 | Autocomplete inline | Completa dentro da barra ("yo" → "youtube.com" selecionado) | Não existe | P0 |
| 5 | Sugestões de busca | Google suggest na lista | Só favoritos + histórico locais | P0 |
| 6 | Lista do autocomplete | Painel largo, 1ª linha azul, selo "Bookmark", título + URL azul | Lista simples com cabeçalhos | P1 |
| 7 | Senhas | Salva, preenche, gerenciador | Não existe | P0 |
| 8 | Extensões | Chrome Web Store, ícones na barra | Não existe | P0 |
| 9 | Menu "V" | Botão de menu no canto superior esquerdo | Feito, com submenus (ver "Menu principal e zoom") | P1 |
| 10 | Abas | Largura fixa, ícone + título, ativa um tom mais clara | Etiquetas "Pilha/? Dev/? Lazer", tracejados, ✓/✕ soltos, bolinhas | P1 |
| 11 | Pilhas de abas | Ícone de pilhas + aba com traço fino | Etiqueta colorida + contorno tracejado | P1 |
| 12 | Barra de endereço | Fonte normal, domínio realçado | Monoespaçada em negrito | P1 |
| 13 | Botões da barra | Painel, voltar, avançar, recarregar | Voltar, avançar, recarregar, **Home**; sem botão de painel | P2 |
| 14 | Perfil | Avatar à direita | Não existe | P2 |
| 15 | Barra lateral | Ícones finos e compactos, painéis web | Ícones maiores, logo no topo, sem painéis web | P1 |
| 16 | Página inicial | Busca, atalhos grandes, widgets, "+ Shortcut / + Widget" | Existe (`startpage.js`), não validada contra o Vivaldi | P1 |
| 17 | Widgets | Clima, relatório de privacidade | Não existem | P2 |
| 18 | Barra de status | Engrenagem, tiling, sync / captura, zoom, relógio | Existe (`statusbar.js`) mas some no corte do item 1 | P1 |
| 19 | Tema | Cinza neutro quase preto, destaque azul, fonte ~12–13 px | Marrom quente, laranja/verde, fonte e ícones maiores | P1 |
| 20 | Sync | Nuvem na barra de status | Não existe | P2 |

---

## 1. Escala e layout cortado (P0)

**Como deve ficar:** a interface inteira dentro da janela, em qualquer escala do Windows (100–200 %).

**Função:** sem isso, controles somem e nada mais pode ser avaliado.

**Estado:** na captura de 1600x1000, o lado direito e a barra de status ficam fora. Hipótese principal: mistura de pixels físicos e lógicos. `full_rect` em `main.rs` monta o `wry::Rect` e o WebView da página com um tamanho, mas o DPI (ex.: 150 %) é aplicado duas vezes ou nenhuma.

**Como implementar:**
1. Em `main.rs`, ler `window.inner_size()` (físico) e `window.scale_factor()`. Passar para o `wry` sempre `LogicalSize`/`LogicalPosition` (ou sempre físico, sem misturar).
2. Tratar `WindowEvent::ScaleFactorChanged` e `Resized` recalculando a UI e o retângulo da página.
3. A área da página vem da UI (`layout.js` manda o retângulo por IPC): mandar em CSS px e converter no núcleo com o `scale_factor`.

**Arquivos:** `app/src/main.rs`, `app/ui/js/layout.js`, `docs/IPC.md`.

**Teste de aceite:** capturar em 100 %, 125 % e 150 %; os botões da janela e a barra de status aparecem inteiros.

**Risco:** baixo.

## 2. Moldura sem barra de título (P0)

**Como deve ficar:**
Linha única no topo: menu "V", ícone de pilhas, abas, "+" e, à direita, minimizar/maximizar/fechar. Sem barra de título do Windows.

**Função:** ganha ~32 px verticais e dá a cara do Vivaldi: as abas ocupam o topo da janela.

**Estado:** a janela `winit` usa decoração padrão (só o Servo antigo chama `with_decorations(false)`).

**Como implementar:**
1. Criar a janela com `.with_decorations(false)` no `WindowAttributes` de `main.rs`. Manter a borda de redimensionar: no Windows usar `with_undecorated_shadow(true)` (`winit::platform::windows::WindowAttributesExtWindows`) para sombra e borda.
2. **Arrastar:** a faixa vazia das abas manda IPC `window.drag` no `pointerdown` (botão esquerdo, fora de aba/botão). O núcleo chama `window.drag_window()`.
3. **Duplo clique** na faixa vazia → `window.set_maximized(!is_maximized)`.
4. **Redimensionar pelas bordas:** com `decorations(false)` o Windows perde a borda. Opção simples: a UI detecta o cursor a 6 px da borda e manda `window.resize {direction}` → `window.drag_resize_window(ResizeDirection::…)`.
5. **Snap Layouts do Windows 11** (passar o mouse no maximizar): exige responder `WM_NCHITTEST` com `HTMAXBUTTON`. Fase 2: subclassificar a janela (`SetWindowSubclass`) e devolver `HTMAXBUTTON` quando o cursor estiver sobre o retângulo do nosso botão (a UI manda o retângulo por IPC).

**Arquivos:** `app/src/main.rs` (novos comandos em `commands.rs`), `app/ui/js/tabs.js`, `app/ui/css/tabs.css`, `docs/IPC.md`.

**Teste de aceite:** sem barra do Windows; arrastar pela faixa move a janela; duplo clique maximiza; borda redimensiona; Win+setas funcionam.

**Risco:** médio. Arrastar o WebView da UI no lugar errado bloqueia clique em aba; testar bem.

## 3. Controles da janela na faixa das abas (P0)

**Como deve ficar:**
![controles](vivaldi-gap/vivaldi-11-controles-janela.png)

**Função:** minimizar, maximizar/restaurar e fechar, já que a barra do Windows sai.

**Como implementar:** três botões à direita da faixa de abas (46 px de largura, altura da faixa, ícones finos de 10 px). Fechar fica vermelho `#c42b1c` no hover. IPC `window.minimize | window.toggleMaximize | window.close`. O núcleo avisa `window.state {maximized}` para trocar o ícone maximizar/restaurar.

**Arquivos:** `tabs.js`, `tabs.css`, `icons.js`, `main.rs`.

**Teste:** os três funcionam; o ícone muda ao maximizar.

## 4. Autocomplete inline na barra (P0)

**Como deve ficar:**
Digitar "yo" deixa "yo|utube.com" no campo, com "utube.com" selecionado. Abaixo, painel escuro: 1ª linha (favorito) em azul com selo "Bookmark", depois sugestões do Google, depois histórico com título e URL em azul.

**Função:** digitar 2–3 letras e Enter já abre o site mais usado. É o recurso mais usado de um navegador.

**Estado:** `addressbar.js` mostra lista de favoritos + histórico, mas não completa o texto no campo.

**Como implementar:**
1. **Pontuação (frecency)** no núcleo: para cada URL do histórico, `score = visitas_ponderadas_por_idade + bônus_digitada + bônus_favorito`. Peso por idade: 4 dias = 100, 14 = 70, 31 = 50, 90 = 30, mais = 10. Guardar `typed_count` quando o usuário digitou a URL.
2. **Candidato inline:** entre as URLs cujo host (sem `www.`) **começa** com o texto digitado, pegar a de maior score. Completar só até o fim do host (`youtube.com`), como o Vivaldi.
3. **No campo:** `input.value = digitado + resto`, depois `setSelectionRange(digitado.length, total)`. Backspace/Delete apaga a seleção sem completar de novo; setas e Esc cancelam; Enter aceita.
4. Não completar se o texto tem espaço (é busca) ou se o usuário está apagando.
5. Mover a busca para o núcleo (`library.rs`) com comando IPC `omnibox.query {text} → {inline, items[]}`, para não mandar o histórico inteiro para a UI a cada tecla. Responder em < 10 ms (índice em memória por prefixo de host).

**Arquivos:** `app/ui/js/addressbar.js`, `app/src/library.rs`, `app/src/commands.rs`, `docs/IPC.md`.

**Teste:** com youtube.com no histórico, "yo" mostra "yo|utube.com" selecionado; Enter abre; Backspace fica "y" sem recompletar.

**Risco:** baixo.

## 5. Sugestões do mecanismo de busca (P0)

**Como deve ficar:** linhas "youtube – Google Search", "youtube music", "youcom" na descrição acima.

**Função:** completar a busca sem abrir o Google.

**Como implementar:**
1. Endpoint por mecanismo em `settings.rs` (Google: `https://suggestqueries.google.com/complete/search?client=firefox&q=…`, que devolve JSON `[q, [sugestões]]`; DuckDuckGo: `https://duckduckgo.com/ac/?q=…`).
2. A requisição sai **do núcleo** (não da UI), com debounce de 150 ms, cancelando a anterior, timeout de 1 s, sem cookies.
3. Mesclar: inline (item 4) → favoritos/histórico → 4 sugestões de busca → "Pesquisar «texto»".
4. Configuração "Sugestões de busca: ligado/desligado" (privacidade: cada tecla vai ao Google). Desligado em janela privada.

**Arquivos:** novo `app/src/suggest.rs`, `settings.rs`, `addressbar.js`.

**Dependência nova:** cliente HTTP (`ureq` com rustls, que já está no lock por causa do `rustls`). Pedir aprovação antes de adicionar.

**Teste:** "yout" mostra sugestões do Google; desligado não faz requisição (ver no log).

**Risco:** médio (privacidade, rede). Não mandar nada se o texto parece URL com credencial (`user:pass@`).

## 6. Visual da lista de sugestões (P1)

**Como deve ficar:** descrição do item 4.

**Função:** ler rápido de onde vem cada resultado.

**Como implementar:** a lista cobre a largura da barra de endereço, fundo `#000`/`#101010`, linhas de 27 px, ícone do site 16 px. Título em branco e, depois de " – ", a URL em azul `#6ea8fe`. A linha selecionada fica com fundo azul `#b5c6f5`-ish e texto escuro (como no print). O selo "Bookmark" é uma pílula cinza à direita. Sem cabeçalhos de grupo.

**Arquivos:** `addressbar.js`, `toolbar.css`/`overlays.css`.

## 7. Gerenciador de senhas (P0, risco alto: rota R4)

**Função:** oferecer salvar ao enviar login, preencher sozinho depois, listar/editar/apagar senhas, importar do Vivaldi/Chrome.

**Estado:** não existe.

**Como implementar (por motor):**
- **WebView2:** tem preenchimento nativo. Ligar `ICoreWebView2Settings4::put_IsPasswordAutosaveEnabled(true)` e `put_IsGeneralAutofillEnabled(true)` em `webview2_ext.rs`. As senhas ficam no perfil do WebView2 (`godri.exe.WebView2/`), criptografadas com DPAPI pelo próprio Chromium. Isso resolve o básico em ~20 linhas, mas não dá UI própria de gerenciamento nem passa para o Servo.
- **Gerenciador próprio (para os dois motores):**
  1. Cofre em `store.rs`: SQLite ou JSON, cada senha cifrada com AES-256-GCM. Chave protegida por **DPAPI** (`CryptProtectData`, feature `Win32_Security_Cryptography`) atrelada ao usuário do Windows. Opcional: senha mestra (Argon2id).
  2. Detecção: script injetado na página acha `form` com `input[type=password]`, guarda usuário/senha no `submit` e manda ao núcleo **só por um canal de mensagem isolado** (WebView2 `postMessage`, checando a origem do frame no núcleo).
  3. Barra "Salvar senha para site.com?" abaixo da barra de endereço.
  4. Preencher: ao carregar, o núcleo manda credenciais **só para a origem exata** (esquema + host + porta) e só no frame principal ou de mesma origem. Nunca em `http://` sem pedir.
  5. Painel "Senhas" na barra lateral, com Windows Hello (`UserConsentVerifier`) antes de mostrar a senha.
  6. Importar: CSV exportado do Vivaldi/Chrome.
- **Recomendação:** fase A = ligar o autofill nativo do WebView2 (rápido, seguro). Fase B = cofre próprio, se o Servo precisar.

**Arquivos:** `webview2_ext.rs`, `settings.rs`; fase B: novo `app/src/passwords/`, `panels.js`.

**Teste:** logar no GitHub, salvar, fechar, reabrir: campos preenchidos. Iframe de outra origem não recebe.

**Riscos:** vazamento para frame de terceiro, log com senha, cofre sem cifra. Exige revisão de segurança.

## 8. Extensões (P0)

**Como deve ficar:**
![extensoes](vivaldi-gap/vivaldi-04-extensoes.png)

**Função:** instalar uBlock, Bitwarden, Dark Reader etc., com ícone e popup na barra.

**Estado:** na UI web (`--webview-ui`), o ícone de cada extensão instalada aparece na barra e o popup abre em `WebView` própria com a origem da extensão e sem o canal `ipc` da UI; o popup não é renderizado pela UI nativa. O Servo não roda extensões.

**Como implementar (WebView2):**
1. Criar o ambiente com `AreBrowserExtensionsEnabled = TRUE` (`ICoreWebView2EnvironmentOptions6`).
2. Instalar a partir de pasta descompactada: `ICoreWebView2Profile7::AddBrowserExtension(path)`. Listar/ligar/remover com `GetBrowserExtensions`, `Enable`, `Remove`.
3. **Chrome Web Store:** o WebView2 não instala direto da loja. Fluxo: o usuário cola o link ou ID → o núcleo baixa o `.crx` de `https://clients2.google.com/service/update2/crx?response=redirect&prodversion=…&x=id%3D<ID>%26uc` → confere a assinatura do CRX3 → descompacta em `%LOCALAPPDATA%/Godri/extensions/<id>/<versão>` → `AddBrowserExtension`.
4. **Ícones na barra:** o WebView2 **não** expõe a ação (botão + popup) da extensão. Contorno: ler `manifest.json` (`action.default_icon`, `default_popup`), desenhar o ícone na nossa barra e, no clique, abrir `chrome-extension://<id>/<popup>` num WebView pequeno flutuante.
5. **Roteamento:** uma aba com extensão necessária vai para o Chromium (`router.rs`).
6. Limites a avisar: sem `chrome.sidePanel` completo, algumas APIs MV3 faltam (testar uBlock Origin Lite, Bitwarden e Dark Reader primeiro).

**Arquivos:** `webview2_ext.rs`, novo `app/src/extensions.rs`, `toolbar.js`, `settings.js`.

**Teste:** instalar uBlock Origin Lite pelo ID; ícone aparece; popup abre; anúncios somem no Chromium.

**Riscos:** extensão é código de terceiros com acesso às páginas. Só instalar com confirmação, mostrar as permissões do manifest e conferir a assinatura do CRX.

## 9. Menu "V" (P1)

**Como deve ficar:**
![menu](vivaldi-gap/vivaldi-10-menu-e-pilhas.png)

**Função:** acesso a Arquivo, Editar, Ver, Ferramentas, Configurações, Ajuda, em um botão.

**Como implementar:** botão de 34x34 com o logo do Godri no canto superior esquerdo. Abre o menu (já existe infraestrutura em `menus.js`) com submenus. O seletor de espaços "Geral" vai para o lado do ícone de pilhas (ou para dentro do menu), como as Workspaces do Vivaldi (ícone de camadas + seta).

**Arquivos:** `tabs.js`, `menus.js`, `icons.js`.

## 10. Visual das abas (P1)

**Como deve ficar:** descrição do item 2.

**Função:** abas limpas e legíveis.

**Como implementar:**
- Altura 34 px, largura fixa 180 px (mín. 40 px quando há muitas), ícone 16 px + título 12 px, `×` só no hover ou na ativa.
- Ativa: fundo um tom mais claro que a faixa (`#2b2b2b` sobre `#1c1c1c`), sem linha colorida.
- Áudio: ícone de alto-falante. Notificações: contador sobre o ícone (como "1" do WhatsApp no print).
- **Tirar** da faixa: etiquetas "? Dev"/"? Lazer", ✓/✕ de grupo sugerido e tracejados. A sugestão de grupo vira um aviso discreto (toast ou ponto no ícone de pilhas) com aceitar/recusar.

**Arquivos:** `tabs.js`, `tabs.css`, `grouping.rs` (só o jeito de avisar).

## 11. Pilhas de abas (P1)

**Função:** agrupar abas como uma só aba (Vivaldi: pilha compacta, dois andares ou acordeão).

**Como implementar:** a pilha aparece como **uma aba** com o título da aba ativa e um traço fino em cima. Com dois andares, as abas da pilha ficam numa segunda linha embaixo. O ícone de pilhas no canto esquerdo abre a lista. Sem pílula verde "Pilha".

**Arquivos:** `tabs.js`, `tabs.css`.

## 12. Fonte da barra de endereço (P1)

**Como implementar:** mesma fonte da UI (Segoe UI Variable, 13 px, peso normal). O host fica em `#e6e6e6` e o resto da URL em `#8a8a8a`. O cadeado vira ícone de "site seguro" cinza, não verde.

**Arquivos:** `toolbar.css`, `addressbar.js`.

## 13. Botões da barra (P2)

**Como deve ficar:**
![barra](vivaldi-gap/vivaldi-02-barra-ferramentas.png)

**Como implementar:** ordem = alternar painel lateral, voltar, avançar, recarregar. Home sai do padrão (opção nas configurações). Voltar/avançar desabilitados quando não há histórico (pendência 4 do HANDOFF: o núcleo precisa mandar `can_go_back/forward`; o WebView2 tem `CanGoBack`, o Servo tem o histórico da sessão).

**Arquivos:** `addressbar.js`, `chromium_engine.rs`, `servo_engine.rs`.

## 14. Avatar de perfil (P2)

**Função:** trocar de perfil (cookies, senhas e histórico separados).

**Como implementar:** cada perfil = pasta própria de dados do WebView2 (`CreateCoreWebView2ControllerOptions::ProfileName`) e uma pasta do `store.rs`. O avatar redondo à direita abre o menu de perfis. Depende de decisão de arquitetura (perfis podem ser processos separados).

## 15. Barra lateral (P1)

**Como deve ficar:**
![lateral](vivaldi-gap/vivaldi-05-barra-lateral.png)

**Como implementar:** largura 40 px, ícones de 16 px traço fino, espaço de 37 px entre eles. Sem logo no topo. Ordem: favoritos, downloads, histórico, notas, tradução, leitura, e-mail; separador; painéis web (ícone do site); "+" para adicionar. Painéis web = `webpanels.rs` já existe no núcleo: ligar o "+" da UI a ele (pendência 3 do HANDOFF).

**Arquivos:** `panels.js`, `panels.css`, `webpanels.rs`.

## 16. Página inicial (P1)

**Como deve ficar:**
![atalhos](vivaldi-gap/vivaldi-06-pagina-inicial-atalhos.png)
![botoes](vivaldi-gap/vivaldi-08-botoes-inicial.png)

**Função:** busca rápida e atalhos para os sites mais usados.

**Como implementar:** `startpage.js` já existe. Ajustar: caixa de busca larga e arredondada, preta, no alto; atalhos em ícone 48 px + nome embaixo, sem cartão em volta; engrenagem no canto superior direito; "+ Atalho" e "+ Widget" centralizados no rodapé. Abrir na aba nova e no início.

## 17. Widgets (P2)

**Como deve ficar:**
Dois cartões escuros lado a lado: clima (cidade, data, temperatura, sensação, chuva, vento, fonte MET.no) e relatório de privacidade (bloqueios em 30 dias, barra verde/azul, rastreadores, anúncios, banda e tempo economizados).

**Como implementar:**
- **Clima:** API MET Norway (`api.met.no/weatherapi/locationforecast/2.0/compact?lat=&lon=`, exige User-Agent identificando o app, sem chave). Cidade escolhida pelo usuário (sem geolocalização automática). Cache de 1 h no núcleo.
- **Relatório de privacidade:** contadores do `blocker.rs` (rastreadores, anúncios, bytes economizados) nos últimos 30 dias, salvos por dia.
- Cartões 390x200, fundo `#202020`, "···" para opções.

**Arquivos:** novo `app/src/widgets.rs`, `startpage.js`, `blocker.rs`.

## 18. Barra de status (P1)

**Como deve ficar:**
![status](vivaldi-gap/vivaldi-09-barra-status.png)

**Estado:** `statusbar.js` tem zoom, memória e relógio, mas fica fora da tela pelo item 1.

**Como implementar:** depois do item 1, ajustar: à esquerda engrenagem, tiling e sync; à direita ações de página, captura, tiling, "Reset", régua de zoom, "100 %" e relógio. Altura 34 px, ícones 16 px.

## 19. Tema (P1)

**Função:** mesma sensação do Vivaldi Dark.

**Como implementar (tokens em `tokens.css`):**
- Fundo da janela `#1c1c1c`, faixa/barras `#202020`, aba ativa e campos `#2b2b2b`, painéis `#000`.
- Texto `#e6e6e6`, secundário `#9a9a9a`. Destaque `#4d7cfe` (azul).
- Fonte Segoe UI Variable 12–13 px; ícones traço 1.5 px de 16 px.
- Sem bordas: separar áreas por tom.
- Manter o tema marrom/laranja atual como opção no editor de temas.

## 20. Sincronização (P2)

**Função:** favoritos, senhas e abas iguais em vários PCs.

**Como implementar:** fora do escopo agora; exige servidor e criptografia ponta a ponta. Alternativa barata: exportar/importar por arquivo cifrado.

---

## Ordem sugerida

1. Item 1 (escala) → item 2 + 3 (moldura). Sem isso, nada mais pode ser comparado.
2. Itens 4, 5, 6 (autocomplete).
3. Item 7 fase A (autofill nativo do WebView2).
4. Item 8 (extensões).
5. Itens 19, 10, 11, 12 (tema e abas).
6. Itens 15, 16, 18, 9, 13.
7. Itens 7 fase B, 14, 17, 20.

## Observações

- A afirmação "não há barra de status" da primeira comparação estava errada: ela existe no código, mas some no corte do item 1.

## Verificação no app real (2026-12-09)

Conferido no exe release, janela 1400x880 CSS a 1.5x, contra `docs/vivaldi-vault/img`. As capturas ficam fora do repo (mostram abas e histórico do perfil).

| Superfície | Diferença vista | Medida | Estado |
|---|---|---|---|
| Barra de endereço | Campo com a mesma cor da barra (`#202020`), sumia no estilo Vivaldi; no Vivaldi ele é mais escuro | `.omni` 3 níveis de cinza: antes 0, agora `#101010` sobre `#202020` | Igualado |
| Configurações | Item "Barra de endereço e busca" cortado sem reticências na coluna de 189 px | texto passava ~26 px da coluna | Igualado (reticências + dica com o nome inteiro) |
| Menu principal, menu da aba, painéis (histórico, favoritos, downloads), barra de status, página inicial | Sem diferença medida além das já listadas | n/a | Conferido |

## Menu principal e zoom (2026-12-09, modo simulado)

| Superfície | Antes | Agora | Estado |
|---|---|---|---|
| Menu principal (logo) | Lista plana de 17 itens | Arquivo, Editar, Exibir, Favoritos, Ferramentas, Janela, Ajuda, cada um com submenu (`mainmenu.js`). Todas as ações antigas seguem acessíveis. Topo sem ícones, texto a 48 px da borda, linhas de 28 px (medido na captura `31-menu-v.png`) | Igualado |
| Submenus | Sem teclado | Abrem ao passar o mouse e com Seta direita (primeiro item já marcado); Seta esquerda ou Esc fecham um nível, Esc de novo fecha o menu | Igualado |
| Zoom "Redefinir" | Já existia na barra de status, mas sem teste | Aparece só quando o zoom não é 100%, ao lado da régua, com dica; clique volta a 100% (teste `mainmenu.html`) | Igualado |


Ainda diferente:
- A captura do Vivaldi não mostra seta nos itens do topo (usa letras sublinhadas); mantivemos a seta para indicar o submenu.
- O menu do topo tem 208 px de largura (mínimo de 13 rem de todos os menus); o do Vivaldi mede ~127 px.
- Sem letras de atalho sublinhadas (Alt+letra).
- O menu de contexto da página é nativo (fora da UI) e a página inicial não tem o ícone de nuvem na barra de status.
- Conferido só no modo simulado; falta ver no exe real.
