# Especificação: rede e proxy

Código: `net_proxy.rs` (`NetProxy::{System, Direct, Manual(Proxy)}`, `Proxy::parse`, `chromium_arg`, `curl_args`), `winhttp.rs`, `http_get.rs`, `filter_lists.rs`, `servo_engine.rs`, `webview2_ext.rs`, categoria "Rede" em `settings.js` (`proxyCtl`, `validProxy`). Estado: modo Windows, nenhum ou manual `host:port` (HTTP, sem usuário e senha, sem IPv6). Mudar exige reiniciar.

Limites conhecidos (OVERNIGHT 2026-12-10): o conector do Servo 0.8 usa `CONNECT` para tudo e pede a porta 443 numa URL `http://` sem porta, então o proxy manual só vale para páginas https no Servo. DoH só funciona por política no registro (decisão do dono pendente). SOCKS e proxy com autenticação foram pulados para não guardar senha.

## regras comuns
- Endereço de proxy é lista fechada: host de letras, números, `.` e `-`, mais porta decimal. Nada vira um segundo argumento de linha de comando.
- Senha de proxy só no Gerenciador de Credenciais (`secret_store`), nunca em `settings.json`, log ou `Debug`. A UI vê só `••••`.
- Aviso de privacidade ao ligar proxy manual ou DoH: o tráfego (ou os nomes consultados) passa por terceiro.
- Teste com proxy local de script (um `TcpListener` que registra o pedido) nos dois motores.
