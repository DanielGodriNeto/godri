# Desempenho

## Medições

### Inventário de ações (2026-12-17 e 18)
- 184 ações no inventário. Na rodada principal: 137 medidas e 47 sem medição.
- Nenhuma ação chegou a 100x. 6 atingiram um piso comprovado. O restante ficou aberto.
- A suíte automática completou 87/87 ações em 3 de 3 repetições nos dois binários comparados.
- O binário base da época caía (`0xC0000374`) ao abrir a primeira página Chromium. O de integração não.
- Limites: ações curtas incluem trabalho de fundo do WebView2; o controle por HTTP soma 10 a 30 ms.
- Várias ações de UI foram medidas na interface WebView2 de reserva, não na nativa.
  Os 35 a 40 ms de WebView2 podem não existir no caminho nativo.

### Ociosidade (janela minimizada, 3 execuções, amostra de 35 s)
| Build | Ciclos (mediana) | Trocas de contexto (mediana) |
|---|---:|---:|
| Antes | 135 milhões | 19 |
| Depois do trabalho de ociosidade | 4,8 milhões | 2 |

Ganho observado: cerca de 28x menos ciclos. As trocas de contexto são ruidosas.

### O que o harness de base não mede
- Só mede o tempo até a primeira pintura, sem tempo por interação.
- GPU com uma única amostra curta. CPU e disco podem perder processos que encerram entre amostras.
- Não mede rede, quadros de página, tempo de fechamento nem consumo por aba.

## Gargalos identificados

### Partida
1. Abas passadas pela linha de comando eram criadas todas antes da primeira pintura.
   Criá-las preguiçosas torna a primeira pintura quase constante.
2. A janela ficava visível antes de pintar.
3. Leituras síncronas e duplicadas na thread de UI antes da primeira pintura.
4. Pré-aquecimento dos motores na thread de UI logo após a pintura (276 a 330 ms frios).

### Abas e memória
- Abrir 10 ou 100 abas ativava cada uma em sequência.
- O teto de abas vivas só agia depois de minutos de ociosidade.
- O tick de 30 s media memória, regravava feeds e reenviava estado.
- Fechar aba derruba o motor; capturar miniatura em toda troca custa caro.

### Rede e carregamento
- O filtro de requisições era registrado mesmo com o bloqueador desligado.
- O roteador automático usa uma lista fixa de hosts para o Chromium.
- Sem preconnect ou prefetch de DNS na página inicial nativa.
- Riscos: um filtro de requisições pode travar Service Workers no WebView2;
  iframes de outra origem escapam do filtro antigo; flags de navegador podem mudar entre versões.

### IA, disco, fundo e binário
| Área | Gargalo | Correção proposta |
|---|---|---|
| Tradução | Até 12 chamadas em sequência | Blocos em paralelo, com limite |
| IA | Nova conexão e corpo inteiro por chamada | Reusar sessão e usar streaming |
| Histórico | Arquivo inteiro gravado no loop de eventos | Gravação incremental fora do loop |
| Feeds | Rodada sequencial e cache regravado | Poucos workers e revalidação |
| Bloqueador | Cache de cerca de 8 MB lido de forma síncrona | Leitura fora do caminho crítico |
| Downloads | Até 128 threads, estado regravado a cada 1 MiB | Menos sessões e gravações |
| Binário | LTO, PGO e alocador não medidos | Medir antes de adotar |

## Piso físico: onde 100x é possível

| Eixo | 100x possível? | Onde |
|---|---|---|
| RAM | Sim, por aba descartada | Instantâneo no lugar do motor vivo |
| CPU | Sim, no trabalho próprio ocioso | Zero trabalho quando parado; repintar só o que mudou |
| GPU | Não como meta | A interface GDI já mede 0% de GPU |
| Partida | Só na escala com o número de abas | Criação preguiçosa |
| Abrir aba | Em aba de fundo | A página pronta continua pagando o motor |
| Carregamento | Não no primeiro | Sim na volta a uma aba restaurada |

Regra: ganho sobre uma base quase zero não vale nada. Importa o trabalho útil removido.

## Apostas de maior retorno
1. Tirar o pré-aquecimento do manipulador de digitação da barra de endereço.
2. Gravar o histórico com prazo curto em um worker.
3. Medir a hibernação na interface nativa, não na de reserva.
4. Paralelizar a limpeza de arquivos no encerramento.
5. Capturar miniatura só sob demanda.

## Velocidade do backend (ordem sugerida)
1. Omnibox nativa com histórico local.
2. Pré-aquecimento fora do caminho do primeiro quadro.
3. Parar a animação koi sem foco.
4. Gravador único em disco.
5. Sem miniatura no modo nativo.
6. LTO no release.
7. Um refresh por volta do loop.
8. Um único worker de sugestões remotas.

## Renderização da interface nativa
- GDI em software, com repintura completa da janela como custo dominante.
- Ordem recomendada: dano parcial, cache de objetos GDI, pular estado sem mudança visual,
  rolagem e edição da omnibox. Direct2D só se a medição ainda apontar a pintura.
