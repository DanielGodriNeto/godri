# Godri and Vivaldi: feature comparison

Status: draft, based on `origin/main` at `765f6ac`. Performance is not compared yet: measurement is pending.

Legend: **Yes** = in the code and reachable by the user. **Partial** = in the code, with limits. **No** = not in the code.

Code references use paths relative to the repository root. Vivaldi facts come from the local reference `docs/VIVALDI-UI-REFERENCE.md` (research date 2026-12-09), which cites help.vivaldi.com pages. Vivaldi pages were not fetched again for this draft.

## Table

| Area | Godri | Vivaldi | Notes |
|---|---|---|---|
| Rendering engines | Yes: Chromium (WebView2) and Servo, chosen per site | No: Chromium only | Godri policy: Auto, Chromium or Servo (`app/src/settings.rs:154`, `app/src/router.rs:38`). Vivaldi is better here: one engine, full extension and site support. |
| Tab bar position | Partial: only in the web UI (`--webview-ui`). The default native UI always shows tabs on top | Yes: top, bottom, left, right | Web UI reads `tabPosition`: `app/ui/js/tabs.js:16`, options in `app/ui/js/settings.js:721`. No Rust code stores it. Native layout always uses `TabsPosition::Top` (`app/src/native_ui/layout.rs:70`, `app/src/native_ui/state.rs:270-279`), so the opt-in v4 shell does not apply it either (`layout/v4.rs:39` reads a value that is never set). |
| Tab stacks | No | Yes: compact, two-level, accordion; stack by host | Groups exist (`app/src/grouping.rs:168`, `app/src/tabs.rs:1785`), but not stacks as Vivaldi defines them. |
| Workspaces | Yes | Yes: icons, move tab, Ctrl+Shift+number | `app/src/workspace_rules.rs:6`, `:30`; `app/src/native_ui/shell_v4.rs:142`. |
| Pinned tabs | Yes | Yes | `app/src/tabs.rs:1752` `set_pinned`. |
| Tile tabs | Partial | Yes: tile all tabs | `app/src/tile.rs:87`, `app/src/tile_layouts.rs:43`. Tile layouts exist; scope vs Vivaldi not compared. |
| Private tabs | Yes | Yes | `app/src/tabs.rs:426` `open_private`; `Ctrl+Shift+N` at `app/src/shortcut_keys.rs:186`. |
| Reopen closed tab | Yes | Yes | `Ctrl+Shift+T` at `app/src/shortcut_keys.rs:188`; `app/src/closed.rs:6`. |
| Tab hibernation | Yes | Yes | `app/src/tabs.rs:1528` `hibernate`; `:1631` `hibernate_idle`; protections in `:1526-1527`. Memory numbers: pending. |
| Session restore | Yes | Yes | `app/src/session.rs:35`; setting `restore_session` default true (`app/src/settings.rs:270`). |
| Profiles | Yes: `--profile` flag | Yes | `app/src/profiles.rs:658`; `app/src/jumplist.rs:51-57`. Godri shares AI keys and the agent pipe between profiles (`docs/IPC.md`). |
| Address bar inline completion | Yes | Yes | `app/src/omnibox.rs:144` `inline_completion`; web UI at `app/ui/js/addressbar.js:192-199`. |
| Search suggestions | Yes, off by default | Yes | `app/src/suggest.rs:41`; setting `search_suggest` default false (`app/src/settings.rs:266`). |
| Command palette | Yes: Ctrl+K or F2 | Yes: F2 quick commands | `app/src/shortcut_keys.rs:204-205`. |
| Mouse gestures | Yes | Yes | `app/src/gesture.rs:46` `default_action`; rocker gesture at `:74`. |
| Ad and tracker blocking | Yes: lists downloaded at runtime | Yes: Off, Light, Strong, Aggressive per site | `app/src/blocker.rs:218`; lists in `app/src/filter_lists.rs:43-47`. |
| Passwords | Partial: CSV import to Windows Credential Manager; autofill through the Chromium engine only | Yes: built-in password manager | Autofill: `app/src/chromium_engine.rs:1085` `set_password_autofill`, `app/src/webview2_ext.rs:456`. No Servo password code found. Import: `app/src/import_browser.rs:345` (needs consent), `app/src/secret_store.rs:180`. Whether imported passwords reach the Chromium vault: not verified. No Godri password manager UI found. Vivaldi details: not verified in the reference. |
| Import from other browsers | Partial: preferences, extensions, passwords (CSV), cookies | Not compared | Browser list: `app/src/import_browser.rs:21-24` (Vivaldi, Chrome, Edge, Brave). Scope per browser not confirmed. |
| Extensions | Partial: Chromium engine only (WebView2 profile API) | Yes | Install and run: `app/src/ext_profile.rs:70-77` (`ProfileAddBrowserExtension`), `app/src/extensions.rs:697`, `app/src/ext_install.rs`; settings `app/ui/js/settings.js:382-388`. Servo sites: no extension code found in `app/src/servo_engine.rs` or `app/src/servo_fallback.rs`, so extensions are not available there (search result; not verified at runtime). |
| Picture in picture | Partial: Chromium only | Not compared | `app/src/pip.rs:30` `refusal`; test at `:160-161` confirms Servo is refused. |
| Installed web apps (PWA) | Partial: install only | Not compared | `app/src/pwa.rs:380`, `:446`. No list or removal screen; no Start Menu entry (per README). |
| Downloads | Yes: parallel segmented download | Yes: downloads panel | `app/src/download_accel.rs:787`. |
| Translation | Yes | Yes | `app/src/translate.rs:157`. |
| Reader mode | Yes | Yes: reading list | `app/src/reader.rs:80`; `Ctrl+Shift+L` at `app/src/shortcut_keys.rs:230`. |
| Notes | Yes | Yes | `app/src/notes.rs:26`. |
| Feeds (RSS) | Yes | Yes | `app/src/feeds.rs:51`, `:100`. |
| Web panels | Yes | Yes | `app/src/webpanels.rs:54`, `:83`. |
| AI assistant and agent CLI | Yes | No: not in the reference | `app/src/agent/` exists. Vivaldi AI features: not verified. |
| Clear data on close | Yes | Yes | `app/src/clear_on_close.rs:38`. |
| Start page | Yes: speed dials, widgets | Yes: speed dials, widgets (calendar, mail, tasks) | Godri widgets: `app/src/native_ui/startpage.rs`. |
| Mail, calendar, contacts | No | Yes, when enabled | Vivaldi section 5.8 of the reference: "não verificado" for details. |
| Sync across devices | No | Yes | No sync code in `app/src`. |
| Built-in screenshot and page tools | Yes: screenshot, PDF, DevTools | Yes | `app/src/capture.rs:69`, `app/src/print.rs:51`, `app/src/devtools.rs:16`. |
| Custom CSS and JS (mods) | Yes | Yes: themes and mods | `app/ui/js/mods.js`. |
| Default browser registration | Yes: only on explicit click, HKCU | Yes | `app/src/default_browser.rs:55`, `:172`. |
| Performance (speed, memory) | Pending | Pending | No numbers in this draft. Measurement not yet run. |

