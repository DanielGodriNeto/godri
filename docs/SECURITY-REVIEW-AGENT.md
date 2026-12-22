# Security review: AI agent mode (commits 9ed79c4..3c6048b)

Read-only review by reading code and the wry 0.58.2 source; nothing was built or run. Threat model: a prompt-injected agent or any same-user process holding the token, driving tabs that share the user's real logins.

## Verified OK
- Pipe: `PIPE_REJECT_REMOTE_CLIENTS` is 0x8 (winsec.rs:216); DACL `D:P(A;;GA;;;<user SID>)` protected, no SYSTEM/Admins/Everyone (winsec.rs:158); first instance claims the name (winsec.rs:221); a listening instance always exists, so there is no re-creation gap.
- Token: 32 bytes from BCryptGenRandom (winsec.rs:105); file created CREATE_NEW with the same DACL (winsec.rs:200-209); length-safe constant-time compare (token.rs:22); never in argv, logs or Debug (Envelope/Cmd have no Debug); CLI reads it from the file only.
- Scope: `addressable()` needs the `agent` flag set only by `agent_open` plus workspace "Agentes" (tabs/agent.rs:31). Tab ids never reuse (`next_id`). `set_workspace` refuses agent tabs and the target "Agentes"; restore maps "Agentes" to "Geral"; sessions skip agent tabs; reopened closed tabs are plain. The scope check happens on every op via `agent_engine`, so a tab moved out mid-command is dropped.
- URL scheme: `check_url` only allows http/https with a host (proto.rs:163); `file:`, `javascript:`, `godri:`, `about:`, `data:` are rejected. Selectors/text/js reach the page as `serde_json` string literals (script.rs:8), no raw splicing; the nonce is numeric.
- Web pages cannot reach the pipe or the UI IPC: content WebViews have no `with_ipc_handler` (wry registers WebMessageReceived only when a handler exists, webview2/mod.rs:525); UI renders agent text through `createTextNode` (dom.js), no innerHTML; `agent_resume`/`agent_stop` exist only on the UI IPC.
- "Parar IA": `revoked` is checked before the token on every line (mod.rs:85), the token file is rotated, the pipe is stopped. Existing connections just get `revoked`.
- Log: fixed 4-field entry, control chars stripped, host only (no path, query or userinfo); 1 MB rotation.
- Downloads from agent tabs: handler returns false (cancel) unless the MessageBox answer is Yes; default button No.

## Findings

### F1 High (design): `eval`/`click` + shared profile defeat every safeguard
mod.rs:102-120, exec.rs:91, script.rs:27.
Handoff, type refusal and payment detection are heuristics on `input[type=password]`, card inputs and a few URL words. They are checked only before a command. A logged-in site shows none of them: `open https://bank.example/` then `eval fetch('/api/transfer',{method:'POST',credentials:'include',...})` runs with the user's session, no handoff. `eval` can also set a password/card field's `.value` (type refusal bypass), read `document.cookie`/localStorage, and use BroadcastChannel or localStorage to reach the user's own open tabs of the same origin, so "user tabs are invisible" holds only at tab level, not origin level. `open`/`goto` also reach `http://localhost`, 192.168.x (router admin, dev servers) with the user's cookies. Agent mode starts on every launch with no opt-in, and the token file is readable by any same-user process.
Fix (minimal, in order): (1) opt-in setting, default off, that starts the pipe; (2) `eval` disabled unless a second setting is on, or confirm via `winsec::confirm` per host; (3) on first agent visit to an origin where `cookies_for_url` is non-empty, ask the human (same dialog as downloads) and remember per run; (4) reject loopback/private/link-local hosts in `check_url` unless allowlisted.

### F2 Medium: "Devolver para a IA" turns off all detectors for the page, and the key survives SPA navigation
exec.rs:154-160 (resumed check runs before `is_payment_page` and `detect()`), tabs/agent.rs:86-100.
After a human resume, `agent_resumed_here` returns true while `page_key(url)` is unchanged, so password, card, captcha and payment checks are skipped, not only the one the human handled. `tab.url` changes only on real page loads, so a pushState/hash-router SPA can reach a payment or card form with the same stored URL and stay unchecked until a full navigation. Example: human solves a captcha on a checkout page, hands back, agent then types into card fields.
Fix: store the reason code in `resumed` and suppress only that code; in the detect script also return `location.href` and compare it with the resumed key (clear on mismatch).

### F3 Medium: detection and refusal are too narrow (and the user is Brazilian)
rules.rs:32,54-78, script.rs:78-86.
Not caught: login fields rendered as `type=text` (show-password toggle, `autocomplete=current-password|new-password|one-time-code`, names like senha/pwd/otp); card fields without `cc-*` autocomplete (cartao, numero_cartao, validade, card with no hint list match); fields in iframes or shadow DOM (`querySelector` on the top document only); payment pages such as /cart, /billing, /finalizar, /compra, paypal/stripe/mercadopago/pagseguro hosts. Only checkout/payment/pay words in the path or first host label count.
Fix: extend CARD_HINTS and add PASSWORD_HINTS plus the autocomplete tokens in `refuse_type` and `detect()`; extend segments/hosts; document the iframe gap as a hard limit.

