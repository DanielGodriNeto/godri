# Pesquisa: paridade Servo x Chromium nos recursos do Godri (issue #53)

Pesquisa de 2026-12-12. Leitura do código (`engine.rs`, `servo_engine.rs`, `chromium_engine.rs`, `servo_fallback.rs`, `router.rs`, `site_actions.rs`, `docs/COMPAT-SERVO.md`) e das notas oficiais do Servo (servo.org, GitHub). **Nenhum teste real foi rodado nesta rodada**: a tabela vem do código e das notas de versão. Células sem prova ficam como "não verificado". Uma issue de medição fecha esse buraco.

## Pergunta

Quais recursos do Godri só existem no Chromium, quais existem nos dois, e quais lacunas do Servo valem uma issue?

## Estado do Servo

O app usa `servo = "0.8.0"` (`app/Cargo.toml`). A versão 0.9.0 saiu em 2026-12-10. Segundo a lista de métodos de `WebViewDelegate` no código-fonte (ramo `main`, lido em 2026-12-12), o embedder recebe: `request_permission` (`PermissionRequest` com `allow`/`deny`), `request_authentication`, `show_notification`, `request_create_new`, `load_web_resource`, `show_embedder_control`, `notify_media_session_event`, `show_console_message`. Não há método de download, de impressão nem de extensões. As notas da 0.9.0 não citam permissões, downloads, impressão nem WebExtensions. DevTools existe como servidor (protocolo do Firefox) e vem recebendo melhorias; `servo_menu.rs` registra que o Godri não abre DevTools do Servo.

## Tabela recurso x motor

Legenda: S = tem, P = parcial, N = não. "Fonte" = código (C), notas do Servo (V), não verificado (NV).