## Where Vivaldi is better today

- Mail, calendar, contacts, and sync: Godri has none.
- Tab stacks in several modes: Godri has groups, not Vivaldi-style stacks.
- Extensions: Vivaldi runs them on one engine. Godri has two engines, and Servo limits apply.
- Passwords: Vivaldi has a password manager. Godri relies on the engine vault and has no manager UI.
- Per-site blocking levels: Vivaldi offers four levels per site.
- Maturity: Vivaldi is a shipped product with a larger user base.

## Where Godri is different

- Two engines: Chromium and Servo, routed per site.
- Native Win32 UI with a web UI fallback (`--webview-ui`, `app/src/main.rs:382`).
- Built-in AI assistant and agent CLI (`app/src/agent/`).
- Parallel segmented downloads (`app/src/download_accel.rs`).
- Source code is public (repository), with no telemetry code confirmed in this draft.

## Modes

- Default: native UI (`app/src/main.rs:381`). Tabs on top only.
- Optional v4 shell: set `GODRI_UI_V4=1` (`app/src/native_ui/view.rs:24`). Tab position is not applied (see table).
- Web UI: `--webview-ui` or `GODRI_WEBVIEW_UI`. Tab position is applied here.

## Open items

- Whether imported passwords reach the Chromium vault: not verified.
- Runtime behavior of extensions on Servo sites: not verified.
- Vivaldi: fetch help.vivaldi.com pages again and add the consultation date.
- Performance: run the measurement and add numbers with method and date.

---

# Godri e Vivaldi: comparação de recursos

Status: rascunho, base `origin/main` em `765f6ac`. Desempenho ainda não é comparado: a medição está pendente.

Legenda: **Sim** = está no código e o usuário alcança. **Parcial** = está no código, com limites. **Não** = não está no código.

As referências de código usam caminhos relativos à raiz do repositório. Os fatos do Vivaldi vêm da referência local `docs/VIVALDI-UI-REFERENCE.md` (pesquisa em 2026-12-09), que cita páginas de help.vivaldi.com. As páginas do Vivaldi não foram buscadas de novo neste rascunho.

