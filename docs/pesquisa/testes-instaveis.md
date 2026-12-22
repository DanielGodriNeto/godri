# Testes instaveis da suite do godri

Base: `521408d`. Ambiente: Windows 11 com antivirus ativo.

## Corrigidos (causa no teste)

| Teste | Causa | Correcao |
|---|---|---|
| `ai_mcp` (2) | Um filtro de loopback reescreve a resposta com `Content-Length` em `POST /mcp`: vira `Transfer-Encoding: chunked` sem os blocos. | O servidor falso responde em chunked. |
| `obscura::mcp` (reset 10054) | O servidor falso fechava o socket logo apos escrever. | Fecha a escrita e espera o cliente fechar. |
| `obscura::mcp` (assert < 3 s) | Relogio de parede sob carga. | Conta as tentativas. |
| `translate` (chamada limitada) | Corrida no teste: outra thread pegava um bloco antes de o 429 ser registrado. | O teste espera o registro. |
| `scriptlet_browser` (TIMEOUT 25 s, visto em outra branch) | Muitos Chrome headless abrindo juntos (inferido). | Um Chrome por vez. |

## Aberto: `download_accel` com `Err(Network)`

- Erros do WinHTTP: `0x80072EE2` (tempo esgotado) e `0x80072F78` (resposta invalida).
- O servidor de teste aceita a conexao e recebe zero bytes, ate reset ou tempo esgotado.
- `loopback-perda.py` reproduz sem codigo do Godri. Numa execucao de 100 s: 31 pedidos ok; dezenas presos, com o servidor sem os 2 ultimos bytes do pedido ou sem byte nenhum.
- Respostas pequenas (2 bytes) nao falharam: 0 em 480.
- Qual programa filtra o loopback nao foi provado.
- Fechar o socket com calma no servidor de teste nao mudou a taxa de falha.
- Duas suites completas: 2 falhas e 1 falha, todas deste tipo.

## Riscos no produto (nao alterados)

1. Corrigido: cada segmento tenta de novo quando a conexao cai (3 quedas seguidas sem gravar encerram). O download simples (arquivo pequeno ou servidor sem `Range`) ainda nao tenta de novo.
2. Corrigido: o estado salvo so conta bytes ja gravados. Disco cheio nao foi reproduzido.
3. `obscura::mcp::require_token` tratava erro de transporte como servidor sem protecao (a conexao ja era recusada). Corrigido: retorna `Transport`. Teste executado: 84 ok, 0 falhas (debug).
4. Com o filtro acima, um servidor MCP local em `/mcp` que responda com `Content-Length` nao conecta.

## Outras falhas vistas, sem correcao

- `metrics::tests::tree_snapshot_includes_this_process_with_counters`: `snap2.cycles >= snap.cycles`. Provavel causa: processos filhos de outros testes terminam entre as duas leituras.
- `secret_store::...imported_password_round_trips_and_cleans_up`: uma vez. Usa uma conta fixa no cofre do Windows.
