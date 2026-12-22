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
Codigo: `clear_on_close.rs` (plano, matriz de armazenamento por origem, marcador `pending-clear.json`, arquivos, limpeza de extensoes), `clear_run.rs` (`clear_engine_blocking`), saida em `main.rs`, opcoes em `settings.rs` e na UI.

Matriz de armazenamentos por origem (`Plan::clears`, `Origin`, `StorageKind`):

| Origem | cookies | cache | history | siteData | permissions | extensions |
|---|---|---|---|---|---|---|
| normal, popups, DevTools | `cookies` | `cache` | `history` | `siteData` | `permissions` | nao |
| extensoes | `extensions` | `extensions` | nao | `extensions` | nao | `extensions` |
| UI (`http://tandem.localhost/`) | nao | nao | nao | nao | nao | nao |
| desconhecida | nao | nao | nao | nao | nao | nao |

- Popups de paginas sao negados no `NewWindowRequested` e viram aba normal; DevTools fecha com a aba; ambos usam o mesmo perfil padrao e entram nos tipos do `ClearBrowsingData`.
- A origem da UI (`tandem.localhost`, correspondencia exata) fica de fora: antes de limpar `siteData`, o `localStorage` da UI e lido (`UI_SNAPSHOT_JS`) e restaurado depois que o WebView2 termina (`ui_storage_restore_script`). Temas, fundo e layout continuam.
- A opcao separada `extensions` limpa so o armazenamento das extensoes: `Local Extension Settings`, `Sync Extension Settings`, `Extension State`, `Extension Rules`, `Extension Activity` e entradas `chrome-extension_`/`edge-extension_` em `IndexedDB`, dentro do perfil `EBWebView\Default` (ou `Profile N`) do proprio Godri. O perfil e validado contra a pasta de dados do WebView2 do app antes de qualquer remocao; nunca apaga a pasta do perfil, dados de sites, a origem da UI, pastas desconhecidas nem outro perfil.
- Se o WebView2 nao terminar ou o perfil nao for o esperado, a limpeza falha, o marcador `pending-clear.json` fica e a proxima abertura tenta de novo antes de restaurar a sessao.

Solucao do `ui-state-to-core` (issue #29): a UI grava o que quer manter em `ui-state.json` (Rust, `store::save`) e rele na partida; o `localStorage` vira cache. Mantem a origem `tandem.localhost` e o prefixo `tandem.` (ver HANDOFF) e deixa a origem trocavel no futuro.

## bloqueador
`blocker.rs`, `filter_lists.rs`, `list_rules.rs`, `cosmetic.rs`, `scriptlets*.rs`. O cache serializado (8 MB, `engine_cache_timing`) é lido sem verificação do flatbuffer pelo adblock 0.13.6: quem escreve em `%APPDATA%` injeta regras. Correção: gravar um selo (SHA-256 do cache + versão do adblock + hash das listas) num arquivo separado com o mesmo ACL e recusar cache sem selo.

### avisos de cookies
`cookie_banners.rs` usa o mesmo motor cosmético do bloqueador (`cosmetic::inject_script` e `blocker::hiding_css`), com uma lista pequena de seletores conhecidos em `app/ui/assets/cookie-selectors.txt`. Aplica-se em abas normais (Chromium e Servo) mesmo com o bloqueador desligado. A opção global `hideCookieNotices` fica ligada por padrão e pode ser desligada por site no menu de ações do site (`site_pref.hide_cookie_notices`, guardado em `site_prefs.json`). O CSS também restaura `html, body { overflow: auto !important }` para a página voltar a rolar quando o aviso some. Limite: esconder não é recusar; nada é clicado e o site pode considerar o cookie aceito por omissão.