## Tabela

| Área | Godri | Vivaldi | Notas |
|---|---|---|---|
| Motores de renderização | Sim: Chromium (WebView2) e Servo, escolhidos por site | Não: só Chromium | Política do Godri: Auto, Chromium ou Servo (`app/src/settings.rs:154`, `app/src/router.rs:38`). O Vivaldi é melhor aqui: um motor, suporte completo a extensões e sites. |
| Posição da barra de abas | Parcial: só na interface web (`--webview-ui`). A interface nativa padrão mostra as abas no topo | Sim: topo, embaixo, esquerda, direita | A interface web lê `tabPosition`: `app/ui/js/tabs.js:16`; opções em `app/ui/js/settings.js:721`. Nenhum código Rust guarda o valor. O layout nativo usa sempre `TabsPosition::Top` (`app/src/native_ui/layout.rs:70`, `app/src/native_ui/state.rs:270-279`), então o modo v4 opcional também não aplica (`layout/v4.rs:39` lê um valor que nunca é definido). |
| Pilhas de abas | Não | Sim: compacta, dois níveis, acordeão; empilhar por host | Há grupos (`app/src/grouping.rs:168`, `app/src/tabs.rs:1785`), mas não pilhas como o Vivaldi define. |
| Espaços de trabalho | Sim | Sim: ícones, mover aba, Ctrl+Shift+número | `app/src/workspace_rules.rs:6`, `:30`; `app/src/native_ui/shell_v4.rs:142`. |
| Abas fixadas | Sim | Sim | `app/src/tabs.rs:1752` `set_pinned`. |
| Lado a lado (tile) | Parcial | Sim: juntar todas as abas | `app/src/tile.rs:87`, `app/src/tile_layouts.rs:43`. O escopo em relação ao Vivaldi não foi comparado. |
| Abas privadas | Sim | Sim | `app/src/tabs.rs:426` `open_private`; `Ctrl+Shift+N` em `app/src/shortcut_keys.rs:186`. |
| Reabrir aba fechada | Sim | Sim | `Ctrl+Shift+T` em `app/src/shortcut_keys.rs:188`; `app/src/closed.rs:6`. |
| Hibernação de abas | Sim | Sim | `app/src/tabs.rs:1528` `hibernate`; `:1631` `hibernate_idle`; proteções em `:1526-1527`. Números de memória: pendentes. |
| Restaurar sessão | Sim | Sim | `app/src/session.rs:35`; configuração `restore_session` padrão verdadeiro (`app/src/settings.rs:270`). |
| Perfis | Sim: flag `--profile` | Sim | `app/src/profiles.rs:658`; `app/src/jumplist.rs:51-57`. O Godri compartilha chaves de IA e o canal do agente entre perfis (`docs/IPC.md`). |
| Autocompletar na barra de endereço | Sim | Sim | `app/src/omnibox.rs:144` `inline_completion`; interface web em `app/ui/js/addressbar.js:192-199`. |
| Sugestões de busca | Sim, desligado por padrão | Sim | `app/src/suggest.rs:41`; configuração `search_suggest` padrão falso (`app/src/settings.rs:266`). |
| Paleta de comandos | Sim: Ctrl+K ou F2 | Sim: F2 comandos rápidos | `app/src/shortcut_keys.rs:204-205`. |
| Gestos do mouse | Sim | Sim | `app/src/gesture.rs:46` `default_action`; gesto de balanço em `:74`. |
| Bloqueio de anúncios e rastreadores | Sim: listas baixadas em tempo de execução | Sim: Desligado, Leve, Forte, Agressivo por site | `app/src/blocker.rs:218`; listas em `app/src/filter_lists.rs:43-47`. |
| Senhas | Parcial: importação CSV para o Gerenciador de Credenciais do Windows; preenchimento só pelo motor Chromium | Sim: gerenciador de senhas embutido | Preenchimento: `app/src/chromium_engine.rs:1085` `set_password_autofill`, `app/src/webview2_ext.rs:456`. Não há código de senha no Servo. Importação: `app/src/import_browser.rs:345` (exige consentimento), `app/src/secret_store.rs:180`. Se as senhas importadas entram no cofre do Chromium: não verificado. Não há tela de gerenciador de senhas do Godri. Detalhes do Vivaldi: não verificados na referência. |
| Importar de outros navegadores | Parcial: preferências, extensões, senhas (CSV), cookies | Não comparado | Lista de navegadores: `app/src/import_browser.rs:21-24` (Vivaldi, Chrome, Edge, Brave). Escopo por navegador não confirmado. |
| Extensões | Parcial: só no motor Chromium (API de perfil do WebView2) | Sim | Instalar e rodar: `app/src/ext_profile.rs:70-77` (`ProfileAddBrowserExtension`), `app/src/extensions.rs:697`, `app/src/ext_install.rs`; configurações `app/ui/js/settings.js:382-388`. Sites do Servo: não há código de extensão em `app/src/servo_engine.rs` nem em `app/src/servo_fallback.rs`, então não há extensões nesses sites (resultado de busca; não testado em execução). |
| Imagem em imagem | Parcial: só Chromium | Não comparado | `app/src/pip.rs:30` `refusal`; o teste em `:160-161` confirma que o Servo é recusado. |
| Apps web instalados (PWA) | Parcial: só instalar | Não comparado | `app/src/pwa.rs:380`, `:446`. Sem lista nem remoção; sem entrada no Menu Iniciar (segundo o README). |
| Downloads | Sim: download segmentado em paralelo | Sim: painel de downloads | `app/src/download_accel.rs:787`. |
| Tradução | Sim | Sim | `app/src/translate.rs:157`. |
| Modo leitura | Sim | Sim: lista de leitura | `app/src/reader.rs:80`; `Ctrl+Shift+L` em `app/src/shortcut_keys.rs:230`. |
| Notas | Sim | Sim | `app/src/notes.rs:26`. |
| Feeds (RSS) | Sim | Sim | `app/src/feeds.rs:51`, `:100`. |
| Painéis web | Sim | Sim | `app/src/webpanels.rs:54`, `:83`. |
| Assistente de IA e CLI de agente | Sim | Não: fora da referência | Existe `app/src/agent/`. Recursos de IA do Vivaldi: não verificados. |
| Limpar dados ao fechar | Sim | Sim | `app/src/clear_on_close.rs:38`. |
| Página inicial | Sim: atalhos, widgets | Sim: atalhos, widgets (calendário, e-mail, tarefas) | Widgets do Godri: `app/src/native_ui/startpage.rs`. |
| E-mail, calendário, contatos | Não | Sim, quando ativados | Seção 5.8 da referência: detalhes "não verificado". |
| Sincronização entre dispositivos | Não | Sim | Sem código de sincronização em `app/src`. |
| Captura, PDF e DevTools | Sim | Sim | `app/src/capture.rs:69`, `app/src/print.rs:51`, `app/src/devtools.rs:16`. |
| CSS e JS personalizados (mods) | Sim | Sim: temas e mods | `app/ui/js/mods.js`. |
| Navegador padrão | Sim: só com clique explícito, HKCU | Sim | `app/src/default_browser.rs:55`, `:172`. |
| Desempenho (velocidade, memória) | Pendente | Pendente | Sem números neste rascunho. Medição ainda não feita. |