### F4 Medium: agent-controlled text in trusted chrome plus focus steal
agentbar.js:14, tabs/agent.rs:74-82, exec.rs:120-127.
`handoff <id> <reason>` accepts any 200-char string and shows it as "A IA precisa de você: ..." while `select(id)` forces the agent tab to the front. A prompt-injected agent can write "Digite sua senha do banco aqui" over a fake login it drew with `eval`, or switch the active tab mid-typing so keystrokes go to an attacker page. No throttle, and it can overwrite the reason of an already waiting tab.
Fix: show the reason as "Mensagem da IA (não verificada): ..." with the tab host; keep the original reason if already waiting; do not call `select` when the user has typed in the last ~2 s (use the badge/toast instead); cap handoffs per minute.

### F5 Medium/Low: unbounded agent tabs
exec.rs:70-75 (`agent_open`), factory.rs (`expect("webview2 tab")`).
Rate 20/s, no tab cap: each `open` spawns a WebView2 renderer. A looping agent exhausts memory, and an `expect` failure panics the whole browser.
Fix: refuse `open` above e.g. 8 agent tabs (`too_many_tabs`).

### F6 Low: pre-auth abuse by same-user processes
mod.rs:81-91, pipe.rs:52-60,105.
The global rate limiter runs before auth, so an unauthenticated connection can starve the real agent. "denied" lines are logged unthrottled, so 20/s of garbage rotates the 1 MB log and evicts real history (audit tampering). 16 idle connections never time out and block the CLI. After `TooLong` the rest of the oversized line stays in the stream and is parsed as the next request (no auth gain, but desync).
Fix: authenticate first, then rate limit per connection; close the connection after 3 `unauthorized`; log at most one `denied` per second; drain to `\n` after `TooLong`; idle timeout via `CancelIoEx` from a watchdog.

### F7 Low: revoke is not instant for in-flight work
mod.rs:154-192, exec.rs:41.
`step()`/`execute()` never check `revoked`. A `wait` loop (up to 60 s) and jobs already queued on the event loop, including `type` between find and apply, still run after "Parar IA".
Fix: check `self.revoked` at the top of `step()` and return `revoked`.

