# Onda 5: o que Arc, Zen, Brave, Opera, Edge, Floorp, Dia e SigmaOS têm que o Godri não tem

Pesquisa de 2026-12-12 (issues #78 e #79). Só leitura de documentação pública e notas de versão. Nada foi instalado nem executado. Formato das tabelas segue `docs/research/vivaldi-gap.md`.

Legenda. **Tem no Godri?** S = sim, P = parcial, N = não. **Esforço** P = pequeno (dias), M = médio, G = grande. **Valor** 0 a 5 (diferencial real e IA pesam mais). Referência `#N` é issue já aberta; as novas estão no top 15.

## Estado de cada navegador (dez/2026)

- **Arc**: encerrado. Anúncio em 22/10/2026; contas novas fechadas; Arc Search perdeu IA e login em 23/11; para de funcionar em 22/12/2026 e apaga dados em 30 dias. A empresa migrou para o Dia e oferece exportar Spaces, pastas e grupos para ele. Leitura: o público do Arc está sem casa; copiar o que ele tinha de melhor (Boosts, pastas, Spaces) tem demanda real. Fonte: Android Authority, "Arc browser shutting down December 2026".
- **Dia** (Atlassian comprou a The Browser Company por US$ 610 mi): AI-first, Windows e Mac. Log de versões em diabrowser.com/updates.
- **Zen**: Firefox 161, versão 1.25b (29/11/2026). Notas em zen-browser.app/release-notes.
- **Floorp**: 12.21.x (dez/2026), Firefox 161; pausou funções novas para focar em estabilidade (12.21.2). Notas no GitHub Floorp-Projects/Floorp.
- **Brave**: desktop 1.101.x (9/12/2026). Notas em brave.com/latest.
- **Opera**: Opera One R3 (jan/2026), GX Playground (abr/2026), Neon (assinatura, agente). Blog e imprensa da Opera.
- **Edge**: Copilot Mode, Journeys, Actions (prévia nos EUA), Scareware blocker. Blog Windows Edge Dev e página de recursos do Edge.
- **SigmaOS**: Mac, WebKit, assistente Airis; sinais de queda de uso em 2026. Fontes só de agregadores; **baixa confiança**, nada de oficial achado para 2026.

## Arc

| Feature | Descrição | No Godri? | Esforço | Valor |
|---|---|---|---|---|
| Boosts | CSS, fonte, cor e "zap" de elementos por site; Boost por IA | N (novo #82, #84) | M | 5 |
| Spaces | Áreas com tema próprio, abas e pastas | S (workspaces) | - | - |
| Pastas e abas fixas | Fixas por espaço, pastas aninhadas | S/P (2 níveis; Essentials global = N) | P | 2 |
| Little Arc | Janela mínima ao abrir link de outro app | N (ver Zen "Little") | M | 3 |
| Peek | Prévia de link em sobreposição | N (novo #85) | M | 4 |
| Arquivar abas sozinho | Abas paradas viram arquivo | N (novo #83) | M | 3 |
| Easels, Notes | Quadro livre de capturas | N | G | 1 |
| Ask on page, renomear downloads por IA | IA sobre a página; rótulos | P (assistente; sem renomear) | P | 2 |
| Command bar | Paleta de tudo | S (Ctrl+K) | - | - |
| Picture in Picture automático | Vídeo flutuante ao trocar de aba | N (#71) | M | 3 |

## Dia

| Feature | Descrição | No Godri? | Esforço | Valor |
|---|---|---|---|---|
| Skills (v1.2.0 Windows, 15/10/2026) | Comandos de IA salvos, próprios | N (novo #87) | M | 5 |
| Chat gerencia grupos de abas (Mac 1.56) | Pedido em texto vira organização | N (novo #88; grupos locais já existem) | M | 4 |
| Arquivo automático de abas (Mac 1.61, Win 1.7) | A cada 2 h, limite de 8 h opcional | N (novo #83) | M | 3 |
| Conexão com apps (Outlook, Teams, Figma, Google Chat) | IA lê dados dos apps logados | N | G | 2 (risco alto) |
| Memória | Retirada na 1.50: apaga os dados | P (#21 prevê memória com escolha) | - | lição: manter opcional e apagável |
| Busca no histórico e em chats por data, título, URL | Chat lê o histórico | P (#22) | M | 3 |
| Pré-visualização de abas, grupos e painéis (Win 1.6) | Hover | S/P (#52) | P | 2 |
| Fila e direção de mensagens do chat | Enfileirar, editar, parar e retomar | P (#17 streaming) | P | 2 |
| Atalhos próprios com conflito (Win 1.7) | Editor com detecção | P (S7) | P | 2 |
| Grupos aninhados até 8 níveis | Hierarquia | P (2 níveis) | M | 1 |

## Zen

| Feature | Descrição | No Godri? | Esforço | Valor |
|---|---|---|---|---|
| Glance | Link em sobreposição (Shift+clique em 1.25b) | N (novo #85) | M | 4 |
| Split View | Panes com barra e menu de layout próprios (1.26b), Alt+clique | P (tiling 2 a 4; #55, #57) | M | 3 |
| Live Folders (1.19b) | Pasta cheia por GitHub issues, PRs ou RSS | N (novo #86) | M | 3 |
| Boosts (1.20b) | Cor, fonte, zap, escuro automático, compartilhar | N (novo #82) | M | 5 |
| Space Routing (1.21b) | Link de um site abre no espaço certo | N (novo #95) | P | 3 |
| Little Zen (1.25b) | Janela pequena de consulta, atalho global | N | M | 3 |
| Sincronizar spaces entre dispositivos (1.22b), travar spaces (1.26b) | Sync e proteção | N (sync adiado, #80) | G | 2 |
| Essentials | Abas fixas globais entre spaces | N | P | 3 |
| Compact mode | Barra some e volta na borda | P (#54, #62) | M | 3 |
| Mods (loja) | CSS e ajustes da interface | N (novo #92) | M | 4 |
| Temas: granulação, squircle, janela de configurações própria | Visual | P (editor de tema) | P | 2 |

## Brave

| Feature | Descrição | No Godri? | Esforço | Valor |
|---|---|---|---|---|
| Shields | Bloqueio de anúncios, rastreio, scriptlets | P (#33, #34, #35) | M | 4 |
| Leo, BYOM, descoberta de modelos Ollama | Assistente com modelo do usuário e tools | P (#15, #16, #17) | M | 4 |
| Ask Brave na barra de endereço | Palavra-chave que abre pergunta com IA | N (novo #94) | P | 4 |
| Navegação por IA em perfil isolado + verificador de alinhamento | Segundo modelo confere cada ação sem ver a página | P (agente com guard; sem verificador; novo #89) | M | 5 |
| Containers (1.92) | Cookies e armazenamento por aba | N (#80, decisão de perfis) | G | 3 |
| Tor em janela privada | Janela com Tor | N | G | 2 |
| Shred | Apaga os dados do site com um clique | P (limpar ao fechar #28) | P | 3 |
| Origin | Versão mínima paga, sem extras | N (não é função) | - | 1 |
| Focus Mode, abas verticais, VPN com killswitch | Foco e rede | P (#62, #54) / N | M | 2 |
| Memória local do Leo | Preferências no aparelho | P (#21) | M | 3 |

## Opera / Opera GX / Neon

| Feature | Descrição | No Godri? | Esforço | Valor |
|---|---|---|---|---|
| Tab Islands com nome e cor; IA no contexto da ilha (One R3) | Grupos com IA | P (grupos sim; IA por grupo = N, novo #96) | P | 4 |
| Split screen de 4 abas, barra única (R3) | Grade | P (#55, #57) | M | 3 |
| Browser Connector (MCP) no One e no GX (abr/2026) | Cliente de IA externo lê abas e age | N (novo #90) | M | 4 |
| Neon: agentes Chat, Do, Make, pesquisa profunda em 1 min | Agente em nuvem | P (agente e pesquisa Obscura locais) | G | 3 |
| Seletor de modelo no chat, troca no meio da conversa | Várias IAs | P (#15) | P | 3 |
| GX Panic Button (F12), Fake My History, Playground | Esconde tudo com uma tecla | N | P | 2 |
| Flow, Workspaces, Aria | Compartilhar com o celular; IA própria | N / P | G | 1 |
| Controle de CPU, RAM, rede (GX) | Limitadores | P (teto de memória, hibernação) | M | 2 |

## Edge

| Feature | Descrição | No Godri? | Esforço | Valor |
|---|---|---|---|---|
| Copilot Mode: Actions e Journeys | Agente que age; retomar assuntos do histórico | P (agente sim; Journeys = N) | G | 3 |
| Journeys | Agrupa navegação passada em projetos retomáveis | N (cabe em #22 + #83) | M | 3 |
| Scareware blocker | Fecha páginas de golpe em tela cheia (local) | N (novo #91) | M | 4 |
| Remix, resumo, comparar entre abas | IA na página | P (assistente multi-aba) | P | 3 |
| AI Theme Generator | Tema por descrição | N (novo #93) | P | 2 |
| Edge Secure Network, Enhanced security | VPN e modo estrito | N (#80, #36) | G | 2 |
| Collections | Coleções de itens | S/P (favoritos, pastas); a Microsoft sinalizou a retirada | - | - |
| Cupons, Image Creator | Compras e imagem | N | - | 0 |

## Floorp

| Feature | Descrição | No Godri? | Esforço | Valor |
|---|---|---|---|---|
| Workspaces com backup v2 e sync de abas selecionadas (12.21) | Espaços, backup e sync | P (workspaces; sem backup/sync) | M | 2 |
| Split View até 4 panes, vertical, horizontal, grade (12.12) | Layouts | P (#55, #57) | M | 3 |
| Zen Mode | Sem avisos, interface mínima | P (#62) | P | 2 |
| Command Palette (12.14) | Paleta | S | - | - |
| Barra lateral flutuante, gestos nativos | Painéis | S/P | - | - |
| Extensões do Chrome (12.11) | Instalar CRX | P (#64, #65) | M | 3 |
| Temas Lepton em desuso, só Proton (12.21.3) | Lição: customização por CSS de motor quebra a cada versão | - | - | lição para #92 |
| Papéis de parede por hora e estação | Visual | N | P | 1 |

## SigmaOS (baixa confiança)

| Feature | Descrição | No Godri? | Esforço | Valor |
|---|---|---|---|---|
| Workspaces e abas verticais | Espaços e barra lateral | S | - | - |
| Airis: resumo, "Look it up", resumos interativos | IA na página | S/P (assistente) | - | - |
| Bloqueador embutido, sync entre aparelhos | Padrão | P / N | - | - |
| Notas: o Godri já aponta #81 e #69 | - | - | - | - |

Sem fonte oficial de 2026 achada para o SigmaOS; usado só para comparar, sem gerar issue.

## Itens que já têm issue (não duplicados)

Abrir em segundo plano (#51), miniaturas de aba (#52), barra vertical que expande (#54), tiling por arrastar (#55) e grade livre (#57), Follower Tab (#56), gestos (#58), PWA (#60), barra editável (#61), esconder UI (#62), layouts salvos (#63), extensões (#64, #65), clima (#66), relatório de privacidade (#67), tarefas (#68), notas (#69, #81), histórico (#70, #22), PiP (#71), tema por arquivo (#72), bloqueador (#33 a #35), banners de cookies (#31), DoH (#37), agente na UI (#20), memória (#21), automações (#24), formulários (#23), abas privadas (#25 a #27), perfis e VPN (#80).

## Personalização (issue #79)

| Eixo | Quem faz melhor | No Godri | Decisão |
|---|---|---|---|
| Ajuste por site (cor, fonte, zap, CSS) | Arc, Zen (Boosts) | N | #82 e #84 |
| CSS da interface | Zen (Mods), Floorp (Lepton, em desuso) | N | #92, só CSS, sanitizado |
| Tema por descrição | Edge | N | #93 |
| Tema por arquivo | Vivaldi, Zen | #72 | já aberta |
| Barras e atalhos editáveis | Vivaldi, Floorp, Dia | P (#61, S7) | já abertas |
| Páginas iniciais, speed dials | Vivaldi, Opera | S | nada novo |
| Layouts de abas, split | Zen, Floorp, Opera | P (#55, #57, #63) | já abertas |
| Perfis visuais e Containers | Brave, Zen, Firefox | N | #80 |
| Roteamento de link por espaço | Zen | N | #95 |

## Top 15 recomendado

Critério: diferencial real, IA, custo. Ordem por valor para o Godri (que é híbrido Servo e Chromium, com IA e agente próprios).

1. **#87 Skills de IA** (Dia). IA do usuário, sob medida; barato sobre o assistente que já existe.
2. **#94 Perguntar à IA da barra de endereço** (Brave Ask). Entrada mais rápida para a IA; esforço pequeno.
3. **#82 Boosts por site** (Arc, Zen). Diferencial visual que o Arc deixou órfão; funciona bem no Chromium.
4. **#89 Verificador de alinhamento do agente** (Brave). Fecha furos conhecidos (#10, #13) com defesa em profundidade; segurança é nosso argumento de venda.
5. **#84 Boost por IA** (Arc, Edge Remix). Junta IA e Boosts; depende do #82.
6. **#85 Glance** (Zen, Arc Peek). Ganho de uso diário; esforço médio.
7. **#88 Comandos de abas em linguagem natural** (Dia). Usa o agrupamento local que já existe.
8. **#96 Assistente por grupo de abas** (Opera). Esforço quase só de UI; valor imediato.
9. **#90 Servidor MCP local** (Opera Browser Connector). O canal do agente já existe; abre o Godri para Claude e ChatGPT. Pede decisão de postura (`needs-decision`).
10. **#91 Bloqueio de scareware** (Edge). Segurança local, sem nuvem.
11. **#92 Mods de interface** (Zen, Floorp). Personalização profunda, mas só CSS e sanitizada.
12. **#83 Arquivo de abas** (Arc, Dia). Tira ruído da barra sem perder nada.
13. **#95 Roteamento de links por workspace** (Zen). Pequeno e útil com os workspaces atuais.
14. **#86 Pastas ao vivo** (Zen). Aproveita o leitor de feeds.
15. **#93 Tema por descrição** (Edge). Barato e visível; baixa prioridade.

Fora do top 15, sem issue (registro): Little Zen/Little Arc (janela mínima de consulta), Essentials globais, Panic Button, Shred (parte de #28), Containers (#80), Tor, Journeys (cabe em #22 mais #83). Dia retirou a Memória em 1.50: ao implementar #21, manter opcional, local e apagável.

## Fontes

- Arc: Android Authority, "Arc browser shutting down December 2026" (22/10/2026).
- Dia: diabrowser.com/updates; Atlassian, "Atlassian acquires The Browser Company"; TechCrunch, 3/11/2025 (Dia traz recursos do Arc).
- Zen: zen-browser.app/release-notes; AlternativeTo, 3/2026 (Live Folders, Firefox 148) e 11/2026 (1.25b, Little Zen).
- Brave: brave.com/whats-new; brave.com/latest (1.101.63, 9/12/2026); brave.com/blog/ai-browsing.
- Opera: press.opera.com (Neon, 26/11/2025); 9to5Mac, 16/4/2026 (Browser Connector no One e GX); MacRumors, 15/1/2026 (One R3); blogs.opera.com (GX Playground, abr/2026).
- Edge: blogs.windows.com/msedgedev, "Meet Copilot Mode in Edge" (23/10/2025); página de recursos do Edge; Microsoft Support, "Copilot Journeys".
- Floorp: GitHub Floorp-Projects/Floorp/releases; AlternativeTo, 3/2026 (12.12.0).
- SigmaOS: agregadores (baixa confiança).
- Interno: `docs/research/vivaldi-gap.md`, `docs/OVERNIGHT.md`, `docs/issues/README.md`, codegraph do repositório.
