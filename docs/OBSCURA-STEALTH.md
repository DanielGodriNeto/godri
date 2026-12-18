# Obscura e o modo stealth

Este documento registra a decisão de design e o estado da implementação (seção "Estado").

## Contexto

O Obscura (projeto open source h4ckf0r0day/obscura) é um navegador headless escrito em Rust. Ele expõe servidores CDP e MCP.

Ele entra no Godri como motor auxiliar da área "Agentes". Um subagente pequeno o usa para fazer pesquisa na web em massa.

## Decisão

O Godri terá um toggle global de stealth. Ele vem desligado por padrão.

Quando o usuário liga o toggle, o modo vale para todos os sites. O stealth do Obscura roda normalmente.

Na primeira ativação, o Godri mostra um aviso explícito:

- o uso é responsabilidade do usuário;
- o uso pode violar os termos de uso de sites;
- o projeto não se responsabiliza.

O toggle só liga depois de um aceite marcado e confirmado. O Godri registra o aceite localmente, com a data e a versão do texto. Se o texto do aviso mudar, o aviso aparece de novo e exige novo aceite.

## O que o modo faz

O subagente de pesquisa é só leitura. Ele abre páginas, lê o conteúdo e devolve texto.

O texto das páginas chega ao modelo marcado como dado não confiável. A camada ai-guard faz essa marcação.

Mesmo com o toggle ligado, estes limites continuam fixos:

- **Não resolve CAPTCHA.** Ao encontrar um, o agente para e avisa o usuário. Resolver CAPTCHA contorna uma barreira que o site pôs de propósito para separar humanos de robôs. A decisão de seguir fica com uma pessoa.
- **Limita a velocidade por domínio.** O agente espaça as requisições a cada site. Isso evita sobrecarregar servidores alheios e reduz o risco de bloqueio ou abuso.
- **Usa um perfil isolado.** O perfil é novo a cada tarefa e o Godri o apaga ao fim dela. Nada de uma pesquisa vaza para a próxima, e nenhum rastro da navegação fica no disco.
- **Escuta só em 127.0.0.1.** Os servidores CDP e MCP do Obscura aceitam conexões apenas da própria máquina. Isso impede que outro dispositivo da rede controle o navegador.
- **Fixa o binário do Obscura por hash.** O Godri confere o hash antes de iniciar o processo. Um binário trocado ou adulterado não roda.
- **Grava log de auditoria só com host e hora.** O log não guarda conteúdo, URL completa nem consulta. Assim ele permite conferir o que o agente acessou sem criar um histórico sensível. O "limpar histórico" apaga esse log.

## O que ele nunca faz

O subagente lida com a internet inteira. Por isso ele é o alvo principal de injeção de prompt. Sem ferramentas de ação, uma injeção não tem o que executar. Cada item abaixo existe por esse motivo.

- **Nunca preenche nem envia formulários.** Enviar formulário é uma ação com efeito no mundo. Uma página hostil poderia induzir o agente a enviar dados ou a agir em nome do usuário.
- **Nunca faz login, nem digita senhas ou dados de cartão.** Credenciais e dados de pagamento não podem passar por um agente exposto a conteúdo não confiável.
- **Nunca baixa nem executa arquivos.** Um download pode trazer código malicioso. A execução daria à página controle sobre a máquina.
- **Nunca lê nem grava arquivos locais.** Uma injeção poderia tentar ler arquivos do usuário e vazá-los, ou gravar um payload no disco.
- **Nunca lê cookies, senhas ou o histórico do usuário.** Esses dados identificam o usuário e dão acesso às contas dele. Uma página hostil não pode ter caminho até eles.
- **Nunca muda configurações do Godri.** Uma injeção poderia usar essa via para afrouxar as próprias defesas, por exemplo desligar o ai-guard.
- **Nunca usa a sessão nem o perfil do usuário.** Se o agente usasse as sessões logadas, qualquer injeção herdaria o acesso às contas dele. O perfil isolado corta esse risco.

## Riscos aceitos

- O stealth pode violar os termos de uso de sites. O aviso e o aceite deixam essa responsabilidade com o usuário.
- O stealth não garante acesso. Sites podem bloquear o agente mesmo assim.
- Uma página ainda pode tentar injeção de prompt no texto que o agente lê. A defesa é estrutural: o agente não tem ferramentas de ação, e o ai-guard marca o texto como não confiável. Uma injeção bem-sucedida pode, no pior caso, distorcer o texto devolvido.
- O Obscura é um projeto de terceiros. A fixação por hash protege contra troca do binário, mas não contra um defeito na versão fixada.
- O limite de velocidade deixa a pesquisa em massa mais lenta. Aceitamos isso em troca de não sobrecarregar sites.
- Sem proxy, o auxiliar resolve o nome de novo por conta própria: um DNS rebinding entre a checagem do Godri e a conexão do auxiliar ainda pode atingir um endereço interno. A conferência antes e depois reduz o risco, mas não fecha essa janela.
- Uma página que redirecione por JavaScript depois do `navigate` e antes do `browser_markdown` não tem a URL final reconferida; o texto só é lido depois da conferência da URL devolvida pelo `navigate`.

## Estado

Decisão tomada em 2026-12-10. Implementada em 2026-12-11 (branch `feat/obscura`, módulo `app/src/obscura/`).

### Como obter o binário (o Godri nunca baixa nada)