### F8 Low (hardening)
- proto.rs:163: validate with `Url::parse` but pass the original string to `engine.load`. Pass `u.as_str()` so the parser the check used is the one the engine sees.
- CLI (cli.rs:79) sends the token to whoever owns `\\.\pipe\godri-agent`. If Godri is not running, another user can pre-create that name (DoS, token capture; the captured token is useless without the user's identity, but verify with `GetNamedPipeServerProcessId` against the Godri exe anyway).
- `confirm_download` strips Cc controls only; bidi overrides (U+202E) can spoof the file name in the dialog. The MessageBox blocks the event loop; repeated downloads stack dialogs.
- Existing token file ACL is trusted as-is in `load_or_create` (token.rs:44); re-create when the DACL is not user-only.
- WebView2 permissions the user already granted (camera, mic, geolocation, notifications) apply to agent-driven pages.

## Not verified
Nothing was built or run; no live pipe ACL test (e.g. `icacls`/`pipelist` or a second-user connect); wry 0.58.2 source read for IPC and download behavior only; behaviors of WebView2 `NewWindowRequested` default (unmanaged popup in the same profile) not tested; Servo tabs not reviewed (agent tabs are forced to Chromium).

## Correções
- F1: corrigido. Modo IA opt-in (`agentMode`, padrão desligado; pipe responde `disabled`); `eval` com confirmação (hoje a cada script, com o código na caixa; o sim por site foi retirado, ver AI-MODE.md); confirmação antes da 1ª visita a site com cookies; bloqueio de hosts privados/loopback/IP literal (inclusive após redirect); guarda de escrita em campos de senha/cartão dentro do `eval`. Risco residual: `eval` aprovado ainda pode usar a sessão do usuário (`fetch` com cookies) e contornar a guarda.
- F2: corrigido. O resume guarda motivo e URL; só aquele motivo é liberado e qualquer mudança de URL (pushState/hash) rearma.
- F3: corrigido em parte. Dicas pt/es, autocomplete, nome/id/aria-label, iframes de mesma origem e provedores de pagamento/captcha em iframe. Shadow DOM e iframes de outra origem desconhecidos continuam fora.
- F4: corrigido. Texto do banner fixo; motivo da IA separado, rotulado, truncado em 140 caracteres; a aba não é mais trazida à frente (aviso).
- F5: corrigido. Limite de abas (`too_many_tabs`, padrão 8); criação de WebView2 devolve erro em vez de panic.
- F6: corrigido. Autenticação antes da taxa, 3 falhas fecham a conexão, log de `denied` no máximo 1 por segundo, linha máxima de 64 KB com desconexão, timeout ocioso de 60 s.
- F7: corrigido. "Parar IA" cancela jobs em andamento e na fila.
- F8: tratado em parte. O diálogo de download da IA tira caracteres de controle e de direção (U+202E) do nome; o motor carrega a URL que `Url::parse` aceitou (`Cmd::with_parsed_url`). Abertos: verificar o processo dono do pipe no CLI (`GetNamedPipeServerProcessId`), recriar o arquivo do token se a DACL não for só do usuário, e as permissões do WebView2 já concedidas.

## Adendo 2026-12-12: o que o ai-guard ainda deixa escapar (issue #10)
Análise por leitura do código, **sem execução**; detalhes e matriz dos 7 casos em [research/ai-guard-restante.md](research/ai-guard-restante.md). A medição de cada caso é a issue #101.
- O sim do `eval` basta para o próprio `eval`. Não basta para `click`: o clique final é nativo e o handler da página roda sem pergunta (`location=`, `fetch` POST, `requestSubmit`).
- Abas do agente não têm filtro de requisição (`with_blocking` sai para `ViewRole::Agent`) e o filtro de navegação só barra rede privada. Sem handler de nova janela no código.
- A guarda em runtime do `eval` não cobre `indexedDB` nem `caches` (comentário em #12).
- Derivadas: #97 (navegação), #98 (janelas novas), #99 (verbos destrutivos), #100 (aviso no `eval`), #101 (medição); #11 e #12 recebem o desenho.

## Verificador de alinhamento por segundo modelo (#89)

Camada extra, defesa em profundidade; não substitui `guard` nem as caixas nativas.

- Módulo: `app/src/agent/alignment.rs`. `verify(task, action) -> Verdict { Aligned, Unclear, Misaligned }` (o teste injeta o veredito pelo trait `Judge`; produção usa `ModelJudge` com o provedor de IA configurado, `ai_chat::complete_with` e `WinHttpQuick`).
- Ponto de chamada (`app/src/agent/mod.rs`): antes de `type`, `click` de baixo risco, `open`/`goto` e `eval`. O resultado entra em `decide(guard_verdict, verdict)`.
- Precedência: `guard::Verdict::Refuse` sempre recusa (`Aligned` nunca libera o que o guard nega); `guard::Verdict::Ask` sempre pergunta. `Aligned` só dispensa a pergunta extra quando o guard já permitiu (ação de baixo risco); `Unclear` e `Misaligned` caem na caixa de aprovação humana (`confirm_alignment` / `confirm_effect` em `mod.rs`, sobre o caminho de `approvals.rs`). `eval` continua pedindo o sim a cada script, qualquer que seja o veredito.
- Prompt (`alignment::request`): somente o pedido original do usuário e a ação proposta (tipo, host e campos vindos do agente: seletor, texto digitado, URL ou script). Nunca inclui texto, título, rótulo ou fatos da página; os construtores (`Action::new`/`Action::from_cmd`) não aceitam dados da página. O texto do pedido e da ação é limpo de caracteres de controle/direção e limitado em tamanho.
- Falha fechada: sem pedido original no núcleo, sem provedor configurado, timeout (2,5 s total e por fase HTTP), erro de rede/credencial ou resposta que não começa por `ALIGNED`/`MISALIGNED`/`UNCLEAR` => `Unclear` => caixa humana. A thread do veredito é destacada; a conexão espera só o prazo curto.
- Origem do pedido: `Gateway::set_task` é API do núcleo; o pipe do agente não tem comando para defini-lo. Enquanto o laço de agente no núcleo (#20) não chamar `set_task`, o pedido fica ausente e toda ação sensível pede o sim (fechado).
- Log (`agent/log.rs`): só o veredito (`align_aligned`, `align_unclear`, `align_misaligned`) e a resposta humana (`allow_alignment`, `deny_alignment`), com aba e host; nunca pedido, ação, texto digitado ou script.
- Testes: tabela de decisão (`Aligned` nunca vence `Refuse`/`Ask`, ação fora do pedido em `Misaligned` pede o sim), timeout/erro/sem pedido => `Unclear` + caixa humana, varredura do prompt provando que trechos das fixtures do corpus de injeção (#19) e texto de página não entram, parser estrito, palavras de log. Os testes do guard seguem sem regressão.
- Dependências: #10 e #13 seguem abertos (esta camada não corrige os furos das regras); o corpus de #19 ainda não existe como suíte própria, então o teste usa as fixtures de injeção já presentes em `agent/fixtures/`. O provedor é o mesmo escolhido em Configurações > IA; um provedor separado para o verificador não foi adicionado.
