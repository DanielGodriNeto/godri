# Especificação: rede e proxy

Código: `net_proxy.rs` (`NetProxy::{System, Direct, Manual(Proxy)}`, `Proxy::parse`, `ProxyScheme`, `chromium_arg`, `chromium_bypass_arg`, `chromium_launch_args`, `curl_args`), `winhttp.rs`, `http_get.rs`, `pinned_get.rs`, `filter_lists.rs`, `servo_engine.rs`, `webview2_ext.rs`, `chromium_engine.rs`, categoria "Rede" em `settings.js` (`proxyCtl`, `validProxy`). Estado: modo Windows, nenhum ou manual `[http|socks5|socks5h]://host:port`. Host DNS, IPv4 ou IPv6 entre colchetes (`[::1]:1080`); porta decimal obrigatória de 1 a 65535; sem usuário, senha, caminho ou espaços. Mudar exige reiniciar.

## Esquemas por motor
- **Chromium (WebView2)**: aceita `http`, `socks5` e `https`; `socks5h` é repassado como `socks5://` porque o Chromium só tem o esquema `socks5` e o SOCKS5 dele já resolve o nome no proxy. Os argumentos são `--proxy-server=...` e `--proxy-bypass-list=localhost;127.0.0.0/8;[::1]` (endereços locais não passam pelo proxy); modo direto usa `--no-proxy-server`.
- **Servo 0.8**: só suporta proxy HTTP por túnel `CONNECT` (não suporta SOCKS). Continua com o limite da #36: pede a porta 443 numa URL `http://` sem porta, então o proxy manual só vale para páginas https no Servo. `socks5://` e `socks5h://` não funcionam no Servo; use Chromium. A #36 segue aberta e não foi reimplementada aqui.
- **WinHTTP** (sugestões, downloads e `http_get`): só aceita proxy HTTP `host:port`; não suporta SOCKS.
- **`pinned_get`** (cliente HTTPS com IP fixado): só fala HTTP `CONNECT`; não suporta SOCKS.
- **curl** (listas de filtros): aceita `http://`, `socks5://` e `socks5h://` diretamente em `--proxy`.

## Limites e privacidade
- Com um proxy manual, o tráfego sai pelo proxy e o IP final visto pelo destino é o do proxy. O `net_guard` não vê o IP final: ele só classifica/valida o que resolve localmente antes de abrir o socket (e com `socks5h` ou no Chromium a resolução pode ficar toda com o proxy). O `net_guard` não protege contra SSRF/DNS rebinding através do proxy; quem administra o proxy vê os destinos e o tráfego.
- DoH só funciona por política no registro (decisão do dono pendente). Autenticação de proxy não é aceita para não guardar senha em `settings.json`.

## regras comuns
- Endereço de proxy é lista fechada: esquema opcional (`http`, `socks5`, `socks5h`), host de letras, números, `.` e `-` ou IPv6 entre colchetes, mais porta decimal sem zero à esquerda. Nada vira um segundo argumento de linha de comando.
- Senha de proxy só no Gerenciador de Credenciais (`secret_store`), nunca em `settings.json`, log ou `Debug`. A UI vê só `••••`.
- Aviso de privacidade ao ligar proxy manual ou DoH: o tráfego (ou os nomes consultados) passa por terceiro, e o `net_guard` não vê o IP final.
- Teste com proxy local de script (um `TcpListener` que registra o pedido) nos dois motores.
