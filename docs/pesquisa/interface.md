# Interface

## Pesquisa sobre o que se valoriza em navegadores
1. Abas verticais e barra lateral viraram commodity. O diferencial é a integração com espaços.
2. Extensões e fluxos existentes são requisito para trocar de navegador.
3. Customização é valorizada até virar labirinto. Presets ajudam.
4. IA empurrada gera rejeição. IA contextual e opcional gera adoção.
5. Um agente precisa mostrar passos, permitir pausa e pedir confirmação.
6. Privacidade e conta fazem parte da interface. "Sem conta" e "local" contam.
7. Espaço de tela é sagrado: painéis devem recolher e lembrar a largura.
8. Mudança visual sem caminho de volta gera revolta.

Padrões de IA que funcionaram: contexto escolhido por aba, visão dividida,
traço de ação visível e separação clara entre conversar e agir.

## Auditoria: HTML x nativa
A interface nativa virou padrão antes de ter paridade com a HTML. O que não foi portado sumiu.
O logo nativo ficou em um emblema antigo enquanto a HTML ganhou o tema Koi.
Os ícones estavam divididos: 67 SVG na versão web e 23 GDI na nativa.
Lição: portar com uma lista de paridade e uma fonte única de ícones.

## Ideias prioritárias para o agente
| Ideia | Por quê |
|---|---|
| Voo do agente | Cada passo visível na página, com pausar, corrigir e assumir |
| Circular para agir | Selecionar uma área e pedir ação sobre ela |
| Tarefa isolada com semáforo de risco | Mostra por que uma tarefa é arriscada |
| Paleta que arruma o navegador por frase | O agente controla abas e painéis |
| Gravar uma vez, repetir sem IA | Reduz lentidão e custo |

## Estética
- Fonte monoespaçada japonesa com licença OFL e grade 1:2.
- Katakana e efeito de chuva só em eventos, nunca como fundo permanente.
- Grade única de células, um acento, ASCII entre 6% e 15% de opacidade.
- Movimento só quando a IA está agindo.

## Crítica do mockup v4 (34 telas)
Resultado: 10 ruins, 24 a melhorar, nenhuma perfeita.

### Principais defeitos e correções
| Tela | Problema | Correção |
|---|---|---|
| Mesa do agente | Painel toma o lago | Bandeja no rodapé, largura limitada |
| Busca sem resultado | Enter mandava o texto à IA | Buscar na web primeiro; IA só por pedido explícito |
| Recibo | Painel largo com ações que a v1 não faz | Cabeçalho curto com o que foi lido e enviado |
| Configurações | Três colunas apertadas | Folha lateral única |
| Perfis | Cartões repetidos e sobreposição | Menu compacto |
| Janela estreita | Ilegível em 640 e 1000 px | Ordem fixa de sumiço; controles essenciais nunca somem |
| Histórico | Lista básica | Busca, grupos por dia, apagar e teclado |
| Mini player | Sem controles | Fora da v1; usar o PiP nativo |
| Barra de navegação | Cheia demais | Um botão de site à esquerda; sem selo de motor |

### Estados finais (rodada 2)
36 estados valem como referência. Nas 144 capturas: sem erro de console, sem rolagem horizontal,
sem botão sem rótulo e sem contraste baixo.

Regras para o porte:
- Em aba privada a koi continua visível e explica que a IA está desligada. Nada é coletado.
- Esc fecha o balão, o diálogo ou o resultado aberto.
- Aviso de login em HTTP informa que a senha vai sem proteção.

## Ferramentas de design avaliadas
Recomendadas, após revisão de segurança: Impeccable e o guia de motion da LottieFiles.
Para ícones: Tabler ou Phosphor, com Lucide de reserva.
