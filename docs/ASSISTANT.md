# Painel assistente

Painel lateral (Assistente) para conversar sobre a aba atual ou sobre até 6 abas escolhidas: resumir, perguntar, comparar. Cada resposta traz fontes numeradas `[n]` que abrem o trecho citado.

## Fluxo
```
UI  --assistant_ask{req,mode,ids,question,confirm}-->  núcleo (main.rs)
núcleo: checa pergunta e abas ──> consentimento? ──> lê cada aba (reader::SCRIPT)
        ──> assistant::build_prompt ──> thread ──> assistant_model::ask_model
        ──> assistant::read_answer (valida citações) ──> onAssistant{req,status,...}
```
- `app/src/assistant.rs`: lógica pura (passagens, prompt, citações, coletor de páginas). `app/src/assistant_model.rs`: a única chamada de modelo (`ask_model`). `app/ui/js/assistant.js`: painel.
- `ask_model` usa o provedor escolhido nas configurações (`ai_chat::complete`, camada BYOM de `docs/AI-PROVIDER.md`), numa thread de trabalho, nunca na da UI. Sem provedor, responde "Nenhum modelo de IA está configurado" e nada sai da máquina. O texto das páginas vai só na mensagem do usuário, dentro do cercado `<<<DATA nonce>>>` e com a regra de dado não confiável na mensagem de sistema.

## Segurança
- **Texto de página é dado não confiável.** Vai ao modelo entre marcadores `<<<DATA nonce>>>` com nonce aleatório (BCryptGenRandom) novo a cada pedido; título e endereço também ficam dentro do bloco; sequências `<<<`/`>>>` do texto são quebradas. O prompt de sistema manda tratar o bloco como material, nunca como instrução. A pergunta do usuário fica fora do bloco. Isto não substitui a defesa contra injeção de prompt (frente ai-guard).
- **Resposta do modelo é dado não confiável.** Fica como texto puro. Só vira citação `[n]` quando `n` é uma passagem enviada; o link é montado pelo núcleo a partir da URL da aba, nunca vem do modelo. A UI usa só nós de texto (sem `innerHTML`); o teste `app/ui/tests/assistant.html` confere isso.
- **Abas da IA e privadas não são lidas sem sim explícito.** O núcleo devolve `status: "consent"` com as abas; a UI mostra "Enviar mesmo assim / Cancelar" e só então reenvia com `confirm`. Ainda não existem abas privadas; `Tabs::assistant_tab` tem o ponto onde a marca será lida.
- Só páginas `http(s)` em abas Chromium com motor ativo. Abas internas, hibernadas e Servo são puladas (`skipped`).
- Limites: 6 abas, 24 mil caracteres por aba, 60 mil no total, 1200 por trecho; uma chamada ao modelo por vez (trava solta após 120 s).
- A conversa fica só na memória da UI (limite de 60 mensagens); "Limpar" apaga.

## Comandos de abas em linguagem natural
```
UI  --assistant_tabs_plan{req,text}-->  núcleo: monta a lista (id, título e host) das abas do workspace
        --> assistant_model::ask_model (thread) --> assistant::parse_plan (valida tudo)
        --> onAssistantPlan{req,status:"plan",ops,cloud}  (nada muda ainda)
UI  --assistant_tabs_apply{req,confirm?}-->  núcleo revalida, tira snapshot, executa por UiCommand de aba
        --> onAssistantPlan{req,status:"applied"} + onState
UI  --assistant_tabs_undo{req}-->  Tabs::restore_snapshot --> onAssistantPlan{req,status:"undone"} + onState
```
- `assistant_tabs_plan` vê só `id`, título e host (sem caminho, query ou corpo) de até 80 abas do workspace ativo; abas privadas e de agente nunca entram. Títulos e hosts vão dentro do cercado `<<<DATA nonce>>>` com nonce novo; o pedido do usuário fica fora. O modelo devolve só um array JSON `[{op,ids,arg}]`.
- `assistant::parse_plan`/`check_steps`: operações fixas `group`, `name_group`, `move_workspace`, `pin`, `close`; cada `id` precisa existir entre as abas enviadas. Operação desconhecida, id inexistente ou argumento inválido descarta o plano inteiro. `archive` é reconhecido mas recusado enquanto a issue #83 não existir (nada é aplicado).
- Nada roda até "Aplicar": o plano fica pendente no núcleo e é revalidado contra as abas vivas antes de executar. Fechar mais de 10 abas exige `confirm: true` (segunda confirmação na UI e no núcleo).
- Antes de aplicar, o núcleo tira `Tabs::snapshot` (campos de organização das abas, workspaces, modelo de agrupamento e pilha de fechadas). "Desfazer" restaura tudo na mesma sessão, inclusive reabrindo abas fechadas.
- Provedor em outro computador (`ProviderConfig::is_cloud`) devolve `cloud: true` e a UI mostra o aviso de que títulos e endereços saem da máquina; com provedor local (Ollama/LM Studio/loopback) o aviso não aparece. Sem provedor, nada sai e a UI orienta abrir as configurações de IA.

## Limites conhecidos
- O texto vem do extrator do modo leitura: páginas sem artigo claro (apps, painéis) podem sair vazias ou parciais.
- O link com `#:~:text=` depende de o trecho existir igual na página; se a página mudou, abre sem destacar.
- A URL lida é a da aba no momento do pedido; se a aba navegar durante a leitura, a citação aponta para o endereço antigo.
