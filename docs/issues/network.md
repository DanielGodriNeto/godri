# Especificação: rede e proxy

Código: `net_proxy.rs` (`NetProxy::{System, Direct, Manual(Proxy)}`, `Proxy::parse`, `chromium_arg`, `curl_args`), `winhttp.rs`, `http_get.rs`, `filter_lists.rs`, `servo_engine.rs`, `webview2_ext.rs`, categoria "Rede" em `settings.js` (`proxyCtl`, `validProxy`). Estado: modo Windows, nenhum ou manual `host:port` (HTTP, sem usuário e senha, sem IPv6). Mudar exige reiniciar.

Limites conhecidos (OVERNIGHT 2026-12-10): o conector do Servo 0.8 usa `CONNECT` para tudo e pede a porta 443 numa URL `http://` sem porta, então o proxy manual só vale para páginas https no Servo. DoH só funciona por política no registro (decisão do dono pendente). SOCKS e proxy com autenticação foram pulados para não guardar senha.

## imagens
Código: `blocker.rs` (`ImageMode::{Load, ThirdParty, All}`, `ImageMode::rule`/`blocks`, `$image`), `site_prefs.rs` (`SitePref::images`, `SitePrefs::image_mode`), `site_actions.rs` (`drops_for_site`, `site_pref`, `site_view`), `settings.rs` (`images_mode`), `settings.js` ("Imagens por padrão"), `siteactions.js`. Estado: padrão global em `settings.json` (`images`: `load` padrão, `third-party` ou `all`) e ajuste por site em `site_prefs.json` (mesmos três valores; ausente segue o padrão global). Sem escolha, imagens carregam como antes.

- O modo vira regra no bloqueador: `load` não gera regra, `third-party` gera `*$image,third-party` e `all` gera `*$image`. A regra é compilada uma vez por modo num motor `adblock` próprio; a decisão vale para abas Chromium e Servo e independe do modo do bloqueador de anúncios.
- `third-party` mantém as imagens do mesmo site (`example.com` com `img.example.com` contam como mesmo site) e bloqueia as de outros domínios. `all` bloqueia toda requisição de imagem. O documento da própria página nunca é bloqueado, então abrir uma imagem direto na barra de endereço ainda funciona.
- `site_prefs.json` antigo com `"no_images": true` é lido como `all`; a gravação nova usa `"images": "third-party"` ou `"images": "all"`. Escolher o valor igual ao padrão global remove a exceção do site. A opção não entra no exportar/importar de configurações.

## regras comuns
- Endereço de proxy é lista fechada: host de letras, números, `.` e `-`, mais porta decimal. Nada vira um segundo argumento de linha de comando.
- Senha de proxy só no Gerenciador de Credenciais (`secret_store`), nunca em `settings.json`, log ou `Debug`. A UI vê só `••••`.
- Aviso de privacidade ao ligar proxy manual ou DoH: o tráfego (ou os nomes consultados) passa por terceiro.
- Teste com proxy local de script (um `TcpListener` que registra o pedido) nos dois motores.