| Recurso | Chromium | Servo | Nota | Fonte |
|---|---|---|---|---|
| Bloqueador de rede (anúncios e rastreadores) | S: `webview2_ext::on_requests` | S: `load_web_resource` cancela por `Destination` | Os dois contam bloqueios por aba | C |
| Bloqueador cosmético (CSS) | S: injeção por documento (`on_cosmetics`) | P: `hide_elements` por script depois do carregamento | Pisca de anúncio antes da injeção; impacto não medido | C, NV |
| Scriptlets anti-anúncio | S: `on_page_script` no início do documento | P: `run_scriptlets` depois do carregamento | Rodam tarde; a maioria depende de rodar antes da página | C |
| Permissões por site (câmera, microfone, local, notificação, área de transferência) | S: `permissions.rs` + `PermissionRequested` | N no código: não achei `request_permission` em `servo_engine.rs` | O Servo oferece o gancho; sem ele o comportamento padrão é **não verificado** | C, V |
| Downloads | S: manipulador do WebView2 (`downloads.rs`, `risky_download.rs`) | N: `docs/ARCHITECTURE.md` diz "O Servo não tem manipulador de download" | Link de download numa aba Servo não salva arquivo | C |
| Extensões | S: CRX da Chrome Web Store, `extensions.rs` | N | O Servo não tem WebExtensions nas notas até a 0.9.0 | C, V |
| Tradução | P: lê a página por `eval` e traduz na visão de leitura | N: `Engine::eval` devolve falso no Servo; aba Servo não lê por script | Fluxo `translate_ask` em aba Servo: **não verificado** | C, NV |
| Captura de tela | S: PNG, JPEG e página inteira (`capture_full`) | P: só PNG da área visível (`take_screenshot`) | Sem página inteira, sem JPEG | C |
| DevTools | S: `OpenDevToolsWindow` | N no app: sem porta nem janela; o servidor existe no Servo | `servo_menu.rs`: "Servo has no DevTools to open" | C, V |
| Imprimir e salvar PDF | S | N | `Engine::print` e `save_pdf` só no Chromium | C |
| Buscar na página | S | S: `servo_script` por JavaScript | | C |
| Silenciar aba, detecção de áudio | S | N | `muted` e `audible` padrão falso | C |
| Layout de celular (UA) | S | N | `set_mobile` devolve falso | C |
| Desligar scripts por site | S | N | `site_actions::can_switch_scripts` | C |
| Salvar senhas e autopreenchimento | S: nativo do WebView2 | N | Cofre próprio para o Servo está em aberto (#7 fase B do roadmap) | C |
| Aviso de formulário não enviado | S: `form_dirty` | N | Fecha aba Servo sem aviso | C |
| Proxy manual | S | P: só https; http exige Chromium | Já na issue #36 | C |
| HTTPS-Only | S (`https_only.rs`) | NV | Não achei gancho no Servo | NV |
| Hibernação | S: `suspend` | N | Só descarrega por tempo/pressão | C |
| Vídeo MSE (YouTube) | S | N | Queda automática por sinal (`servo_fallback`) já cobre | C |
| Agente de IA | S (abas do agente forçadas ao Chromium) | N por desenho | `tabs/agent.rs` | C |

## Opções para as lacunas

| Opção | Prós | Contras |
|---|---|---|
| A. Aceitar a assimetria e documentar | Zero custo | Usuário perde download, permissão e aviso sem saber |
| B. Fazer o roteador mandar para o Chromium a aba que precisa do recurso (download, tradução, impressão, senha) | Resolve sem esperar o Servo | Troca de motor visível; custo de memória |
| C. Preencher o que o Servo já oferece: `request_permission`, `request_authentication`, `show_notification`, console | Fecha lacunas de segurança de verdade | Código novo no `servo_engine.rs` (arquivo grande) |
| D. Esperar o Servo (downloads, extensões) | Sem trabalho | Sem data; 0.9.0 não traz nada disso |

## Viabilidade e risco

| Opção | Viabilidade | Risco de segurança |
|---|---|---|
| A | 100% | 30%: sem `request_permission` o comportamento de permissão é incerto (pode negar tudo ou conceder; **não verificado**) |
| B | 80% | 10% |
| C | 75% | 10% |
| D | 100% | 30% |

Estimativas minhas.

## Recomendação

1. **Verificar já** o que o Servo faz sem `request_permission` (conceder, negar ou ignorar). É a única lacuna com risco de segurança. Se conceder, tratar como bug de prioridade média.
2. Implementar C para permissões e autenticação HTTP no Servo (reaproveita `permissions.rs`).
3. B para download: link de download numa aba Servo recai no Chromium (reaproveita `servo_fallback`).
4. Tradução, impressão, DevTools, mute, senhas, aviso de formulário: botão desativado com a explicação "só no Chromium" mais "Abrir no Chromium" (parte do plano de roteamento; #44 já cuida dos sinais automáticos).
5. Reexecutar a medição com `scripts/compat.ps1` estendido para recursos (issue de medição), em vez de só pixels.
6. Atualizar a dependência do Servo para 0.9.0 é decisão do dono (quebra de API possível, ganho de desempenho de 7,66 para 11,84 no Speedometer 3.1 segundo as notas). Issue `needs-decision`.

## Issues derivadas

- Servo: permissões por site e autenticação HTTP (`request_permission`, `request_authentication`).
- Servo: download cai para o Chromium.
- Servo: ações indisponíveis no menu com explicação (tradução, imprimir, mute, senhas).
- Servo: medir a paridade por recurso (estende `compat.ps1`).
- Atualizar o Servo para 0.9.0 (`needs-decision`).

## Fontes (acesso em 2026-12-12)

- Servo, blog: https://servo.org/blog/ ; 0.9.0: https://servo.org/blog/2026/12/11/servo-0.9.0-release/ ; notas da versão: https://github.com/servo/servo/releases/tag/v0.9.0 ; abril: https://servo.org/blog/2026/05/31/april-in-servo/ ; maio: https://servo.org/blog/2026/06/30/may-in-servo/ (user scripts só em `servoshell --userscripts`, nada de API de embedding).
- Interface `WebViewDelegate`: https://github.com/servo/servo/blob/main/components/servo/webview_delegate.rs
- Código e `docs/COMPAT-SERVO.md` do repositório.
- Uma matéria de terceiros diz que o crate `servo` chegou ao crates.io como 0.1.0 em abril de 2026; o app usa 0.8.0 e o docs.rs mostra 0.9.0, então tratei essa matéria como **não confiável**.
