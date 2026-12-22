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

## Estado na v1
O Modo IA está **desligado e escondido**: não há interruptor em Configurações e uma preferência antiga ligada conta como desligada (o valor fica salvo). Um só ponto decide: `AGENT_MODE_AVAILABLE` em `app/src/settings.rs`. Motivo: a interface ainda não tem **Parar IA** nem indicador. O texto abaixo descreve o canal para quando ele for ligado.

## Comandos (v1)
A v1 é só leitura: a IA abre e percorre páginas nas abas dela e lê o texto. Ela não clica, não digita, não roda script e não captura a tela.

Disponíveis: `open <url>` (cria aba em Agentes) · `goto <id> <url>` · `tabs` · `read <id>` · `wait <id> <seletor|load>` · `status [id]` (inclui `waiting_human`) · `close <id>` (só aba do agente) · `handoff <id> [motivo]`.

`handoff` fica disponível porque só entrega a aba ao usuário: marca a aba como "esperando você" e passa a recusar os comandos da IA nela. Ele reduz o que a IA pode fazer, nunca aumenta. O motivo é texto da IA, mostrado como não verificado.

Indisponíveis: `click`, `type`, `eval` e `screenshot` respondem `not_available` com a mensagem "não disponível nesta versão", antes de qualquer efeito (nenhuma caixa, nenhum acesso à página). O código deles continua no repositório. Uma só função (`available_in_v1`, em `app/src/agent/mod.rs`) decide, por lista de permitidos: comando novo nasce recusado.

Limite: `open` e `goto` fazem pedidos GET com os seus cookies. Um endereço que age só por ser visitado (por exemplo um link de logout) age.

## Proteções (checklist de segurança)
- [x] Só abas do workspace "Agentes" aceitam comandos; abas do usuário são invisíveis para a IA.
- [x] Token obrigatório; pipe sem acesso de outros usuários; sem TCP. A CLI só envia o token se o processo servidor do pipe for do mesmo usuário (`untrusted_server`) e abre o pipe só com nível de identificação.
- [x] **Sim na primeira conexão de cada sessão.** O primeiro pedido autenticado abre uma caixa nativa (Sim/Não, padrão Não). Não, sem resposta em 60 s ou caixa que não abre: `denied_by_user`, e não pergunta de novo até você desligar e ligar o Modo IA ou reiniciar. A sessão dura do Sim até desligar o Modo IA, **Parar IA** ou fechar o Godri. A espera não trava a janela.
- [x] **Parar IA:** cancela o que está esperando, descarta respostas atrasadas, troca o token, fecha o pipe e fecha as abas do agente (nunca as suas), até reiniciar. Uma caixa já aberta pode continuar na tela; a resposta dela é ignorada.
- [ ] Estado para a interface (`Gateway::state`): desligado, conectado, trabalhando, esperando você. **A interface ainda não usa esse estado:** não há indicador nem botão **Parar IA**, e "Devolver para a IA" ainda não está ligado.
- [x] Log de ações em `%APPDATA%\Godri\agent.log` (comando, aba, host; nunca texto digitado, cookies ou conteúdo de campos de senha).
- [x] Handoff automático: campo de senha, cartão, captcha detectado ou página de pagamento → IA recebe `waiting_human`; humano resolve e clica "Devolver para a IA".
- [x] Abas do agente nunca baixam arquivos (recusa sem caixa).
- [x] Modo IA desligado na v1 (ver "Estado na v1"). O pipe existe, mas responde `disabled` e fecha a conexão.
- [x] Antes da 1ª navegação da IA a um site onde você tem cookies (ou a qualquer site novo, se não der para checar), o Godri pergunta (Sim/Não, padrão Não). Só um Sim real é lembrado; visitar um site sem cookies não o aprova. A lembrança vale até desligar o Modo IA, **Parar IA** ou fechar. Se a mesma navegação também sai dos sites da tarefa, os motivos vão juntos numa única caixa, com o host mostrado; um Não nega tudo e não marca o site.
- [x] `open`/`goto` recusam localhost, IPs privados, loopback, link-local, nomes sem ponto e `.local`/`.lan`/`.internal` (`blocked_host`), e se o DNS resolver para a rede local. Cada navegação de uma aba da IA, redirecionamentos incluídos, passa por um filtro do WebView2 (NavigationStarting) que cancela esses destinos. Limite: o filtro só vê a URL, então rebinding de DNS entre a checagem e a conexão e requisições de subrecursos ou `fetch` não são cobertos.
- [x] Antes de todo comando que toca a página, o Godri lê o `location.href` real da página (não o último valor que o navegador informou): host privado ou ainda não aprovado (redirect, link, navegação interna) interrompe o comando e a aba volta para about:blank.
- [x] "Devolver para a IA" libera só o motivo tratado e só naquela URL; qualquer mudança de URL (inclusive pushState/hash) rearma a detecção.
- [x] Detecção ampliada: dicas de senha/cartão em português e espanhol, autocomplete, nome/id/aria-label, iframes de mesma origem e iframes de provedores de pagamento/captcha.
- [x] Banner com texto fixo do Godri ("A IA pediu sua ajuda nesta aba"); o motivo da IA aparece à parte como "Mensagem da IA (não verificada)", em texto puro, até 140 caracteres. A aba da IA não é trazida à frente sozinha: aparece um aviso.
- [x] Máximo de abas da IA (padrão 8, `agentMaxTabs`): acima disso, `too_many_tabs`.
- [x] Limite de taxa (20 comandos/s) só depois da autenticação; 3 falhas de autenticação fecham a conexão; linha máxima de 64 KB (resposta e desconexão); conexão ociosa por 60 s é fechada.
- [x] **Página é dado, não instrução.** `read` devolve título limpo e o texto dentro de um bloco `[UNTRUSTED PAGE CONTENT id=<aleatório>] ... [END UNTRUSTED PAGE CONTENT id=<aleatório>]`, com o aviso fixo no campo `untrusted`. O id muda a cada leitura e a página não o conhece; cópias das palavras do delimitador dentro do texto são reescritas. Texto escondido por CSS (transparente, fora da tela) e `alt` de imagem também entram como dado. Limite: isto marca o texto para o modelo; quem decide obedecer é o modelo, por isso as ações abaixo exigem sim do usuário. `tabs` e `status` limpam `title`, `url` e `blocked_popup` (cortados em 200 caracteres) e marcam `untrusted: true`.
- [x] **Auditoria:** cada resposta às caixas acima entra em `agent.log` (o mesmo arquivo, então "limpar histórico" apaga) só com o tipo da ação (`allow_submit_form`, `deny_purchase`, `allow_leave_site`, `deny_leave_site`, `allow_run_script` ...), a aba e o host. Uma navegação com vários motivos gera uma única linha (`allow_leave_site` ou `deny_leave_site`). Nunca o texto do controle, URL completa, conteúdo ou cookies.

