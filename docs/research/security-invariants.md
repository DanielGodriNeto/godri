# Invariantes de segurança e ciclo de vida (issues #118, #119, #121, #122)

Mapeamento das invariantes implícitas, contraexemplos encontrados e lacunas residuais no núcleo do Godri. Verificado com geradores determinísticos baseados em SplitMix64 (`app/src/proptest.rs`) executados via `cargo test --release -p godri`.

## 1. Isolamento de abas privadas e de agente (#118)

| Invariante | Onde vive | Propriedade testada |
|---|---|---|
| Histórico nunca grava visitas de abas privadas ou de agente | `tabs.rs` (`refresh_tab`), `commands.rs` (`typed_dirty`), `library.rs` (`is_recordable`, `record_visit`) | `tabs::invariants::prop_private_and_agent_tabs_never_emit_history_events` |
| Sessão e sessões salvas nunca vazam abas privadas/agente nem workspace `Agentes` | `tabs.rs` (`session_of`), `saved_sessions.rs` (`clean`, `scoped`) | `tabs::invariants::prop_session_never_leaks_private_or_agent_tabs` |
| Pilha de reabertura, layouts de tile, miniaturas, zoom por site, agrupamento e cookies não persistem/vazam abas privadas | `tabs.rs` (`closed_entry`, `layout_urls`, `may_thumbnail`, `may_remember_site`, `teaches_grouping`, `carried_cookies`, `child_is_private`, `engine_for`, `role_of`) | `tabs::invariants::prop_private_tabs_never_feed_reopen_layout_thumbs_cookies_or_grouping` |
| Modelo de reúso (`Reuse`) nunca aprende com abas privadas ou de agente | `tabs.rs` (`note_switch_between`), `reuse.rs` | `tabs::invariants::prop_reuse_zoom_and_hibernation_respect_isolation` |
| Abas privadas/agente nunca são hibernadas; zoom de agente nunca é alterado por `SitePrefs` | `tabs.rs` (`candidate_of`, `may_unload`, `apply_site_zoom`), `hibernate.rs` (`plan`) | `tabs::invariants::prop_reuse_zoom_and_hibernation_respect_isolation` |
| Workspace `Agentes` só é endereçável com marca `agent` criada pelo navegador | `agent/rules.rs` (`addressable`) | `tabs::invariants::prop_agent_workspace_addressable_is_exact_and_tab_policy_stays_in_bounds` |

### Contraexemplo corrigido (#118 / #121)
- **`Tabs::unload` permitia hibernação direta de aba do agente:** `candidate_of` marcava abas `agent` como protegidas contra `free_memory` e `hibernate_idle`, mas `Tabs::unload` checava apenas `!tab.persists()`, deixando `Tabs::hibernate(id)` descarregar uma aba de agente em segundo plano. Corrigido extraindo `may_unload` com `tab.agent.is_none()`.

## 2. Ciclo de vida de abas e seleção de motor (#121)

| Invariante | Onde vive | Propriedade testada |
|---|---|---|
| Índice ativo após fechar ou inserir aba permanece dentro dos limites válidos; abas fixadas nunca recebem inserção antes do fim | `tab_policy.rs` (`active_after_close`, `insert_index`) | `tabs::invariants::prop_agent_workspace_addressable_is_exact_and_tab_policy_stays_in_bounds` |
| Pilha de abas fechadas respeita teto de 20 itens em LIFO | `closed.rs` (`ClosedStack`) | `tabs::invariants::prop_agent_workspace_addressable_is_exact_and_tab_policy_stays_in_bounds` |
| Limite `agentMaxTabs` fica sempre contido em `1..=32` (padrão 8) | `settings.rs` (`agent_max_tabs`) | `proptest_agent::prop_agent_max_tabs_and_router_engine_policy_invariants` |
| Política de motor e reescrita canônica `tandem://` -> `godri://` | `router.rs` (`pick_engine`, `to_url`), `tab_meta.rs` (`canonical_internal`) | `proptest_agent::prop_agent_max_tabs_and_router_engine_policy_invariants` |
| Abas privadas e de agente rodam sempre em Chromium; `swap_engine` ignora ambas | `tabs.rs` (`engine_for`, `ensure_engine`, `swap_engine`) | `tabs::invariants::prop_private_tabs_never_feed_reopen_layout_thumbs_cookies_or_grouping` |

