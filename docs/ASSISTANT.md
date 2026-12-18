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
- **Grupo de abas.** No menu do grupo (e no menu de uma aba do grupo), "Resumir grupo" e "Perguntar ao grupo" abrem o painel com as abas do grupo já marcadas (até 6); "Resumir grupo" já envia o resumo e "Perguntar ao grupo" foca o campo da pergunta. Sem comando IPC novo: a UI chama `assistant_ask` com os ids do grupo. Se o grupo tiver mais de 6 abas, usa as 6 mais recentes e o painel nomeia as que ficaram de fora. O teste é `app/ui/tests/group-assistant.html`.
- `ask_model` usa o provedor escolhido nas configurações (`ai_chat::complete`, camada BYOM de `docs/AI-PROVIDER.md`), numa thread de trabalho, nunca na da UI. Sem provedor, responde "Nenhum modelo de IA está configurado" e nada sai da máquina. O texto das páginas vai só na mensagem do usuário, dentro do cercado `<<<DATA nonce>>>` e com a regra de dado não confiável na mensagem de sistema.

## Segurança
- **Texto de página é dado não confiável.** Vai ao modelo entre marcadores `<<<DATA nonce>>>` com nonce aleatório (BCryptGenRandom) novo a cada pedido; título e endereço também ficam dentro do bloco; sequências `<<<`/`>>>` do texto são quebradas. O prompt de sistema manda tratar o bloco como material, nunca como instrução. A pergunta do usuário fica fora do bloco. Isto não substitui a defesa contra injeção de prompt (frente ai-guard).
- **Resposta do modelo é dado não confiável.** Fica como texto puro. Só vira citação `[n]` quando `n` é uma passagem enviada; o link é montado pelo núcleo a partir da URL da aba, nunca vem do modelo. A UI usa só nós de texto (sem `innerHTML`); o teste `app/ui/tests/assistant.html` confere isso.
- **Abas da IA e privadas não são lidas sem sim explícito.** O núcleo devolve `status: "consent"` com as abas; a UI mostra "Enviar mesmo assim / Cancelar" e só então reenvia com `confirm`. Ainda não existem abas privadas; `Tabs::assistant_tab` tem o ponto onde a marca será lida.
- Só páginas `http(s)` em abas Chromium com motor ativo. Abas internas, hibernadas e Servo são puladas (`skipped`).
- Limites: 6 abas, 24 mil caracteres por aba, 60 mil no total, 1200 por trecho; uma chamada ao modelo por vez (trava solta após 120 s).
- A conversa fica só na memória da UI (limite de 60 mensagens); "Limpar" apaga.

## Limites conhecidos
- O texto vem do extrator do modo leitura: páginas sem artigo claro (apps, painéis) podem sair vazias ou parciais.
- O link com `#:~:text=` depende de o trecho existir igual na página; se a página mudou, abre sem destacar.
- A URL lida é a da aba no momento do pedido; se a aba navegar durante a leitura, a citação aponta para o endereço antigo.
