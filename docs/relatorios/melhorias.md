# Relatório de melhorias

Período: 2026-12-07 a 2026-12-22. Base: `main` em `653805d`.
O histórico do git é a fonte completa; este relatório agrupa o que foi entregue.

## Interface
- Interface nativa em Rust como padrão, com a HTML de reserva (`--webview-ui`).
- Pintura por região alterada, ícones vetoriais com suavização e crate separada da moldura.
- Temas Koi, Sumi e Washi, com amostras nas configurações.
- Fundo ASCII de carpas na página inicial, limitado a 15 quadros por segundo.
- Omnibox nativa com cursor, seleção, área de transferência, mouse, IME e histórico local.
- Abas privadas marcadas, busca no Servo, paleta com notas e painéis web.

## Desempenho
- Janela só aparece depois do primeiro quadro; abas da sessão restauradas sob demanda.
- Ociosidade: cerca de 28x menos ciclos em relação à base medida.
- Miniaturas agrupadas em um temporizador; pré-aquecimento planejado pelas abas abertas.
- Histórico em diário somente de acréscimo, fora do loop de eventos.
- Log do agente em segundo plano; downloads salvam estado em intervalos maiores e fora da trava.
- Tradução em blocos paralelos limitados; uma sessão HTTP por proxy para sugestões.

## Perfis e dados
- Perfis com pasta própria, `--profile`, renomear, remover e copiar o padrão.
- Gravação durável por um gravador único; apagamento ordenado após gravações pendentes.
- Matriz de limpeza ao fechar, incluindo extensões e perfil nomeado.
- Importação de preferências, extensões, senhas e cookies; senhas no Credential Manager.

## Privacidade e segurança
- Texto digitado em aba privada não vai à rede; tradução recusada em aba privada.
- Consentimento de IA ligado à aba e ao endereço, com texto claro e botão Parar.
- Permissões ligadas à visão e à origem do quadro.
- Modo agente desligado na v1: canal somente leitura, token só para o próprio usuário,
  downloads recusados em abas do agente e texto de página marcado como não confiável.
- Regras de guarda para verbos destrutivos, navegação e saída de dados.
- Chave de IA zerada na memória; política somente HTTPS também no Servo.

## IA
Assistente com contexto escolhido por aba, habilidades, automações por site, comandos em
linguagem natural, servidor MCP com teste de conexão e busca semântica no histórico.

## Navegação e recursos
Leitor e gestos no Servo, gestos com botões, PiP, instalação de PWA, navegador padrão,
painel de informações do site, estatísticas de histórico e notas com trecho.

## Correções de destaque
| Problema | Correção |
|---|---|
| Crash por liberação dupla na Jump List | Título alocado pelo COM |
| Núcleo parava de aceitar comandos | Empréstimo liberado antes do pré-aquecimento |
| Histórico sem páginas abertas pela linha de comando | Visita registrada em evento só de título |
| Download falhava no Servo | Anexos passam para o Chromium |
| Popups não abriam aba | Tratamento de nova janela |
| Bloqueador causava pânico no Servo | Injeção adiada |

## Testes
Testes Rust, páginas de UI em `app/ui/tests`, cenários ponta a ponta em `bench/` e
testes de propriedade. Ver [../pesquisa/qualidade.md](../pesquisa/qualidade.md).

## Limites conhecidos
- Nenhuma ação provou 100x; não há comparação publicada com outro navegador.
- Várias medições foram feitas na interface de reserva.
- Itens da auditoria de pré-release precisam ser conferidos no código antes da release.
