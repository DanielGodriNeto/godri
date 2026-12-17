# Backlog de issues

Índice das issues abertas no GitHub. Cada issue é uma unidade lógica que um agente executa do começo ao fim. Modelo em [TEMPLATE.md](TEMPLATE.md). Specs compartilhadas ficam nesta pasta.

## Ordem sugerida (primeiras dez)

1. #1 Módulo net_guard: classificar IP público e resolver nome com recusa de IP privado
2. #5 Obscura: corrida de porta em free_loopback_port (outro processo se passa pelo auxiliar)
3. #7 Obscura: soma sem checagem em mcp.rs e obscura_busy preso após pânico
4. #4 Obscura: checar DNS e redirects do lado do Godri (antes e depois da navegação)
5. #2 Cliente HTTPS que conecta no IP conferido (Host e SNI preservados)
6. #3 SSRF por DNS no leitor de feeds (feeds.rs)
7. #8 IPC da UI: conferir a origem (req.uri()) antes de comandos sensíveis
8. #16 Erros do provedor de IA em frases claras (hoje aparece Status(401))
9. #15 Tela de configurações para escolher o provedor de IA e a chave
10. #25 Abas privadas: modelo e estado (Tab.private deixa de ser sempre false)

Depois: o restante de segurança (#6, #9 a #14), as telas de IA (#17 a #20), privacidade (#26 a #35), rede, motor e UI.

## Índice

| # | Título | Labels | Depende de |
|---|---|---|---|
| #1 | Módulo net_guard: classificar IP público e resolver nome com recusa de IP privado | `area:security`, `area:network`, `type:feature`, `priority:high` | - |
| #2 | Cliente HTTPS que conecta no IP conferido (Host e SNI preservados) | `area:security`, `area:network`, `type:feature`, `priority:high` | #1 |
| #3 | SSRF por DNS no leitor de feeds (feeds.rs) | `area:security`, `area:network`, `type:bug`, `priority:high` | #1, #2 |
| #4 | Obscura: checar DNS e redirects do lado do Godri (antes e depois da navegação) | `area:security`, `area:network`, `type:bug`, `priority:high` | #1 |
| #5 | Obscura: corrida de porta em free_loopback_port (outro processo se passa pelo auxiliar) | `area:security`, `type:bug`, `priority:high` | - |
| #6 | Obscura: DLLs e arquivos extras ao lado do exe não fixados | `area:security`, `type:bug`, `priority:medium` | - |
| #7 | Obscura: soma sem checagem em mcp.rs e obscura_busy preso após pânico | `area:security`, `type:bug`, `priority:high` | - |
| #8 | IPC da UI: conferir a origem (req.uri()) antes de comandos sensíveis | `area:security`, `type:bug`, `priority:medium` | - |
| #9 | CSP no protocolo da UI | `area:security`, `area:ui`, `type:feature`, `priority:medium` | - |
| #10 | Revisar a superfície que o ai-guard ainda deixa escapar (handlers JS, location=, código async) | `area:security`, `area:research`, `type:research`, `priority:medium` | - |
| #11 | Filtro de saída de rede nas abas do agente (POST e outro site pedem o sim) | `area:security`, `area:ai`, `type:feature`, `priority:medium` | #10 |
| #12 | ai-guard: indexedDB por nome montado dentro de eval aprovado | `area:security`, `area:ai`, `type:bug`, `priority:medium` | #10 |
| #13 | ai-guard: goto pergunta duas vezes (site novo e sair do site) | `area:security`, `area:ai`, `type:bug`, `priority:low` | - |
| #14 | Zerar a chave de IA na memória depois de usar | `area:security`, `area:ai`, `type:feature`, `priority:low` | - |
| #15 | Tela de configurações para escolher o provedor de IA e a chave | `area:ai`, `area:ui`, `type:feature`, `priority:high` | #8 |
| #16 | Erros do provedor de IA em frases claras (hoje aparece Status(401)) | `area:ai`, `area:ui`, `type:bug`, `priority:high` | - |
| #17 | Resposta da IA em streaming | `area:ai`, `area:ui`, `type:feature`, `priority:medium` | #16 |
| #18 | Renderizador de markdown seguro para o painel da IA | `area:ai`, `area:ui`, `type:feature`, `priority:medium` | - |
| #19 | Corpus de injeção de prompt para o agente e a pesquisa (teste automático) | `area:ai`, `area:security`, `type:feature`, `priority:medium` | - |
| #20 | Agente na interface (pedir uma tarefa e acompanhar passos) | `area:ai`, `area:ui`, `type:feature`, `priority:medium`, `wave:3` | #15, #18, #8 |
| #21 | Memória e contexto entre abas para o assistente (com escolha do usuário) | `area:ai`, `type:feature`, `priority:low`, `wave:3` | #15 |
| #22 | Busca semântica no histórico | `area:ai`, `type:feature`, `priority:low`, `wave:3` | #15 |
| #23 | Preenchimento assistido de formulários com confirmação | `area:ai`, `type:feature`, `priority:low`, `wave:3` | #20 |
| #24 | Automações e regras ("quando X, faça Y") com a IA | `area:ai`, `type:feature`, `priority:low`, `wave:3` | #20 |
| #25 | Abas privadas: modelo e estado (Tab.private deixa de ser sempre false) | `area:security`, `type:feature`, `priority:high` | - |
| #26 | Abas privadas: perfil isolado e apagado no motor (WebView2 e Servo) | `area:security`, `area:engine`, `type:feature`, `priority:high` | #25 |
| #27 | Abas privadas: interface (atalho, indicador, aviso) | `area:security`, `area:ui`, `type:feature`, `priority:medium` | #26 |
| #28 | Limpar ao fechar: popups, DevTools, extensões e localStorage da UI sobrevivem | `area:security`, `type:bug`, `priority:medium` | - |
| #29 | Mover o estado de configuração da UI do localStorage para o núcleo | `area:security`, `area:ui`, `type:feature`, `priority:medium` | - |
| #30 | Aviso de página sem HTTPS e de certificado inválido | `area:security`, `area:ui`, `type:feature`, `priority:medium` | - |
| #31 | Esconder avisos de cookies por regras de CSS locais | `area:security`, `area:ui`, `type:feature`, `priority:low`, `wave:3` | - |
| #32 | Painel de informação do site (conexão, permissões, bloqueios, cookies) | `area:security`, `area:ui`, `type:feature`, `priority:medium` | - |
| #33 | Bloqueador: integridade do cache de listas e reconstrução em segundo plano | `area:security`, `area:network`, `type:bug`, `priority:medium` | - |
| #34 | Bloqueador: níveis por site e listas personalizadas | `area:security`, `area:ui`, `type:feature`, `priority:low`, `wave:3` | - |
| #35 | Bloqueador também nos painéis web e nas abas do agente | `area:security`, `type:bug`, `priority:low` | - |
| #36 | Proxy: Servo só funciona com https (suportar http e esquemas do sistema) | `area:network`, `area:engine`, `type:bug`, `priority:medium` | - |
| #37 | DNS sobre HTTPS (DoH) opcional | `area:network`, `type:feature`, `priority:low`, `needs-decision` | #1, #2 |
| #38 | Proxy SOCKS e proxy com IPv6 | `area:network`, `type:feature`, `priority:low` | #36 |
| #39 | Proxy com usuário e senha | `area:network`, `area:security`, `type:feature`, `priority:low` | #36 |
| #40 | P7: medir a memória de cada aba Servo (create_memory_report) | `area:perf`, `area:engine`, `type:feature`, `priority:medium` | - |
| #41 | P7: ação ao passar do teto de memória do Servo (decisão pendente) | `area:perf`, `area:engine`, `type:feature`, `priority:medium`, `needs-decision` | #40 |
| #42 | P3: build enxuto por feature do Cargo | `area:perf`, `area:engine`, `type:feature`, `priority:medium` | - |
| #43 | Hibernação: respeitar a lista "nunca hibernar" e abas com mídia, chamada ou download | `area:perf`, `type:bug`, `priority:low` | - |
| #44 | Servo: sinais automáticos para cair no Chromium (página quebrada) | `area:engine`, `type:feature`, `priority:low` | #40 |
| #45 | M1b: peso por host no agrupamento de abas | `area:perf`, `type:feature`, `priority:low` | - |
| #46 | M1b: sinal de aceite e decaimento no agrupamento | `area:perf`, `type:feature`, `priority:low` | #45 |
| #47 | M1b: sinal de abas abertas juntas (co-open) | `area:perf`, `type:feature`, `priority:low` | #45 |
| #48 | M1b: avaliação com sessões reais anonimizadas (pesquisa) | `area:perf`, `area:research`, `type:research`, `priority:low` | #45 |
| #49 | S3: fonte mínima por padrão | `area:perf`, `area:ui`, `type:feature`, `priority:low` | - |
| #50 | S3: opção de imagens por padrão (carregar, bloquear terceiros, bloquear tudo) | `area:perf`, `area:network`, `type:feature`, `priority:low` | - |
| #51 | S1: abrir link em segundo plano com dica de miniatura | `area:perf`, `area:ui`, `type:feature`, `priority:low` | - |
| #52 | S1: miniatura ao passar o mouse sobre a aba | `area:perf`, `area:ui`, `type:feature`, `priority:low` | - |
| #53 | Auditoria de paridade Servo × Chromium nos recursos do Godri (pesquisa) | `area:engine`, `area:research`, `type:research`, `priority:low` | - |
| #54 | Barra vertical de abas que expande ao passar o mouse | `area:ui`, `type:feature`, `priority:medium`, `wave:2` | - |
| #55 | Lado a lado por arrastar e soltar (tiling) | `area:ui`, `type:feature`, `priority:medium`, `wave:2` | - |
| #56 | Aba seguidora (Follower Tab): painel que acompanha a aba principal | `area:ui`, `type:feature`, `priority:medium`, `wave:2` | #55 |
| #57 | Grade livre no tiling (tamanhos arrastáveis, recarga periódica) | `area:ui`, `type:feature`, `priority:low`, `wave:2` | #55 |
| #58 | Gestos de trackpad (deslizar entre abas, pinça para zoom) | `area:ui`, `type:feature`, `priority:low`, `wave:2` | - |
| #59 | Navegação espacial por teclado (setas movem entre links e campos) | `area:ui`, `type:feature`, `priority:low`, `wave:2` | - |
| #60 | Instalar um site como aplicativo (PWA) | `area:ui`, `type:feature`, `priority:low`, `wave:2` | #2 |
| #61 | Editor de barra também para voltar, avançar, recarregar e painel | `area:ui`, `type:feature`, `priority:low`, `wave:2` | - |
| #62 | Esconder toda a interface (tela cheia leve) além da faixa da barra | `area:ui`, `type:feature`, `priority:low`, `wave:2` | - |
| #63 | Layouts salvos de abas (snap layouts) com nome | `area:ui`, `type:feature`, `priority:low`, `wave:2` | #57 |
| #64 | Extensões: ícones na barra e popup da extensão | `area:ui`, `area:engine`, `type:feature`, `priority:medium`, `wave:3` | - |
| #65 | Extensões: roteamento correto entre abas Chromium e Servo | `area:engine`, `type:bug`, `priority:low`, `wave:3` | - |
| #66 | Widget de clima na página inicial (sem rastreio) | `area:ui`, `type:feature`, `priority:low`, `wave:3` | #2 |
| #67 | Relatório de privacidade (bloqueios por semana) | `area:ui`, `area:security`, `type:feature`, `priority:low`, `wave:3` | - |
| #68 | Painel de tarefas (lista simples ligada às abas) | `area:ui`, `type:feature`, `priority:low`, `wave:3` | #29 |
| #69 | Notas com markdown e links para páginas | `area:ui`, `type:feature`, `priority:low`, `wave:3` | #18, #29 |
| #70 | Estatísticas do histórico (visitas por dia e por site) | `area:ui`, `type:feature`, `priority:low`, `wave:3` | - |
| #71 | Picture-in-Picture do vídeo da aba | `area:ui`, `area:engine`, `type:feature`, `priority:low`, `wave:3` | - |
| #72 | Compartilhar tema por arquivo | `area:ui`, `type:feature`, `priority:low`, `wave:3` | - |
| #73 | Registrar o Godri como navegador padrão do Windows | `area:ui`, `type:feature`, `priority:low`, `needs-decision` | - |
| #74 | Testes no app real: caixa de confirmação do eval e faixa de auto-ocultar | `area:tooling`, `type:feature`, `priority:medium` | - |
| #75 | Migração Tandem para Godri com perfil real (com backup) | `area:tooling`, `type:feature`, `priority:medium` | - |
| #76 | Obscura com o binário real (teste ponta a ponta) | `area:tooling`, `area:security`, `type:feature`, `priority:medium` | #5, #7 |
| #77 | Trazer stealth-run.ps1 para dentro do repositório | `area:tooling`, `type:feature`, `priority:medium` | - |
| #78 | Pesquisa: recursos de Arc, Zen, Brave, Opera, Edge e Floorp | `area:research`, `type:research`, `priority:low`, `wave:5` | - |
| #79 | Pesquisa: personalização (temas, layouts, atalhos, páginas iniciais) | `area:research`, `type:research`, `priority:low`, `wave:5` | - |
| #80 | Onda 4: decisões de arquitetura (perfis, sincronização, e-mail, calendário, VPN, cofre de senhas do Servo) | `area:research`, `type:research`, `priority:low`, `wave:4`, `needs-decision` | - |
| #81 | Notas locais no painel | `area:ui`, `type:feature`, `priority:medium`, `wave:4` | - |
| #82 | Boosts: ajustes de cor, fonte, elementos e CSS por site | `area:ui`, `type:feature`, `priority:high`, `wave:5` | - |
| #83 | Arquivo de abas: arquivar abas paradas e reabrir por busca | `area:ui`, `type:feature`, `priority:medium`, `wave:5` | - |
| #84 | Boost por IA: descrever a mudança em texto e ver a prévia | `area:ai`, `type:feature`, `priority:medium`, `wave:5` | - |
| #85 | Glance: prévia de link em sobreposição com Esc para fechar | `area:ui`, `type:feature`, `priority:medium`, `wave:5` | - |
| #86 | Pastas ao vivo: favoritos que se enchem com feeds e GitHub | `area:ui`, `type:feature`, `priority:low`, `wave:5` | - |
| #87 | Skills de IA: pedidos salvos chamados pela paleta ou por /nome | `area:ai`, `type:feature`, `priority:high`, `wave:5` | - |
| #88 | Comandos de abas em linguagem natural com plano e confirmação | `area:ai`, `type:feature`, `priority:medium`, `wave:5` | - |
| #89 | Agente: verificador de alinhamento por segundo modelo | `area:ai`, `area:security`, `type:feature`, `priority:high`, `wave:5` | - |
| #90 | Servidor MCP local (Godri.exe mcp) sobre o canal do agente | `area:ai`, `area:security`, `type:feature`, `priority:medium`, `wave:5`, `needs-decision` | - |
| #91 | Bloqueio de páginas de golpe (scareware) por sinais locais | `area:security`, `type:feature`, `priority:medium`, `wave:5` | - |
| #92 | Mods de interface: CSS do usuário na UI do navegador | `area:ui`, `type:feature`, `priority:low`, `wave:5` | - |
| #93 | Tema por descrição: IA gera tokens com contraste conferido | `area:ai`, `area:ui`, `type:feature`, `priority:low`, `wave:5` | - |
| #94 | Perguntar à IA direto da barra de endereço (prefixo ?) | `area:ai`, `area:ui`, `type:feature`, `priority:high`, `wave:5` | - |
| #95 | Roteamento de links por workspace (regras por domínio) | `area:ui`, `type:feature`, `priority:medium`, `wave:5` | - |
| #96 | Assistente por grupo de abas: resumir e perguntar ao grupo | `area:ai`, `area:ui`, `type:feature`, `priority:medium`, `wave:5` | - |
| #97 | Agente: cancelar navegação principal para site fora da tarefa e avisar no status | `area:security`, `area:ai`, `type:bug`, `priority:medium` | - |
| #98 | Agente: janelas novas (window.open, target=_blank) fora do controle do agente | `area:security`, `area:ai`, `type:bug`, `priority:medium` | - |
| #99 | click do agente: verbos destrutivos e controles sem rótulo de botão | `area:security`, `area:ai`, `type:bug`, `priority:medium` | - |
| #100 | Caixa do eval avisa quando o código usa timer, async, dispatchEvent ou location | `area:security`, `area:ai`, `type:feature`, `priority:low` | - |
| #101 | ai-guard: fixtures locais e medição das 7 lacunas (matriz medida) | `area:tooling`, `area:security`, `type:feature`, `priority:medium` | #97, #98 (opcional) |
| #102 | M1b: comando local de avaliação do agrupamento com dados reais (sem exportar) | `area:perf`, `type:feature`, `priority:low` | #45 |
| #103 | M1b: registrar a origem do rótulo do agrupamento (manual x aceito da sugestão) | `area:perf`, `type:feature`, `priority:low` | #102 |
| #104 | Servo: permissões por site e autenticação HTTP (request_permission, request_authentication) | `area:engine`, `area:security`, `type:bug`, `priority:medium` | - |
| #105 | Servo: link de download cai para o Chromium | `area:engine`, `type:feature`, `priority:low` | - |
| #106 | Servo: ações indisponíveis aparecem com explicação e "Abrir no Chromium" | `area:engine`, `area:ui`, `type:feature`, `priority:low` | - |
| #107 | Servo: medir a paridade por recurso (estende compat.ps1) | `area:engine`, `area:tooling`, `type:feature`, `priority:low` | - |
| #108 | Atualizar o Servo de 0.8.0 para 0.9.0 | `area:engine`, `type:feature`, `priority:low`, `needs-decision` | - |
| #109 | Fechar aba pisca a interface e tem resposta lenta | `area:ui`, `type:bug`, `priority:high` | - |
| #110 | Clique com botão do meio no topo da tela não fecha a aba (Fitts's Law) | `area:ui`, `type:bug`, `priority:medium` | - |
| #111 | Lentidão severa ao abrir sites (ex.: YouTube): medir baseline e acelerar 100x | `area:perf`, `area:engine`, `type:bug`, `priority:high` | - |
| #112 | Prewarm de WebView2 e criação preguiçosa do Servo para abertura instantânea | `area:perf`, `area:engine`, `type:feature`, `priority:high` | #111 |
| #113 | Eliminar rebuild total de DOM e reduzir serialização IPC no loop de abas/navegação | `area:perf`, `area:ui`, `type:feature`, `priority:high` | #109, #111 |
| #114 | Otimizar hot path do bloqueador, roteador e regras por domínio (latência sub-ms) | `area:perf`, `area:network`, `type:feature`, `priority:high` | #111 |
| #115 | Auditoria e remoção de código morto, warnings e módulos órfãos em app/src/ | `area:tooling`, `area:engine`, `type:feature`, `priority:medium` | - |
| #116 | Consolidar e enxugar app/ui/js/ e app/ui/css/ removendo duplicação sem quebrar testes | `area:ui`, `area:tooling`, `type:feature`, `priority:medium` | - |
| #117 | Enxugar dependências e features do Cargo.toml para reduzir binário e tempo de build | `area:perf`, `area:tooling`, `type:feature`, `priority:medium` | #42 |
| #118 | Property tests para invariantes de abas privadas e agente (histórico, sessão, hibernação, zoom, reuse) | `area:security`, `area:engine`, `type:feature`, `priority:high` | #25 |
| #119 | Property tests para IPC gate, rede (net_guard), proxy e limites do Obscura | `area:security`, `area:network`, `type:feature`, `priority:high` | - |
| #120 | Property tests e fuzzing de estado da UI (state.js, abas, pilhas, mods, configurações) | `area:ui`, `type:feature`, `priority:medium` | - |
| #121 | Mapear e testar invariantes implícitas de abas, ciclo de vida e troca de motor | `area:engine`, `area:research`, `type:research`, `priority:high` | - |
| #122 | Mapear e buscar contraexemplos nas invariantes de segurança do agente IA e permissões | `area:security`, `area:ai`, `type:research`, `priority:high` | #97, #98, #99, #101 |
| #123 | Playtest automatizado de estresse (100+ abas, YouTube, troca rápida, hibernação e fechamento em rajada) | `area:engine`, `area:perf`, `type:research`, `priority:medium` | #109, #111 |

## Pesquisas concluídas

- #10 ai-guard restante: [docs/research/ai-guard-restante.md](../research/ai-guard-restante.md). Derivadas: #97, #98, #99, #100, #101 (e comentários em #11 e #12).
- #48 M1b com dados reais: [docs/research/m1b-sessoes-reais.md](../research/m1b-sessoes-reais.md). Derivadas: #102, #103.
- #53 paridade Servo x Chromium: [docs/research/servo-chromium-parity.md](../research/servo-chromium-parity.md). Derivadas: #104 a #108.

## Contagem por label

| Label | Issues |
|---|---|
| `area:ai` | 27 |
| `area:engine` | 21 |
| `area:network` | 12 |
| `area:perf` | 20 |
| `area:research` | 7 |
| `area:security` | 41 |
| `area:tooling` | 9 |
| `area:ui` | 50 |
| `needs-decision` | 2 |
| `priority:high` | 23 |
| `priority:low` | 52 |
| `priority:medium` | 48 |
| `type:bug` | 22 |
| `type:feature` | 92 |
| `type:research` | 9 |
| `wave:2` | 10 |
| `wave:3` | 16 |
| `wave:4` | 2 |
| `wave:5` | 17 |

Total: 123 issues.

## Specs

- [security.md](security.md)
- [ai.md](ai.md)
- [privacy.md](privacy.md)
- [network.md](network.md)
- [engine-perf.md](engine-perf.md)
- [ui.md](ui.md)
- [research.md](research.md)
