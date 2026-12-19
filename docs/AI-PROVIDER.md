# Provedor de modelo de IA (BYOM)

O usuário escolhe o modelo: local (Ollama, LM Studio) ou API (compatível com OpenAI, Anthropic). O resto do app usa **uma** chamada, `ai_chat::complete`. Padrão: nenhum provedor (IA desligada). Quem já usa o app não muda nada.

## Interface para as outras frentes (Rust, núcleo)
```rust
// settings: provedor escolhido, ou None (padrão, ou configuração inválida)
let config: Option<ProviderConfig> = model.settings.ai_provider();

// numa thread de trabalho, nunca no laço da UI (bloqueia, até 120 s)
let answer: Result<String, AiError> = ai_chat::complete(&config, &ChatRequest {
    messages: vec![Message { role: Role::System, content: "...".into() },
                   Message { role: Role::User,   content: "...".into() }],
    max_tokens: 512,                  // limitado a 8192
});
```
- `ProviderConfig` é `Clone + Send`: clone na thread da UI e entregue à thread de trabalho.
- `AiError`: `NoProvider`, `MissingKey`, `KeyNeedsHttps`, `NotLocal`, `EmptyRequest`, `Network`, `Status(u32)` (401 costuma ser chave errada), `BadResponse`, `TooBig`. Nenhum guarda texto do prompt, da resposta ou da chave.
- v1 não faz streaming (resposta inteira, até 1 MiB). Não há `complete` assíncrono: quem precisa avisar a UI usa um `UserEvent` novo, como as sugestões de busca.
- Testes das outras frentes: `ai_chat::complete_with(config, &MemoryStore, &transport, &req)` aceita um transporte falso.

## Mensagens de erro para o usuário
`AiError::user_message() -> UserMessage { text, action }`. O texto é fixo (`&'static str`): nunca leva corpo da resposta do provedor, prompt nem chave. `action` é `OpenSettings` quando a correção está nas configurações; a UI mostra o botão "Abrir configurações de IA". O assistente e a tradução recebem `{status:"error", message, action}` (`assistant::model_error_json`).

| Erro | Frase | Ação |
|---|---|---|
| sem provedor | Nenhum modelo de IA está configurado | configurações |
| sem chave | Falta a chave de API deste provedor | configurações |
| chave + HTTP | Há uma chave salva, mas o endereço usa HTTP | configurações |
| HTTP fora do loopback | O endereço usa HTTP, que só vale para este computador | configurações |
| pedido vazio | O pedido veio vazio | nenhuma |
| 400 | O provedor recusou o pedido por ser inválido | nenhuma |
| 401, 403 | O provedor recusou a chave | configurações |
| 404 | O provedor não achou o modelo ou o endereço | configurações |
| 408 | O provedor demorou demais para responder | nenhuma |
| 429 | O limite de uso ou a cota do provedor acabou | nenhuma |
| 5xx | O provedor está com problema agora | nenhuma |
| outro status | O provedor devolveu um erro inesperado | nenhuma |
| rede, TLS, tempo esgotado | Não consegui falar com o provedor, ou ele demorou demais | nenhuma |
| resposta fora do formato | A resposta do provedor veio fora do formato esperado | configurações |
| resposta grande demais | A resposta passou do tamanho permitido e foi descartada | nenhuma |

## IPC para a UI
Comandos `ai_provider_set`, `ai_provider_clear`, `ai_key_set`, `ai_key_clear` (ver `docs/IPC.md`). Em `state.ai` a UI recebe `configured`, `ready` (provedor válido e, se for remoto, com chave), `kind`, `baseUrl`, `model`, `needsKey` e `keyHints` (`"••••1234"` por provedor). A UI nunca recebe uma chave.

## Regras de segurança (checklist)
- [x] Chaves só no Windows Credential Manager (`Godri/ai/<provedor>`), nunca em `settings.json`, log, trace, Debug, IPC ou estado da UI. `Secret` não tem `Serialize` e o `Debug` esconde o texto. `Settings::from_value` remove qualquer campo extra de `aiProvider` (inclusive uma chave colada por engano).
- [x] A mensagem da UI (`UiBody`) esconde o conteúdo no `Debug`, porque `ai_key_set` carrega a chave.
- [x] Remoto: só HTTPS. HTTP só para IP de loopback literal (127.0.0.0/8, `::1`) ou o nome exato `localhost`. `localhost.evil.com`, `x.localhost` e IPs de rede local são recusados. Ollama e LM Studio só aceitam loopback. Sem usuário/senha, query ou fragmento na URL.
- [x] `localhost` é resolvido uma vez, todos os endereços têm de ser loopback, e a conexão vai para o IP (sem nova resolução).
- [x] A chave nunca vai numa requisição sem HTTPS: chave salva + endereço http = `KeyNeedsHttps`, sem enviar nada. Provedores locais nunca leem chave.
- [x] Sem redirecionamentos (a chave não pode seguir um) e sem cookies. Chave só ASCII imprimível (sem quebra de linha: não forja cabeçalhos). Nome de modelo só `[A-Za-z0-9._:/@-]`.
- [x] Prompts e respostas não são registrados; os erros não carregam texto da rede.
- [x] Configuração inválida ou ausente volta para o padrão (IA desligada), nunca meio aplicada.

## Limites conhecidos
- A tela fica em Configurações > Modelo de IA (`ai-settings.js`). Provedor remoto mostra o aviso de que o texto das páginas sai do computador. O endereço aparece em destaque, com aviso se o nome tiver caracteres fora de ASCII (punycode). A tela mostra só "••••1234"; a chave nunca volta para a UI.
- Uma UI comprometida pode apontar `base_url` para um servidor HTTPS do atacante e enviar o prompt para lá. A chave só sai se o usuário a salvou para aquele provedor. O token de DevTools (`GODRI_DEVTOOLS_PORT`) dá acesso à UI: nunca ligar no uso normal.
- A chave fica num `String` normal durante a chamada (não é zerada na memória).
- O botão "Testar conexão" (`ai_test`, resposta `onAiTest`) envia um pedido mínimo (8 tokens) com limite de 15 s por fase, uma chamada por vez, e mostra só frases fixas.

## Busca semântica no histórico (opt-in)

Em Configurações > Barra de endereço e busca, "Busca semântica no histórico" fica **desligado por padrão**. Desligado (ou sem provedor configurado), nenhum título, endereço ou consulta é enviado ao provedor.

Ligado, com um modelo configurado:

- Índice local em `semantic.bin` no perfil (vetor por entrada; título curto, host e id do histórico, nunca o endereço completo, o caminho, a query, a página ou credenciais). Busca por força bruta (cosseno) até 20 mil itens.
- Para o provedor sai só o título e o host da página visitada (resumo curto; nunca URL com `?`, `#`, caminho ou `usuário:senha@`) e o texto digitado na barra para virar vetor de consulta. Provedor remoto: esses textos saem do computador.
- Nunca entram no índice: aba privada, aba de agente, página que exigiu `Authorization` e vetor vazio/inválido.
- Apagar o histórico (`HistoryClear`) e "Limpar ao fechar" com histórico marcado apagam `semantic.bin`; tirar uma URL do histórico também tira o vetor dela.
- Limites: a consulta e o índice usam o mesmo endpoint de embeddings do provedor escolhido (`/v1/embeddings` em OpenAI/LM Studio, `/api/embed` em Ollama; Anthropic não tem endpoint de embeddings e é recusado). O texto da página em si nunca é indexado nem enviado.
