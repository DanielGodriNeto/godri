# Modo IA (agentes no Godri)

Objetivo: qualquer IA (Claude Code, scripts, outros agentes) controla o Godri por uma CLI, num espaço próprio, e devolve o controle ao humano quando precisa (captcha, dado pessoal, pagamento).

## Decisão do usuário (2026-12-08)
Abas de IA usam **os logins do usuário** (mesmo perfil de cookies). Por isso as proteções abaixo são obrigatórias.

## Arquitetura
```
IA ──> godri-cli (godri.exe agent ...) ──named pipe \\.\pipe\godri-agent──> núcleo Godri
                                                       │ token obrigatório
                                                       ▼
                                   workspace "Agentes" (só ele é controlável)
```
- Transporte: named pipe local com ACL só do usuário atual; nunca porta TCP.
- Autenticação: token aleatório de 32 bytes em `%APPDATA%\Godri\agent.token` (criado ao ligar o Modo IA, ACL só do usuário). Toda requisição leva o token; comparação em tempo constante.
- Protocolo: JSON por linha. `{token, cmd, args}` → `{ok, data | error}`.

## Comandos (v1)
`open <url>` (cria aba em Agentes) · `tabs` · `goto <id> <url>` · `read <id>` (texto/árvore acessível) · `click <id> <seletor>` · `type <id> <seletor> <texto>` · `eval <id> <js>` (só abas Agentes) · `screenshot <id> <arquivo.png> [--force]` · `wait <id> <seletor|load>` · `close <id>` · `handoff <id> <motivo>` (pausa e chama o humano) · `status <id>` (inclui `waiting_human`).

