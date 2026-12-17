# Pesquisa: avaliar o agrupamento de abas com sessões reais (issue #48)

Pesquisa de 2026-12-12. Leitura do código (`app/src/grouping.rs`, fixture `app/src/grouping/fixtures/tabs.tsv`) e de literatura sobre anonimizar histórico de navegação. Nada foi coletado nem medido.

## Pergunta

O corpus de teste tem 306 linhas sintéticas e inventadas (portões: precisão treinada 0,904, recall 0,968, portão 0,90). Como medir a precisão com abas reais do próprio usuário, sem que dado de navegação saia da máquina nem entre no repositório público?

## Fatos do código que mudam o desenho

1. O modelo **não usa só o host**. `grouping::tokens(url, title)` usa rótulos do host, host inteiro, palavras do caminho e palavras do título. A proposta da issue (exportar `(host, grupo)`) mede um modelo diferente do que roda. Título e caminho são o dado mais sensível.
2. Os rótulos reais vêm do `groups.json` local (`GroupModel::learn`/`relocate`). Pelos princípios do projeto, grupos automáticos são **aceitos por padrão**. Rótulo "aceito sem olhar" repete a previsão do próprio modelo e infla a precisão (viés de confirmação). Só rótulo criado ou movido à mão é verdade de campo.
3. O teste atual (`mod eval`, `include_str!` da fixture) roda em `cargo test`. Um arquivo real não pode ficar no repositório; precisa entrar por caminho externo.

## Opções

| Opção | O que faz | Prós | Contras |
|---|---|---|---|
| A. Exportar `(host_hash, grupo)` com sal (proposta da issue) | Gera TSV com host salgado | Arquivo menor | Mede o modelo errado (sem título e caminho). Hash de host se desfaz por dicionário: o espaço de hosts é pequeno e enumerável, e histórico "hasheado" foi reconstruído em ataques publicados (FLoC, estudo da PoPETs 2023). Sal vazado ou fixo não protege. |
| B. **Avaliação local sem exportar**: um comando lê as abas e rótulos locais, roda a mesma avaliação em validação cruzada e imprime só números agregados | Dado nunca sai do disco do usuário; mede o modelo real, com título e caminho | Sem hash para quebrar; simples; reaproveita `mod eval` | O relatório não mostra linhas, então depurar erro exige olhar localmente |
| C. Telemetria opt-in com privacidade diferencial local | Coleta agregada de muitos usuários | Escala | Complexidade alta, base de usuários inexistente hoje, risco de privacidade alto para ganho baixo |
| D. Corpus sintético maior, gerado por modelo | Mais linhas inventadas | Público e seguro | Continua sintético: não responde à pergunta |
| E. Conjuntos públicos de navegação | Usar dados abertos | Público | Não achei conjunto público atual com título e grupo; **não verificado** |

## Viabilidade e risco

| Opção | Viabilidade | Risco de segurança/privacidade |
|---|---|---|
| A | 80% | 35%: reidentificação por dicionário, e o dado ainda sai do app |
| B | 90% | 5%: só se o usuário colar saída ou arquivo no repositório; o relatório não contém hosts nem títulos |
| C | 20% | 40% |
| D | 95% | 0%, mas não responde |
| E | 15% | 5% |

Estimativas minhas.

## Recomendação

Opção B, com três regras:

- **Nada sai da máquina.** O comando lê a sessão e o `groups.json` do perfil local e pode ler um TSV externo (variável de ambiente com caminho fora do repositório). A saída é só precisão e recall por grupo (nome do grupo trocado por índice) e o delta contra a fixture.
- **Rótulo manual apenas.** Registrar a origem do rótulo (criado/movido à mão x aceito de sugestão) e avaliar só os manuais; senão o número volta inflado.
- **Dividir por host** na validação cruzada (todas as abas do mesmo host na mesma dobra), para não medir memória de host.

O hash do host da issue original fica descartado: não protege e mede o modelo errado.

Antes de rodar, #45 (peso por host) deve estar integrado, para não avaliar duas vezes.

## Issues derivadas

- M1b: comando local de avaliação do agrupamento com dados reais (sem exportar).
- M1b: registrar a origem do rótulo (manual x aceito de sugestão).

## Fontes

- Reidentificação de histórico "anonimizado" por hash: artigo sobre ataques ao FLoC, PoPETs 2023, https://crysp.petsymposium.org/popets/2023/popets-2023-0101.pdf; e FLAIM, https://arxiv.org/pdf/cs/0606063 (hostnames enumeráveis, recomenda HMAC com segredo). Acesso 2026-12-12 via busca; só os resumos dos resultados foram lidos, não os PDFs inteiros.
- Código: `app/src/grouping.rs` (`tokens`, `GroupModel`, `mod eval`).