## Onde o Vivaldi é melhor hoje

- E-mail, calendário, contatos e sincronização: o Godri não tem.
- Pilhas de abas em vários modos: o Godri tem grupos, não pilhas no estilo Vivaldi.
- Extensões: o Vivaldi roda em um motor só. O Godri tem dois motores, e o Servo tem limites.
- Senhas: o Vivaldi tem gerenciador. O Godri usa o cofre do motor e não tem tela de gerenciador.
- Bloqueio por site com quatro níveis.
- Maturidade: o Vivaldi é produto pronto, com mais usuários.

## Onde o Godri é diferente

- Dois motores, Chromium e Servo, escolhidos por site.
- Interface nativa Win32 com alternativa em web (`--webview-ui`, `app/src/main.rs:382`).
- Assistente de IA e CLI de agente embutidos (`app/src/agent/`).
- Downloads segmentados em paralelo (`app/src/download_accel.rs`).
- Código-fonte público no repositório. Não foi confirmado código de telemetria neste rascunho.

## Modos

- Padrão: interface nativa (`app/src/main.rs:381`). Abas só no topo.
- Modo v4 opcional: defina `GODRI_UI_V4=1` (`app/src/native_ui/view.rs:24`). A posição das abas não é aplicada (ver tabela).
- Interface web: `--webview-ui` ou `GODRI_WEBVIEW_UI`. A posição das abas é aplicada aqui.

## Pendências

- Se as senhas importadas entram no cofre do Chromium: não verificado.
- Comportamento real de extensões em sites do Servo: não verificado.
- Vivaldi: buscar de novo as páginas de help.vivaldi.com e registrar a data da consulta.
- Desempenho: rodar a medição e registrar números com método e data.