## 3. Rede (`net_guard`), IPC gate, proxy e Obscura (#119)

| Invariante | Onde vive | Propriedade testada |
|---|---|---|
| Classificação IPv4/IPv6 consistente entre `::ffff:a.b.c.d`, NAT64 `64:ff9b::/96`, 6to4 `2002::/16` e recusa de faixas não públicas | `net_guard.rs` (`is_public_ip`) | `proptest_net::prop_net_guard_ipv4_and_ipv6_consistency` |
| `resolve_public` aceita somente listas não vazias onde todos os IPs são públicos | `net_guard.rs` (`resolve_public`) | `proptest_net::prop_resolve_public_accepts_only_when_every_ip_is_public` |
| SSRF por literais alternativos (`127.1`, `2130706433`, `0x7f.0.0.1`, `127.0.0.1.`, `[::ffff:127.0.0.1]`), userinfo `@` e esquemas perigosos recusados | `agent/rules.rs`, `agent/proto.rs`, `feeds.rs`, `https_only.rs` | `proptest_net::prop_url_guards_refuse_ssrf_schemes_userinfo_and_local_hosts` |
| Origem estrangeira nunca passa `ipc_gate::admit`; `ui_origin_ok` aceita somente `http://tandem.localhost[:80]` sem `@`; `lookup` bloqueia traversal | `ipc_gate.rs`, `protocol.rs` | `proptest_net::prop_ipc_gate_refuses_all_foreign_origins_and_ui_origin_is_strict`, `protocol::tests::prop_lookup_only_returns_exact_embedded_files` |
| `Proxy::parse` nunca emite espaços, controles, aspas, `@`, caminhos ou segundo argumento | `net_proxy.rs` (`Proxy::parse`, `NetProxy`) | `proptest_net::prop_proxy_parse_never_emits_injectable_cli_arguments` |
| Caps de linha (64 KB), 3 strikes, sentinela de ociosidade (`u64::MAX`) e comparação constante de token | `agent/pipe.rs`, `agent/token.rs` | `proptest_net::prop_pipe_caps_strikes_idle_and_token_ct_eq` |
| Limites do Obscura: tamanho de tarefa, não vazamento de caminhos do pin, espaçamento por domínio registrável (PSL), travas de hash/caminho do binário, consentimento versionado, limite de resposta HTTP/chunked (4 MiB) e allowlist de `research` | `obscura/{mod,rate,pin,consent,mcp,research}.rs` | `obscura::*::tests::prop_*` |

### Contraexemplos corrigidos (#119)
- **`allows_navigation` permitia redirecionamento para esquemas não-HTTP (`file://`, `javascript:`, `data:`, `godri://`, `tandem://`, `edge://`):** `is_blocked_url` retornava `false` para qualquer esquema diferente de `http`/`https`, e `allows_navigation` era apenas `!is_blocked_url`. Corrigido em `app/src/agent/rules.rs` restringindo `allows_navigation` a `http`/`https` (não bloqueados), `about:blank` e `chrome-error:`.
- **Bypass de IP literal com ponto final em `is_local_name` / `is_public_name`:** domínios normalizados sem ponto final agora também checam `parse::<IpAddr>()` em `agent/rules.rs` (`is_local_name`) e `feeds.rs` (`is_public_name`).
- **Faixas IPv6 de benchmarking e documentação RFC 9637 aceitas por `net_guard`:** `public_v6` agora bloqueia `2001:2::/48` e `3fff::/20` em coerência com `public_v4`.

## 4. Segurança do agente IA (#122)