## Proteções (checklist de segurança)
- [x] Só abas do workspace "Agentes" aceitam comandos; abas do usuário são invisíveis para a IA.
- [x] Token obrigatório; pipe sem acesso de outros usuários; sem TCP.
- [x] Indicador visível: badge "IA" nas abas e barra com botão **Parar IA** (revoga a sessão e fecha o pipe até reabrir).
- [x] Log de ações em `%APPDATA%\Godri\agent.log` (comando, aba, host; nunca texto digitado, cookies ou conteúdo de campos de senha).
- [x] Handoff automático: campo de senha, cartão, captcha detectado ou página de pagamento → IA recebe `waiting_human`; humano resolve e clica "Devolver para a IA".
- [x] `type` recusa campos `password` e de cartão (autocomplete cc-*).
- [x] Downloads vindos de abas Agentes pedem confirmação (caixa Sim/Não, padrão Não).
- [x] Opt-in: o Modo IA vem desligado (`agentMode`, Configurações > IA). Desligado, o pipe responde `disabled` e fecha a conexão.
- [x] **Todo `eval` pede o seu sim, a cada vez.** A caixa nativa (Sim/Não, padrão Não, a página não alcança) mostra o host e o código exato que vai rodar, com caracteres de controle e de direção escritos (`\n`, `\u{202e}`), espaços repetidos reduzidos e, num script longo, só o começo (900 caracteres) e o fim (300) com o tamanho do trecho omitido e o aviso de que, sem poder conferir tudo, a resposta deve ser Não. Se o código cita cookie ou armazenamento, a caixa avisa. Se o código usa `setTimeout`, `setInterval`, `Promise`, `async`, `await`, `dispatchEvent`, `location`, `.href` ou `import(`, a caixa avisa que ele pode rodar depois da guarda. Não existe "sim por site" nem lista salva (a chave antiga `agentEvalHosts` é ignorada). A página nunca aprova. Negado: `denied_by_user`; aba sem host: `eval_denied`. A decisão fica no log só como `allow_run_script` ou `deny_run_script`, nunca o código.
- [x] Antes da 1ª navegação da IA a um site onde você tem cookies (ou a qualquer site novo, se não der para checar), o Godri pergunta (Sim/Não, padrão Não); vale até reiniciar. Se a mesma navegação também sai dos sites da tarefa, os motivos vão juntos numa única caixa (todas as frases na mesma pergunta), com o host mostrado; um Não nega tudo e não marca o site.
- [x] `open`/`goto` recusam localhost, IPs privados, loopback, link-local, nomes sem ponto e `.local`/`.lan`/`.internal` (`blocked_host`), e se o DNS resolver para a rede local. Cada navegação de uma aba da IA, redirecionamentos incluídos, passa por um filtro do WebView2 (NavigationStarting) que cancela esses destinos. Limite: o filtro só vê a URL, então rebinding de DNS entre a checagem e a conexão e requisições de subrecursos ou `fetch` não são cobertos.
- [x] Antes de todo comando que toca a página, o Godri lê o `location.href` real da página (não o último valor que o navegador informou): host privado ou ainda não aprovado (redirect, link, navegação interna) interrompe o comando e a aba volta para about:blank.
- [x] `eval` fica preso ao host aprovado: o script injetado confere `location.hostname` e recusa (`eval_denied`) se a página mudou de host.
- [x] `eval` roda com guarda, como defesa extra: escritas em campos de senha e cartão (`value`, `setRangeText`, `setAttribute`, `execCommand`) lançam erro. A guarda só cobre código síncrono; a segurança vem da caixa de confirmação acima, que mostra o código. Limite: um script aprovado pode contornar a guarda por caminhos que ela não cobre (por exemplo `fetch` com a sessão, ou `setTimeout`/`Promise`, que continuam depois da resposta).
- [x] "Devolver para a IA" libera só o motivo tratado e só naquela URL; qualquer mudança de URL (inclusive pushState/hash) rearma a detecção.
- [x] Detecção ampliada: dicas de senha/cartão em português e espanhol, autocomplete, nome/id/aria-label, iframes de mesma origem e iframes de provedores de pagamento/captcha.
- [x] Banner com texto fixo do Godri ("A IA pediu sua ajuda nesta aba"); o motivo da IA aparece à parte como "Mensagem da IA (não verificada)", em texto puro, até 140 caracteres. A aba da IA não é trazida à frente sozinha: aparece um aviso.
- [x] Máximo de abas da IA (padrão 8, `agentMaxTabs`): acima disso, `too_many_tabs`.
- [x] Limite de taxa (20 comandos/s) só depois da autenticação; 3 falhas de autenticação fecham a conexão; linha máxima de 64 KB (resposta e desconexão); conexão ociosa por 60 s é fechada; "Parar IA" cancela passos em andamento.
- [x] **Página é dado, não instrução.** `read` devolve título limpo e o texto dentro de um bloco `[UNTRUSTED PAGE CONTENT id=<aleatório>] ... [END UNTRUSTED PAGE CONTENT id=<aleatório>]`, com o aviso fixo no campo `untrusted`. O id muda a cada leitura e a página não o conhece; cópias das palavras do delimitador dentro do texto são reescritas. Texto escondido por CSS (transparente, fora da tela) e `alt` de imagem também entram como dado. Limite: isto marca o texto para o modelo; quem decide obedecer é o modelo, por isso as ações abaixo exigem sim do usuário.
- [x] **Ações com efeito colateral pedem sim do usuário** numa caixa nativa do Godri (Sim/Não, padrão Não) que a página não alcança: enviar formulário, compra ou pagamento, enviar mensagem ou publicar, link para outro site, `mailto:`, executar um script (`eval`, com o código na caixa; cookie e armazenamento só se abrem quando o código aprovado os cita) e ir (`goto`/`open`) para um site fora da tarefa. A tarefa é o primeiro site aberto na execução mais os que você aprovou. Quando `goto`/`open` tem mais de um motivo (cookies do site, sair da tarefa, site novo sem checagem), sai uma só caixa com os motivos juntos e uma só linha de log (`allow_leave_site`/`deny_leave_site`); o Sim marca o site na tarefa. O `click` agora tem dois passos (olha o controle, pergunta, clica só se o controle ainda for o mesmo aprovado; senão `page_changed`). Downloads continuam com a caixa própria. Negado: `denied_by_user`.
- [x] **Proibido para o agente, sem pergunta:** digitar em campos de senha e cartão; links `javascript:`, `data:`, `blob:`, `file:`, `godri:`, `about:`, `chrome:` e `edge:` (`refused_link`, também para o destino de formulários); abrir páginas internas ou configurações do Godri. Dentro de `eval`, `form.submit()`, `requestSubmit()`, `element.click()`, `window.open`, `fetch`, `XMLHttpRequest.send` e `navigator.sendBeacon` lançam erro, e `cookie`, `localStorage`, `sessionStorage`, `cookieStore`, `indexedDB` e `caches` lançam erro sem o sim do usuário. Limite: a guarda só cobre código síncrono do `eval`; handlers JS de elementos comuns, `dispatchEvent`, `location = ...`, `indexedDB` por nome montado e código assíncrono não são vistos (a caixa avisa quando o código cita `setTimeout`, `setInterval`, `Promise`, `async`, `await`, `dispatchEvent`, `location`, `.href` ou `import(`), por isso a segurança do `eval` é o sim a cada script. Um script aprovado tem poder amplo sobre a página, então leia o código antes de dizer Sim; `eval` e `status` também devolvem texto da página (título, valor do script), marcado só pelo aviso `untrusted`, sem delimitador.
- [x] **Auditoria:** cada resposta às caixas acima entra em `agent.log` (o mesmo arquivo, então "limpar histórico" apaga) só com o tipo da ação (`allow_submit_form`, `deny_purchase`, `allow_leave_site`, `deny_leave_site`, `allow_run_script` ...), a aba e o host. Uma navegação com vários motivos gera uma única linha (`allow_leave_site` ou `deny_leave_site`). Nunca o texto do controle, URL completa, conteúdo ou cookies.

