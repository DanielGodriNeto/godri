# Especificação: privacidade e abas privadas

## abas-privadas
Hoje `Tab.private` (app/src/tabs.rs:75) é sempre `false` e `Tabs::assistant_tab` (tabs.rs:952) tem o ponto onde a marca será lida.

Modelo: aba privada = aba Chromium num perfil WebView2 em memória (`IsInPrivateModeEnabled` do `ICoreWebView2ControllerOptions`; confirmar na versão do `webview2-com` 0.39 e do wry 0.58, que pode exigir criar o controller por `webview2_ext.rs`). Servo não guarda nada em disco, mas compartilha cookies em memória entre abas; aba privada no Servo recebe um contexto novo ou vai para o Chromium.

```mermaid
flowchart TD
  N[Nova aba privada] --> E{engine}
  E -->|Chromium| I[controller InPrivate]
  E -->|Servo| F[Chromium InPrivate]
  I --> X[Exclusões]
  X --> X1[sem histórico, library, omnibox]
  X --> X2[sem session.json e saved_sessions]
  X --> X3[sem reuse.rs, grouping.rs, thumbs]
  X --> X4[sem sugestões de busca remotas]
  X --> X5[assistente e agente só com consentimento]
  X --> X6[ao fechar a última: nada fica no disco]
```

Onde ler a marca (lista que o subagente deve percorrer com o codegraph): `library.rs` (histórico), `omnibox.rs`, `session.rs`, `saved_sessions.rs`, `reuse.rs`, `grouping.rs`, `suggest.rs`, `downloads.rs` (aviso, o arquivo continua no disco), `closed.rs` (reabrir aba fechada), `thumbs.js`, `assistant.rs`.

## clear-on-close
Código: `clear_on_close.rs` (plano, marcador `pending-clear.json`, arquivos), `clear_run.rs` (`clear_engine_blocking`), saída em `main.rs`. Lacunas: popups do WebView2 (`NewWindowRequested` sem tratamento), DevTools soltos e janelas de extensões não passam por `Tabs`, então sobrevivem ao fechamento das views; "dados de sites" também apaga o `localStorage` da UI (temas, fundo, layout), porque o WebView2 limpa o perfil todo.

Solução do `ui-state-to-core`: a UI grava o que quer manter em `ui-state.json` (Rust, `store::save`) e relê na partida; o `localStorage` vira cache. Mantém a origem `tandem.localhost` e o prefixo `tandem.` (ver HANDOFF) e deixa a origem trocável no futuro.

## bloqueador
`blocker.rs`, `filter_lists.rs`, `list_rules.rs`, `cosmetic.rs`, `scriptlets*.rs`. O cache serializado (8 MB, `engine_cache_timing`) é lido sem verificação do flatbuffer pelo adblock 0.13.6: quem escreve em `%APPDATA%` injeta regras. Correção: gravar um selo (SHA-256 do cache + versão do adblock + hash das listas) num arquivo separado com o mesmo ACL e recusar cache sem selo.