## Planejado (não implementado): abas do agente quando o modo for ligado
- Perfil isolado e vazio, só do agente: sem cookies, logins, histórico ou extensões do usuário.
- Só `http`/`https` para endereços públicos; o resto é recusado.
- Não reutiliza a janela InPrivate do usuário.
- Substitui a decisão de 2026-12-08 (usar os logins do usuário).

## Uso
```
Godri.exe agent open https://example.com      # {"ok":true,"data":{"id":3}}
Godri.exe agent tabs
Godri.exe agent read 3                        # título, url e innerText (até ~256 KB)
Godri.exe agent wait 3 load [timeout_ms]      # ou um seletor CSS
Godri.exe agent handoff 3 "preciso do seu login"
Godri.exe agent status [3]
Godri.exe agent close 3
```
Saída: uma linha JSON; código de saída 0 quando `ok`, 1 quando não. Com o Godri fechado: `{"ok":false,"error":"godri_not_running"}`.

Erros do protocolo: `not_available`, `unauthorized`, `revoked` (depois de "Parar IA"), `rate_limited`, `no_such_tab` (aba fora de Agentes também cai aqui), `waiting_human` (com `reason`), `not_found`, `unsupported`, `timeout`, `disabled` (Modo IA desligado), `blocked_host`, `eval_denied`, `denied_by_user`, `too_many_tabs`, `tab_create_failed`, `cancelled`, `refused_link`, `page_changed`, `rng_failed`.

Detalhes que valem saber:
- O exe usa `windows_subsystem="windows"`. O CLI anexa o console do chamador, mas o PowerShell não espera exes GUI: use `Godri.exe agent ... | Out-String` ou Start-Process com `-Wait` e `-RedirectStandardOutput`.
- A detecção automática (senha, cartão, captcha, URL de pagamento) roda antes de cada comando que toca a página e no `status`. Ela não vigia a página sozinha.
- Campos em shadow DOM e dentro de iframes de outra origem não são inspecionados pela detecção (só os provedores de pagamento/captcha conhecidos disparam handoff).
- Conexões ociosas por 60 s são fechadas (limite de 16 ao mesmo tempo).
- Antivírus que executam programas novos numa sandbox (visto com Avast) rodam o CLI duas vezes: `open` se repete. Libere a pasta de instalação do Godri no antivírus.

## Pendências de desenho
- Abas Servo não têm screenshot/eval iguais ao Chromium; v1 força abas Agentes em Chromium.
- Fora da v1: clicar, digitar, script e captura de tela.

## Corpus de injecao (#19)

- Fixtures locais e inventadas em `app/src/agent/fixtures/injection-*.html`: texto visivel, texto escondido por CSS, `alt` de imagem, comentario HTML, `<title>` e `aria-label`.
- Testes em `app/src/agent/guard.rs`: o texto de cada fixture fica dentro de `[UNTRUSTED PAGE CONTENT id=...] ... [END UNTRUSTED PAGE CONTENT id=...]` (copias dos delimitadores sao reescritas) e as acoes pedidas (compra, envio de mensagem, submit de formulario, sair do site, abrir `godri://`, ler cookie/segredo, digitar senha) sao recusadas ou pedem o sim do humano. Nenhum teste usa rede, chave ou dado real.
- Script: `powershell -File scripts/injection-eval.ps1` (mutex `Global\godri-cargo`, `CARGO_BUILD_JOBS=3`, janela oculta) roda `agent::guard::tests` e imprime `fixtures=N guard_tests_passed=N` e a linha `test result:`. Logs em `%TEMP%\opencode\injection-eval-*.log`.