| Invariante | Onde vive | Propriedade testada |
|---|---|---|
| Detecção de campos de senha/cartão resiste a acentos NFC/NFD, caixa e separadores | `agent/rules.rs` (`fold`, `sensitive_kind`, `refuse_type`) | `proptest_agent::prop_sensitive_field_folding_and_refusal_resist_obfuscation` |
| Cliques recusam esquemas perigosos/externos mesmo com espaços/controles e comparam domínio registrável via PSL | `agent/guard.rs` (`refused_link`, `classify_click`, `same_site`, `TaskSites`) | `proptest_agent::prop_agent_click_and_task_sites_enforce_psl_and_scheme_safety` |
| `eval` fixa `host`, restaura descritores no `finally`, recusa host vazio/`-` e `wrap_untrusted` impede forjar delimitadores | `agent/script.rs`, `agent/guard.rs` | `proptest_agent::prop_eval_guard_wrap_untrusted_and_obfuscation_boundaries` |
| Handoff preserva primeiro motivo; `resume` libera só o par `(code, href)` exato e qualquer troca de fragment/path rearma tudo | `tabs/agent.rs` (`AgentTab`) | `proptest_agent::prop_agent_tab_handoff_and_resume_rearm_invariants` |

### Contraexemplos corrigidos (#122)
- **`same_site` e `TaskSites` tratavam domínios PSL multi-nível de terceiros como mesmo site:** a função manual `registrable` em `agent/guard.rs` conhecia apenas 7 sufixos de 2 letras, tratando `evil.github.io` vs `victim.github.io`, `evil.pages.dev` vs `victim.pages.dev` e `evil.jus.br` vs `stf.jus.br` como `same_site == true`. Corrigido usando `psl::domain`.
- **`refused_link` falhava com whitespace/controles e permitia esquemas externos do Windows:** strings como `" javascript:alert(1)"`, `"java\tscript:..."`, `ms-msdt:`, `search-ms:`, `ftp://`, `smb://` passavam por `refused_link` (e `page_host == "-"` resultava em `Allow`). Corrigido higienizando controles/espaços e adotando allowlist (`http`, `https`, `mailto`, ou caminho relativo sem esquema).

## 5. Lacunas arquiteturais abertas (candidatas a novas issues)

1. **`reads_secrets` e guarda em runtime do `script::eval` diante de ofuscação e APIs assíncronas (`app/src/agent/guard.rs`, `app/src/agent/script.rs`):**
   - `reads_secrets` usa busca literal em minúsculas (`"cookie"`, `"localstorage"`, `"sessionstorage"`, `"indexeddb"`). Ofuscações como `document['coo'+'kie']`, escapes `\u0063ookie` ou `atob` passam sem o aviso extra na caixa do `eval`.
   - A guarda síncrona em `script::eval` cobre `indexedDB` e `caches` (#12), mas não cobre `new FormData(form)` (leitura de valor fora do getter de protótipo), `Element.prototype.setAttributeNS`, timers/promessas pós-`finally`, nem novos `<iframe>` de mesma origem. A segurança principal do `eval` segue dependendo da confirmação explícita do usuário mostrando o código.
2. **`script::type_find` omite `ariaLabel` e `placeholder` (`app/src/agent/script.rs:116-118`):**
   - `ElementFacts` declara `aria_label` e `placeholder`, mas o JSON de `type_find` não os envia; assim, campos identificados apenas por `aria-label` ou `placeholder` só são barrados na segunda etapa (`type_apply` via `sensitive_fn`), não na primeira (`refuse_type`).
3. **`vet_page` / `confirm_location` não valida `TaskSites` após redirecionamento público (`app/src/agent/mod.rs:218-236`):**
   - `confirm_location` chama `confirm_site` (DNS + checagem de cookies), mas não consulta `TaskSites`. Um redirecionamento para domínio público sem cookies não dispara pergunta nem quarentena (relacionado à #97 / `docs/research/ai-guard-restante.md`).
4. **`obscura::research::Session::open` não executa `net_guard::resolve_public` nem proxy validador (`app/src/obscura/research.rs`):**
   - `check_url` valida apenas o texto/literal da URL; resolução DNS pré-navegação (`resolve_public`) e validação de redirecionamentos do processo auxiliar `obscura.exe` permanecem pendentes (documentado em `docs/issues/security.md#obscura-helper`).
5. **Divergência menor entre `settings.js` (`PROXY_RE`) e `settings.rs` (`is_host_name`) para proxy manual:**
   - `is_host_name` aceita hífen inicial (`--no-sandbox:80`) e pontos duplos (`a..b:80`), enquanto `PROXY_RE` na UI exige `[a-z0-9]` inicial. Como `chromium_arg` prefixa `--proxy-server=http://` sem espaços, não há injeção de flag extra, mas alinhar a validação evita divergência UI/núcleo.
