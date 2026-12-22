# Especificação: rede e proxy

Código: `net_proxy.rs` (`ProxySpec`/`NetProxy::{System, Direct, Manual(Proxy)}`, `Proxy::parse`, `ProxyScheme`, `servo_proxy`, `servo_supports_url`, `chromium_arg`, `curl_args`), `router.rs` (`proxy_engine`), `winhttp.rs`, `http_get.rs`, `filter_lists.rs`, `servo_engine.rs`, `tabs.rs`, `webview2_ext.rs`, categoria "Rede" em `settings.js` (`proxyCtl`, `validProxy`, `proxyScheme`). Estado: modo Windows, nenhum ou manual `host:port` (HTTP), `http://`, `https://` ou `socks5://`, sem usuário e senha, sem IPv6. Mudar exige reiniciar.

Conversão pura `ProxySpec -> config por motor`, sem falha silenciosa: `chromium_arg` e `curl_args` recebem o URI com o esquema; `servo_proxy` devolve `ServoProxy::{Default, Direct, Http { uri }, Unsupported(ProxyScheme)}`. O conector do Servo 0.8 (hyper-util `Tunnel`) só fala HTTP `CONNECT` em TCP puro; então `https://` e `socks5://` são `Unsupported` para o Servo, e `router::proxy_engine`/`tabs::engine_for` mandam essas abas para o Chromium. A UI mostra `não suportado no Servo` com o esquema no aviso. Um proxy HTTP manual no Servo só vale para páginas https: o `Tunnel` pede `CONNECT host:443` quando a URL `http://` não tem porta (limitação do Servo 0.8), então páginas `http://` também usam o Chromium com proxy manual. DoH só funciona por política no registro (decisão do dono pendente). Autenticação de proxy foi pulada para não guardar senha. Limites restantes: no modo "sistema" o Servo lê só as variáveis `http_proxy`/`https_proxy`/`no_proxy` (não o proxy do Windows); WinHTTP/pinned_get ainda tratam o proxy manual como HTTP `host:port`; SOCKS no cliente fixado/WinHTTP fica para a issue #38.

## regras comuns
- Endereço de proxy é lista fechada: host de letras, números, `.` e `-`, mais porta decimal. Nada vira um segundo argumento de linha de comando.
- Senha de proxy só no Gerenciador de Credenciais (`secret_store`), nunca em `settings.json`, log ou `Debug`. A UI vê só `••••`.
- Aviso de privacidade ao ligar proxy manual ou DoH: o tráfego (ou os nomes consultados) passa por terceiro.
- Teste com proxy local de script (um `TcpListener` que registra o pedido) nos dois motores.
