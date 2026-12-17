# Pesquisa: o que o ai-guard ainda deixa escapar (issue #10)

Pesquisa de 2026-12-12. Método: leitura do código em `app/src/agent/` e `webview2_ext.rs`, mais documentação do WebView2. **Nada foi medido em execução** nesta rodada: o app não foi aberto. A coluna "resultado" abaixo é o que o código garante ou deixa de garantir, e cada linha marcada "esperado" precisa de medição (issue de teste ao fim).

## Pergunta

O `eval` do agente já pede o sim do usuário (`guard::eval_gate`). Que ações com efeito colateral ainda acontecem sem `eval`, ou depois do sim, sem que o usuário ou o filtro de navegação as veja? A confirmação do `eval` basta?

## O que o código faz hoje

- `click` tem dois passos (`script::click_find`, `click_apply`). `guard::classify_click` decide só por quatro fatos: rótulo, `href` do link, `submit` (botão de formulário) e `formAction`. O clique final é `e.click()` **nativo, fora da guarda do `eval`**. O que o handler da página faz depois não é visto.
- A guarda do `eval` (`script::eval`) troca funções por erros só durante a execução síncrona e as restaura no `finally`. Ela cobre `submit`, `requestSubmit`, `open`, `sendBeacon`, `HTMLElement.click`, `XMLHttpRequest.send`, `fetch`, campos de senha/cartão e, sem o sim específico, `cookie`, `localStorage`, `sessionStorage`, `cookieStore`. Não cobre `indexedDB`, `caches`, `dispatchEvent`, `location=`, nem nada que rode depois do `finally` (timers, promessas).
- Abas do agente: `chromium_engine::navigation_handler` chama só `rules::allows_navigation`, que cancela destinos privados, loopback e link-local. Não olha site, método nem aprovação. `with_blocking` sai logo para `ViewRole::Agent`, então **nenhum filtro `WebResourceRequested` existe nessas abas**.
- Antes de cada comando, `vet_page` lê o `location.href` real e pergunta se o host for novo (`confirm_location`). Isso acontece **depois** que a página já carregou.
- Não achei `NewWindowRequested` nem `with_new_window_req_handler` em `app/src`.

## Matriz caso x defesa x resultado

Legenda da última coluna: (a) o sim do usuário cobre; (b) `NavigationStarting` cobre; (c) nada cobre.

| # | Caso | O que acontece no código | Resultado | Coberto por |
|---|---|---|---|---|
| 1 | `onclick="location=..."` em botão ou `div` | `classify_click` vê rótulo e `href` vazio: `Allow`. O handler navega. `allows_navigation` só barra rede privada. O site novo só é perguntado no comando seguinte, com a página já carregada (um GET com o que a URL levar). | Navegação para outro site sem pergunta prévia. Esperado, não medido. | (c) antes; (a) só no próximo comando |
| 2 | `<a>` com `addEventListener` que faz `fetch` POST | `href` vazio ou `#`, rótulo neutro: `Allow`. O `fetch` é da página, sem guarda e sem filtro de requisição. Usa os cookies do perfil. | Escrita no servidor sem pergunta. Esperado. | (c) |
| 3 | `requestSubmit()` num handler de botão `type=button` | `submit=false`, `Allow`. O envio navega a aba com POST. `NavigationStarting` só vê a URL, sem método. | Envio de formulário sem pergunta. Esperado. | (c) (o destino só é barrado se for rede privada) |
| 4 | `setTimeout(()=>location=...)` dentro de `eval` aprovado | A guarda é removida no `finally`; o timer roda sem guarda. O código aparece inteiro na caixa (até 900 + 300 caracteres), então o usuário vê o `setTimeout`. | O efeito é o que o usuário aprovou, mas a navegação só é checada no comando seguinte. | (a); depois da navegação, só o próximo comando |
| 5 | `dispatchEvent(new MouseEvent('click'))` em outro elemento | A guarda de `HTMLElement.click` não pega `dispatchEvent`. Por especificação, um `click` sintético num botão `submit` dispara o envio. | Contorna a guarda de clique e de envio dentro do `eval`. Esperado, não medido. | (a) apenas |
| 6 | `window.open` por handler | Sem handler de nova janela no código: o WebView2 abre uma janela própria, no mesmo perfil. Fora do filtro do agente e sem badge. | Janela sem dono no perfil do usuário. Esperado. | (c) |
| 7 | `indexedDB.open` com nome montado | `reads_secrets` procura a palavra `indexeddb` no texto; `window['indexed'+'DB']` passa. O guarda em runtime **não inclui** `indexedDB` (diferente de cookie e storage). | Leitura de IndexedDB e `caches` sem o aviso extra. Esperado. | (a) apenas |

