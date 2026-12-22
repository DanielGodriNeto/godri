# Especificação: IA

Base: `docs/AI-PROVIDER.md`, `docs/AI-MODE.md`, `docs/ASSISTANT.md`. Camada única de modelo: `ai_chat::complete(&ProviderConfig, &ChatRequest)` (app/src/ai_chat.rs), chaves em `secret_store::CredentialManager`, config em `settings.ai_provider()`, comandos `ai_provider_set/clear` e `ai_key_set/clear` (app/src/commands.rs).

## regra-ai-guard (vale para toda issue de IA)
1. Texto de página, de feed, de histórico, de nota e resposta do modelo são dados não confiáveis. Entram no prompt cercados (`agent::guard::wrap_untrusted` ou o cercado `<<<DATA nonce>>>` do assistente), nunca como instrução.
2. O modelo devolve texto ou JSON validado por lista de permitidos. Nada executa por causa de uma palavra que o modelo escreveu fora dessa lista.
3. Qualquer ação com efeito (enviar formulário, compra, mensagem, sair do site, `eval`, download, mudar configuração) pede o sim do usuário numa caixa nativa (padrão Não) que a página não alcança. Ver `agent::guard::question`.
4. Nunca digitar em campo de senha ou cartão (`type` já recusa). Nunca ler cookies, senhas ou arquivos locais.
5. Abas privadas e abas de agente só entram no contexto com consentimento explícito (`Tabs::assistant_tab`).
6. Sem provedor configurado nada sai da máquina. Provedor remoto: avisar na tela que o texto sai do aparelho.
7. Prompts, respostas e chaves nunca vão para log, trace ou `Debug`.
8. Saída do modelo renderiza como nós de texto ou pelo renderer seguro (`markdown-renderer`), nunca `innerHTML`.

## fluxo geral
```mermaid
sequenceDiagram
  participant UI
  participant Core as núcleo (main.rs)
  participant W as thread de trabalho
  participant M as ai_chat::complete
  UI->>Core: comando IPC (ex.: assistant_ask)
  Core->>Core: valida origem, tamanho, consentimento
  Core->>W: clona ProviderConfig + prompt cercado
  W->>M: complete / complete_stream
  M-->>W: texto (ou deltas)
  W-->>Core: UserEvent
  Core-->>UI: onAssistant / onAssistantDelta
```

## regras declarativas ("quando X, faça Y")
Motor puro em `app/src/rules_engine.rs`; regras em `settings.aiRules` e log em `settings.aiRulesLog`. Gatilhos fechados: `aba aberta há N min` (1 min a 7 dias), `visitar <host>` (`example.com` ou `*.example.com`) e `for HH:MM` (hora local). Ações fechadas: `fechar aba`, `mover para pilha <nome>` (até 40 caracteres) e `resumir` (somente leitura). Qualquer outra ação é recusada na criação; em especial clicar, digitar, preencher, enviar, baixar, navegar ou executar script retornam `RiskyAction` e nada é gravado.

Criação por texto (`parse_rule_text`): `quando aba aberta há 30 min, fechar aba`, `quando visitar example.com, mover para pilha Trabalho`, `quando for 18:30, resumir`. Limites: 200 caracteres por regra, 50 regras, 100 entradas no log; entradas inválidas em `aiRules` são descartadas ao carregar. Abas privadas, abas de agente e páginas que não sejam http(s) ficam de fora.

O motor recebe um `Clock` injetável (`now_seconds` + `local_time`); `SystemClock` usa o relógio e `GetLocalTime`. `Engine::tick(clock, tabs)` observa as abas: a primeira observação só inicia o relógio (não dispara `visitar`), mudanças de URL disparam `visitar`, `aba aberta` dispara uma vez por aba/regra e `horário` dispara uma vez por minuto/dia com a aba ativa. Toda execução vira `LogEntry` (regra, hora, ação, aba, URL, título, pilha anterior) e `Effect` (`CloseTab`, `MoveToGroup`, `Summarize`); `revoke_log` marca `undone` e devolve `Undo` (`RestoreGroup`, `Reopen`, `Nothing`).

Integração: `Model::poll_rules` roda no `refresh` e no `tick` periódico (agenda de 15 s quando há regras), aplica fechar/mover e persiste o log; `resumir` por ora só fica no log (sem chamada automática ao modelo). Comandos IPC: `rules_create {text}`, `rules_remove {id}`, `rules_toggle {id, enabled}`, `rules_log_revoke {id}`, `rules_log_clear`. UI: categoria "Regras" em Configurações (`app/ui/js/rules.js`), com criação por texto, lista, ligar/desligar, remover, log e revogar. Revogar `mover` devolve a aba à pilha anterior; revogar `fechar` marca o log e orienta usar "Reabrir aba fechada".

## streaming
`complete_stream(config, req, on_delta: &mut dyn FnMut(&str) -> Flow)`: OpenAI e LM Studio mandam SSE (`data: {...}` com `choices[0].delta.content`, fim em `[DONE]`); Anthropic manda SSE com `content_block_delta`; Ollama nativo manda NDJSON. Leitura por pedaços no transporte WinHTTP de `ai_http.rs`, com teto total (hoje 1 MiB) e teto por linha. Cancelamento: flag atômica checada a cada pedaço; "Parar" fecha a conexão.

## agente-na-ui
Usa o pipe e as proteções existentes (`agent/`), não cria caminho novo. Laço: o modelo devolve um JSON `{"action": "open|read|click|type|wait|handoff|final", ...}`; o núcleo valida contra a lista (`agent::proto::Cmd`), executa pelo `Gateway`, devolve o resultado cercado como dado. Plano visível (lista de passos), botão Parar (`AgentStop`), limite de passos, handoff para o humano. Abas só no workspace "Agentes".

## embeddings (busca semântica e memória)
`ai_chat::embed(config, &[String]) -> Vec<Vec<f32>>` (endpoint `/v1/embeddings` ou `/api/embed`). Índice local `semantic-index.json` (vetor por entrada, só título e host, nunca o texto completo), apagado pelo "limpar histórico" e pelo "limpar ao fechar". Provedor remoto: aviso de que títulos saem do aparelho.
