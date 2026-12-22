# Especificação: segurança

Base de várias issues. Fontes: `docs/SECURITY-REVIEW*.md`, `docs/AI-MODE.md`, `docs/OBSCURA-STEALTH.md`, `docs/OVERNIGHT.md`.

## ssrf-dns
Problema comum: `feeds::check_url` (app/src/feeds.rs), `obscura::research::check_url` e `agent::rules::is_blocked_url` olham só o nome. Um nome público pode resolver para `127.0.0.1`, `10.x`, `169.254.x`, `fc00::/7` ou `::ffff:10.0.0.1`. Um nome pode também mudar de IP entre a checagem e a conexão (DNS rebinding).

```mermaid
flowchart LR
  U[URL] --> P[Url::parse + check_url por nome]
  P --> R[net_guard::resolve_public]
  R -->|algum IP bloqueado| X[recusa]
  R -->|todos públicos| C[conecta no IP conferido\nHost e SNI = nome]
  C --> H{redirect?}
  H -->|sim, até 5| P
  H -->|não| B[corpo, com limite]
```

Módulo novo `app/src/net_guard.rs` (lógica pura, sem I/O além do resolvedor injetado):
- `pub fn is_public_ip(ip: IpAddr) -> bool`: recusa loopback, privado, link-local, ULA `fc00::/7`, `fe80::/10`, CGNAT `100.64.0.0/10`, `0.0.0.0/8`, multicast, broadcast, documentação, `::ffff:a.b.c.d` (olha o v4), NAT64 `64:ff9b::/96` e 6to4 `2002::/16` (olha o v4 embutido). Estende `agent::rules::is_blocked_ip`, que passa a chamar a nova função (uma fonte só).
- `pub trait Resolver { fn lookup(&self, host: &str) -> io::Result<Vec<IpAddr>> }` com implementação do sistema (`ToSocketAddrs`) e uma falsa para testes.
- `pub fn resolve_public(r: &dyn Resolver, host: &str) -> Result<Vec<IpAddr>, Refusal>`: erra se a lista for vazia ou se QUALQUER IP for bloqueado (um site que mistura IP público e privado é recusado).

Cliente que conecta no IP conferido: ver issue `pinned-https-client`. Opções, em ordem de preferência:
1. `rustls` (já está no `Cargo.toml`) sobre `TcpStream` ligado ao IP conferido, com `ServerName` = nome original (SNI e verificação de certificado do nome) e cabeçalho `Host` = nome. Verificador de certificados do Windows via `rustls-platform-verifier` (confirmar a versão atual no crates.io antes de adicionar).
2. Plano B: manter o WinHTTP e abortar no callback `WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER` quando o IP informado for bloqueado. Mantém Host/SNI, mas confia no callback.

Critério de aceite comum: um servidor DNS/hosts falso que devolve `127.0.0.1` para um nome público faz o pedido falhar sem abrir socket para o loopback.

Limite com proxy: com proxy manual, o `net_guard` só resolve e classifica o nome localmente antes de abrir o socket quando esse caminho o usa; o IP final é escolhido pelo proxy (e no Chromium ou com `socks5h` o próprio DNS pode ficar com o proxy). O `net_guard` não vê o IP final nem cobre SSRF/DNS rebinding através do proxy.

## obscura-helper
O auxiliar (`app/src/obscura/`) faz a rede por conta própria. O Godri só vê a URL pedida e o texto devolvido.
- Antes de `open()` (navegação): resolver o host com `net_guard::resolve_public`; recusar se algum IP resolvido for bloqueado.
- Depois da navegação: ler a URL final que a ferramenta devolve, passá-la pelas mesmas checagens, e descartar o texto se o host final for bloqueado ou mudou para fora do que a regra de origem permite. Registrar no log de auditoria só o host (já é a regra).
- Se o Obscura 0.2.9 aceitar proxy (`--proxy`, verificar no `--help` do binário real), o Godri sobe um proxy local de 127.0.0.1 que resolve e confere cada conexão. Isso fecha o rebinding. Se não aceitar, o rebinding fica como risco aceito e documentado.

## ipc-origem
`UserEvent::Ui(UiBody)` entra por `with_ipc_handler` em `app/src/main.rs` (UI) e `chromium_engine.rs:109` (páginas, com nonce). O handler da UI ignora `req.uri()`. Se uma página navegar a UI (ou um frame dela) o canal fica exposto. Regra: o handler da UI aceita só `req.uri()` com esquema `http`, host `tandem.localhost` (origem interna mantida de propósito, ver HANDOFF) e caminho dentro do protocolo da UI. Comandos sensíveis (`ai_provider_set`, `ai_key_set`, `settings_set`, `obscura_stealth`, `permission_*`, `extension_*`) exigem a origem exata; qualquer outra origem derruba a mensagem e registra um contador (sem conteúdo).

## ai-guard-restante
Estado: todo `eval` do agente pede o sim do usuário (`agent::guard::eval_gate`). O que ainda escapa sem `eval`: `click` num elemento com handler JS que faz `location=`, `fetch` ou `dispatchEvent`; navegação assíncrona; `indexedDB.open(nome montado)` dentro de um script aprovado. Defesa de fundo preferida: filtro de saída de rede por aba de agente (`WebResourceRequested`): POST, PUT, DELETE e requisições a outro site registrável exigem o sim, como já exigem os formulários.