Observação sobre o caso 4 e a lista de palavras: `classify_click` só conhece rótulos de compra e envio (`PURCHASE_WORDS`, `SEND_WORDS`). Ações destrutivas ou de conta ("excluir", "apagar", "transferir", "confirmar", "cancelar assinatura", "delete", "remove", "unsubscribe") entram como `Allow`.

## Modelo de ameaça (para decidir o que importa)

O JavaScript da página roda com ou sem o agente. Uma página que quer navegar ou fazer `fetch` já faz isso sozinha, como faria na aba do usuário. O que o agente muda é:

1. A página pode **induzir o agente a clicar** (injeção de prompt) num controle cujo handler faz algo que o usuário não pediria.
2. O agente clica em controles de um site em que o usuário **tem sessão** (decisão de 2026-12-08: abas de IA usam os logins do usuário). Um botão legítimo do site ("Excluir conta") tem handler JS e rótulo fora das listas.

Por isso os casos 1, 2, 3 e a lista de verbos pesam mais que o 4, 5 e 7, que já exigem um sim com o código na tela.

## Opções

| Opção | O que faz | Prós | Contras |
|---|---|---|---|
| A. Manter só o sim do `eval` | Nada muda | Zero custo | Casos 1, 2, 3, 6 ficam abertos para `click`, que não pede nada |
| B. Filtro de saída por aba do agente (`WebResourceRequested`), já em #11 | Requisição não-GET ou para outro site registrável logo após um clique pede o sim | Cobre 2, 3 e as escritas do 1; vale para `fetch`, XHR e envio de formulário | Não cobre WebSocket (não verificado se o evento é gerado), workers exigem filtros de `ICoreWebView2_22`; precisa de janela de tempo após o clique para não perguntar por telemetria da página |
| C. Cancelar navegação principal para site fora da tarefa em `NavigationStarting` e reportar no `status` | Fecha o caso 1 e o caso 4 antes de a página carregar | Barato, sem caixa dentro do handler de eventos | O agente precisa de um `goto` para seguir (que já pergunta) |
| D. Tratar `window.open` e popups (`NewWindowRequested`): cancelar e reportar | Fecha o caso 6 | Barato | Alguns logins legítimos usam popup (OAuth); o agente passa a usar `goto` |
| E. Ampliar rótulos (verbos destrutivos) e detectar `role=button`/`onclick` | Pega mais cliques com efeito | Barato | Lista de palavras é heurística e nunca fecha; vale como camada extra |
| F. Aviso na caixa do `eval` para `setTimeout`, `Promise`, `async`, `dispatchEvent`, `location` | Usuário vê o risco | Barato, mesmo padrão do aviso de cookie | Só informa; não bloqueia |
| G. Guarda permanente nas abas do agente (script no início do documento) | Cobre código assíncrono | Cobre tudo que a página chamar | Quebra a página (ela usa `fetch` e `open` normalmente) |

## Viabilidade e risco

| Opção | Viabilidade | Risco de segurança que sobra |
|---|---|---|
| A | 100% | 60%: clique com efeito segue sem pergunta |
| B | 70% (depende de atribuir a requisição ao clique e de workers) | 25% |
| C | 90% | 15% para navegação (restam subrecursos) |
| D | 85% | 10% |
| E | 95% | 40% (heurística) |
| F | 95% | 30% (só aviso) |
| G | 20% | n/a: inviável |

Os percentuais são estimativas minhas, sem medição.

## Recomendação

O sim do `eval` **basta para o `eval`** (a caixa mostra o código e exige confirmação a cada vez). **Não basta para `click`**, que hoje roda handler de página sem pergunta. Fazer, nesta ordem:

1. C e D (barato, fecha navegação e popup antes de carregar).
2. B (já é #11; esta pesquisa dá o desenho: janela após clique, método e site).
3. E e F como camadas extras.
4. Medir com fixtures locais (issue de teste), para trocar "esperado" por resultado medido.
5. Correção do `indexedDB`/`caches` no guarda em runtime vai para #12 (comentário nesta rodada).

Descartar G.

## Fontes

- Documentação do WebView2, `WebResourceRequested` e filtros, https://learn.microsoft.com/en-us/microsoft-edge/webview2/how-to/webresourcerequested (acesso em 2026-12-12 via busca; o resumo diz que o evento só dispara com filtro registrado antes da navegação, e que workers e iframes de outra origem exigem os filtros de `ICoreWebView2_22`). Cobertura de WebSocket: **não verificado**.
- Código do repositório: `app/src/agent/guard.rs`, `agent/script.rs`, `agent/mod.rs`, `agent/rules.rs`, `chromium_engine.rs` (`navigation_handler`, `with_blocking`), `webview2_ext.rs` (`on_requests`, `on_navigation_start`).
