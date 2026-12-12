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

## streaming
`complete_stream(config, req, on_delta: &mut dyn FnMut(&str) -> Flow)`: OpenAI e LM Studio mandam SSE (`data: {...}` com `choices[0].delta.content`, fim em `[DONE]`); Anthropic manda SSE com `content_block_delta`; Ollama nativo manda NDJSON. Leitura por pedaços no transporte WinHTTP de `ai_http.rs`, com teto total (hoje 1 MiB) e teto por linha. Cancelamento: flag atômica checada a cada pedaço; "Parar" fecha a conexão.

## agente-na-ui
Usa o pipe e as proteções existentes (`agent/`), não cria caminho novo. Laço: o modelo devolve um JSON `{"action": "open|read|click|type|wait|handoff|final", ...}`; o núcleo valida contra a lista (`agent::proto::Cmd`), executa pelo `Gateway`, devolve o resultado cercado como dado. Plano visível (lista de passos), botão Parar (`AgentStop`), limite de passos, handoff para o humano. Abas só no workspace "Agentes".

## embeddings (busca semântica e memória)
`ai_chat::embed(config, &[String]) -> Vec<Vec<f32>>` (endpoint `/v1/embeddings` ou `/api/embed`). Índice local `semantic-index.json` (vetor por entrada, só título e host, nunca o texto completo), apagado pelo "limpar histórico" e pelo "limpar ao fechar". Provedor remoto: aviso de que títulos saem do aparelho.
