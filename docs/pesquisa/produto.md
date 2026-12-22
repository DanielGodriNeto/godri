# Produto

## Paridade com navegadores de referência (2026-12-18)
Confirmados por código, testes e, na maioria, pelo executável: abrir e navegar, abas em
vertical, pilha e grupo, painéis, histórico, favoritos, downloads, busca na página, zoom,
leitor, bloqueador, atalhos e gestos. A única função ausente era perfis, entregue depois.

## Perfis
- Opção A, adotada: cada perfil é uma raiz de dados escolhida no início do processo
  (`--profile <nome>`), com registro local e validação do nome.
- Opção B: troca dentro do mesmo processo. Mais complexa e mais arriscada.
- Decisão: chaves de IA e canal do agente são compartilhados entre perfis (ver `docs/IPC.md`).

## Triagem das 120 issues abertas (2026-12-18)
| Grupo | Quantidade | Conteúdo |
|---|---:|---|
| A | 22 | Funções e bugs perceptíveis |
| B | 26 | Micro-otimizações, quase todas em piso de medição |
| C | 24 | Acabamento |
| D | 48 | Ideias futuras ou fora de escopo |

Prioridades apontadas: edição real na omnibox, painéis com dados reais, abas privadas completas,
limpeza ao fechar, regras de hibernação, importação, verificação de rede da busca por agente
e tradução em paralelo.

## Comparação para o README
Protocolo: blocos curtos de no máximo 25 minutos no total, perfis descartáveis,
contagem de falhas sempre publicada e capturas só com dados fictícios.
Ainda não há resultado comparativo publicado.

## Build incremental no Windows
1. Separar crates e medir por peça.
2. Usar `rust-lld` e desligar LTO no desenvolvimento.
3. Perfil rápido para o ciclo diário.
4. Cache de compilação.
5. Só então reescrever o que a medição apontar.

Inspirações de interface compatíveis com a licença MIT, sempre com crédito:
Chromium (BSD), Ladybird (BSD) e Electron (MIT).