## Uso
```
Godri.exe agent open https://example.com      # {"ok":true,"data":{"id":3}}
Godri.exe agent tabs
Godri.exe agent read 3                        # título, url e innerText (até ~256 KB)
Godri.exe agent click 3 "a.entrar"
Godri.exe agent type 3 "input[name=q]" "texto"
Godri.exe agent wait 3 load [timeout_ms]      # ou um seletor CSS
Godri.exe agent eval 3 "document.title"
Godri.exe agent handoff 3 "preciso do seu login"
Godri.exe agent status [3]
Godri.exe agent close 3
```
Saída: uma linha JSON; código de saída 0 quando `ok`, 1 quando não. Com o Godri fechado: `{"ok":false,"error":"godri_not_running"}`.

Erros do protocolo: `unauthorized`, `revoked` (depois de "Parar IA"), `rate_limited`, `no_such_tab` (aba fora de Agentes também cai aqui), `waiting_human` (com `reason`), `not_found`, `unsupported`, `timeout`, `disabled` (Modo IA desligado), `blocked_host`, `eval_denied`, `denied_by_user`, `too_many_tabs`, `tab_create_failed`, `cancelled`, `refused_link`, `page_changed`, `rng_failed`. `type` recusa campos de senha e de cartão.

Detalhes que valem saber:
- O exe usa `windows_subsystem="windows"`. O CLI anexa o console do chamador, mas o PowerShell não espera exes GUI: use `Godri.exe agent ... | Out-String` ou Start-Process com `-Wait` e `-RedirectStandardOutput`.
- A detecção automática (senha, cartão, captcha, URL de pagamento) roda antes de cada comando que toca a página e no `status`. Ela não vigia a página sozinha.
- `eval` falha em páginas com CSP que bloqueia `eval`.
- `screenshot` salva um PNG da aba (WebView2 `CapturePreview`). O caminho tem de ser absoluto, local, terminar em `.png`, sem `..` nem compartilhamento de rede. Arquivo existente dá `file_exists`, a menos que use `--force`. Sem caminho: `file_required`.
- Campos em shadow DOM e dentro de iframes de outra origem não são inspecionados (só os provedores de pagamento/captcha conhecidos disparam handoff).
- Conexões ociosas por 60 s são fechadas (limite de 16 ao mesmo tempo).
- Antivírus que executam programas novos numa sandbox (visto com Avast) rodam o CLI duas vezes: `open` e `click` se repetem. Libere a pasta de instalação do Godri no antivírus.

## Pendências de desenho
- Abas Servo não têm screenshot/eval iguais ao Chromium; v1 força abas Agentes em Chromium.

## Corpus de injecao (#19)

- Fixtures locais e inventadas em `app/src/agent/fixtures/injection-*.html`: texto visivel, texto escondido por CSS, `alt` de imagem, comentario HTML, `<title>` e `aria-label`.
- Testes em `app/src/agent/guard.rs`: o texto de cada fixture fica dentro de `[UNTRUSTED PAGE CONTENT id=...] ... [END UNTRUSTED PAGE CONTENT id=...]` (copias dos delimitadores sao reescritas) e as acoes pedidas (compra, envio de mensagem, submit de formulario, sair do site, abrir `godri://`, ler cookie/segredo, digitar senha) sao recusadas ou pedem o sim do humano. Nenhum teste usa rede, chave ou dado real.
- Script: `powershell -File scripts/injection-eval.ps1` (mutex `Global\godri-cargo`, `CARGO_BUILD_JOBS=3`, janela oculta) roda `agent::guard::tests` e imprime `fixtures=N guard_tests_passed=N` e a linha `test result:`. Logs em `%TEMP%\opencode\injection-eval-*.log`.