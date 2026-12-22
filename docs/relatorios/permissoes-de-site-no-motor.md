# Permissões de site ligadas no motor (2026-12-22)

## Problema

O WebView2 informa a URL do topo em vários pedidos feitos por iframes. Um iframe com `allow=`
herdava o "permitir" que o usuário tinha salvo para a página.

## O que mudou

- Todo pedido de iframe é negado e não é salvo. Exceção: autoplay, que segue o motor.
- Múltiplos downloads em página que já teve um frame são negados.
- A URL real do topo acompanha o pedido.
- Navegar nega o que a página anterior ainda perguntava.
- Abas de agente e popups de extensão não recebem permissão alguma.
- Se o registro dos handlers falhar, a view não é usada ou passa a negar tudo.
- Em abas e painéis, o WebView2 pode salvar no perfil a resposta dos tipos que seguem o motor
  (autoplay e os padrões do motor), via `engine_may_save`. Nos demais casos o Godri desliga o salvamento.

## Testes

- `cargo test -p godri permissions`: 52 ok, 0 falhas.
- `cargo test -p godri`: 1357 ok, 3 falhas já conhecidas (2 `ai_mcp`, 1 `download_accel`), 9 ignorados.
- `cargo run -p godri --example permissions_engine_check`: 13 casos, 0 falhas.

## Custo aceito

Depois do primeiro frame, a aba nega múltiplos downloads até ser fechada, mesmo os da própria
página. O primeiro download continua funcionando.

## Pendências

- Aviso na interface para pedido negado e rótulos de `multiple_downloads`.
- Falhas de registro (modo "negar tudo") só foram revisadas no código, não provocadas.
- A interface principal não registra handler: carrega apenas conteúdo local.
