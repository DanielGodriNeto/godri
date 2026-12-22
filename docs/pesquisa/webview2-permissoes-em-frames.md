# WebView2: pedidos de permissão vindos de iframes

Medido no runtime 159.0.4402.72, com perfil descartável, dispositivos falsos e servidores locais.
Para repetir: `cargo run -p godri --example permissions_engine_check`.

| Pedido do iframe | Evento do frame (`Frame3`) | Evento da página (`CoreWebView2`) | `Uri` informado |
|---|---|---|---|
| Câmera, microfone, localização | sim | sim, se o frame não marcar `Handled` | origem do topo |
| Área de transferência (leitura) | sim | sim, se o frame não marcar `Handled` | origem do topo |
| Notificações | sim | sim, se o frame não marcar `Handled` | origem do frame |
| Múltiplos downloads | **não** | sim, único evento | origem do frame ou do download (não separado no teste) |

- Vale para iframe de outra origem, mesma origem, `srcdoc`, `about:blank` e aninhado.
- `sender.Source()` é sempre a URL do topo.
- Iframe de outra origem sem `allow=` não gera evento de câmera (medição anterior).
- Em frame aninhado, a origem real do pedido não é informada.
- `SetHandled(true)` no evento do frame suprime o evento da página.

## Não medido

- Sensores, autoplay, arquivos, fontes locais, MIDI e gerenciamento de janelas: qual evento usam.
- Frames restaurados por voltar/avançar (cache de página).