1. Baixe você mesmo `obscura-x86_64-windows-stealth.zip` da versão 0.2.9 em https://github.com/h4ckf0r0day/obscura/releases (licença Apache-2.0).
2. Confira que o SHA-256 do zip é `be01f311fa7cd534d1d3eee4233868f856d3d24238d9f44f4a5c6a0a09b61646` (o valor que a API do GitHub publicou para esse arquivo).
3. Rode `scripts\obscura-pin.ps1 -Zip <caminho do zip>`. O script confere o hash do zip, extrai para `%LOCALAPPDATA%\Godri\obscura` e grava o SHA-256 de cada `.exe` e `.dll` em `app/src/obscura/pin.json`.
4. Faça commit do `pin.json` e recompile o Godri. Sem esses hashes o Godri recusa rodar o Obscura (estado `unpinned` no painel).
5. Para usar outra pasta, ponha o caminho de `obscura.exe` em `obscuraPath` no `settings.json`. Só vale um caminho absoluto em disco local cujo arquivo se chama `obscura.exe`.

### Como funciona

- **Binário fixado:** `pin.rs` confere todos os arquivos listados no `pin.json` e os mantém abertos (sem permitir troca ou exclusão) enquanto o auxiliar roda. Diferença de hash: nada executa.
- **Pasta e cópia:** além dos arquivos fixados, a pasta do `obscura.exe` não pode ter outro `.exe`, `.dll`, `.sys`, `.bat`, `.cmd`, `.ps1` etc. (subpastas são ignoradas); se tiver, nada executa. O auxiliar não roda dessa pasta: o Godri copia os arquivos fixados para uma pasta nova só do usuário, confere os hashes da cópia, mantém a cópia aberta sem troca e a apaga no fim da tarefa. O diretório de trabalho do auxiliar é o perfil temporário vazio.
- **Auxiliar:** `process.rs` inicia `obscura mcp --http --host 127.0.0.1 --port <aleatória>` sem janela, com ambiente limpo (sem variáveis herdadas), token de acesso aleatório e perfil temporário `godri-obscura-<hex>`. Depois de iniciar, o Godri manda um pedido sem token: se o auxiliar não responder 401/403, ele é recusado (não impõe o token). Um Job Object com kill-on-close mata o processo se o Godri morrer. O perfil é apagado ao fim da tarefa e restos antigos são varridos.
- **Escolha do MCP:** o Obscura oferece muitas ferramentas (clique, formulário, `evaluate`, cookies, storage). O cliente (`mcp.rs`) só sabe chamar `browser_navigate` e `browser_markdown`: o enum `Tool` é a lista inteira. `web_search` do Obscura não é usada (exige serviço de terceiros); `search` abre a página HTML do DuckDuckGo.
- **Agente:** `research.rs` expõe ao modelo só `search`, `fetch`, `read` e `final`, como JSON em texto. O parser é a lista de permitidos: qualquer outra palavra (click, fill, eval, download, cookies, login...) é recusada e nada executa; três recusas seguidas encerram a tarefa. Um `fetch` só abre endereço que está na tarefa ou em resultado anterior (impede que a página induza o modelo a montar um endereço que vaza dados). Endereços locais, privados, com credenciais ou fora de http(s) são recusados. Antes de abrir, o host é resolvido e a navegação é recusada se não resolver ou se qualquer endereço não for público. Depois de navegar, a URL final devolvida pelo auxiliar passa pelas mesmas checagens; se for bloqueada ou não confirmada, o texto é descartado sem pedir o markdown e a tarefa termina com erro. Limites: 10 passos, 8 páginas, 6000 caracteres por trecho.
- **Texto da página** vai ao modelo dentro do delimitador de dado não confiável (`agent::guard`).
- **CAPTCHA:** frases típicas de verificação humana encerram a tarefa na hora e o usuário é avisado.
- **Velocidade:** 3 s no mínimo entre pedidos ao mesmo domínio registrável (`rate.rs`).
- **Auditoria:** `obscura-audit.log` guarda só hora e host; "limpar histórico" e "limpar ao fechar" o apagam. Quando um redirecionamento autorizado muda o host, o host final também é registrado.
- **Interruptor:** `consent.rs`, arquivo próprio `obscura-consent.json`. Desligado por padrão; ligar exige marcar o aceite da versão atual do texto, e mudar o texto (`NOTICE_VERSION`) pede de novo. Ligado, o Godri passa `--stealth` ao Obscura.
- **Interface:** painel "Pesquisa" (`app/ui/js/obscura.js`) com o interruptor, o aviso, o campo da tarefa e o resultado como texto puro. Comandos `obscura_stealth` e `obscura_run`, retorno `onObscura` (docs/IPC.md).

### Testes e o que não foi exercido

Os testes usam um servidor MCP falso em loopback (`obscura/fake.rs`), porque o binário real não está disponível sem download. O binário real nunca rodou com o Godri: o protocolo MCP, os nomes das ferramentas e a forma das respostas vêm da documentação do Obscura 0.2.9 e precisam de um teste de ponta a ponta quando o binário estiver instalado.

Riscos que sobram: defeito dentro da versão fixada do Obscura; DNS rebinding entre a checagem do Godri e a conexão do auxiliar enquanto não houver proxy; redirecionamento por JavaScript entre o `navigate` e o `browser_markdown`; sites veem os endereços que o agente abre (mitigado pela regra de origem do `fetch`).

### Proxy no auxiliar (spike)

O binário real do Obscura 0.2.9 não está instalado neste ambiente (`%LOCALAPPDATA%\Godri\obscura` ausente e `pin.json` sem hashes), então `obscura --help` e `obscura mcp --help` não puderam ser executados localmente. A documentação upstream da versão 0.2.9 lista `--proxy <URL>` (HTTP/SOCKS5) para `obscura mcp`; isso ainda precisa ser confirmado no binário fixado antes de ser usado.

Falta para fechar o rebinding: baixar e fixar o binário, confirmar `--proxy` no `--help` real, subir um proxy local em 127.0.0.1 que resolva e confira cada conexão e passar `--proxy` em `process::obscura_launch`. Sem isso, o rebinding fica como risco aceito e documentado.
