# Godri

A Windows desktop browser written in Rust. Godri routes each site between two engines in one window: **Chromium via WebView2** for pages that need full compatibility, and **Servo** embedded directly in the process where it renders well. The interface is a native vector UI (Koi Ink) drawn with Win32 GDI/ClearType, with a web-based UI fallback (`--webview-ui`).

Godri also ships an optional AI layer: a BYOM assistant (API keys kept in the Windows Credential Manager), an agent mode that drives tabs through a local authenticated pipe, and a small set of deterministic per-site automations.

> **Status: playtest build.** The browser works and is usable for everyday browsing, but it is an in-progress project with known limits. See [Status and limits](#status-and-limits).

Comparison with Vivaldi (draft, performance not yet measured): [docs/COMPARISON.md](docs/COMPARISON.md).

## Screenshots

<p align="center">
  <img src="docs/shots/overlay-menu-over-page.png" alt="Godri native UI with overlay menu over a web page" width="840" />
</p>

## Features

- **Dual engine**: per-site routing between Chromium (WebView2) and Servo, with automatic fallback to Chromium when Servo fails or renders an empty page, carrying cookies across the switch.
- **Profiles**: separate profiles via `--profile <slug>` or the avatar/settings selector (in both native UI and `--webview-ui`), with create, rename (preserving slug), atomic remove (with confirmation, never default), and optional copy of bookmarks/history/settings from default (never passwords, cookies, or keys).
- **Import from other browsers** (web UI only, `--webview-ui`): with explicit consent, import preferences, extensions, passwords (CSV, stored in Windows Credential Manager) and cookies from Vivaldi, Chrome, Edge and Brave profiles.
- **Private tabs**: private tabs with shortcut (`Ctrl+Shift+N`), visible indicator, private theme and start-page notice; private tabs are skipped by hibernation.
- **Tab discard and hibernation**: background tabs drop their engine and restore URL, title and scroll position when selected again. Hibernation respects the per-site "never hibernate" list and skips tabs with media, calls, downloads, forms or private tabs. Measured with 100 tabs: 3498.7 MB → 503.2 MB (-85.6%), see [docs/WEBVIEW2-DISCARD.md](docs/WEBVIEW2-DISCARD.md).
- **Low idle cost**: event-driven background work instead of constant polling. Measurements are in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).
- **Tab management**: top tab strip in the native UI (vertical tabs exist only in the web UI with `--webview-ui`; UI v4 does not read the tab position in this release), workspaces with domain rules, colored groups, pinned tabs, session restore, reopen closed tab, automatic group suggestions (naive Bayes, can be disabled).
- **Picture-in-Picture** (web UI only, `--webview-ui`): PiP for Chromium-backed pages (status is reported by the page; Servo is not supported).
- **PWAs** (web UI only, `--webview-ui`): install a site as an app (shortcut plus entry in the local web-app registry). No app list/removal UI or Start Menu integration yet.
- **Built-in tools**: local atomic notes, reader mode, reading list, history, bookmarks, downloads with adaptive parallel segmented download and persistent resume.
- **Omnibox editing**: real caret, selection, horizontal scroll, clipboard shortcuts, arrow/Home/End navigation and IME preedit in the native address bar.
- **Command palette**: `F2` to run actions (bound in the native UI code; `Ctrl+K` is not yet confirmed by a manual test in this release), switch tabs and open settings.
- **Parallel translation**: page translation splits text into chunks processed by a bounded worker pool, keeping original order and falling back sequentially when throttled.
- **Clear on close**: documented storage matrix plus optional cleanup of popups, DevTools, extension storage, UI localStorage, and active named profile Servo folders.
- **Mouse gestures**: back/forward and navigation gestures on page content.
- **Per-site automations & policies**: rules that apply reader mode or mute when a matching site finishes loading, plus global and per-site image policies.
- **AI and agents**: assistant panel with safe DOM-only markdown rendering, provider configuration (OpenAI-compatible and local endpoints, secrets zeroed in memory), AI guard that always confirms sensitive/destructive actions, sensitive form fields, and out-of-task egress, Obscura stealth mode with consent (checks DNS resolution and final URL/redirects on the Godri side before showing content), and an agent CLI under the "Agentes" workspace.
- **Native sidebar & UI security**: Feeds and AI side panels rewritten in Rust, plus restrictive CSP on the internal UI protocol.
- **Ad and tracker blocking**: filter lists are downloaded at runtime over HTTPS and refreshed weekly; no list is bundled in the repository.
- **Other**: Start Page with speed dials/widgets, settings with search, light/dark themes and accent colors, native taskbar Jump List, `--new-tab`, `--new-window`, `--private`.

## Install from the release zip

Requirements: 64-bit Windows 10/11 and the Microsoft Edge WebView2 Runtime (preinstalled on Windows 11). The runtime is not in the zip.

1. From the [releases page](../../releases), download `godri-v<version>-win64.zip` and `SHA256SUMS`.
2. Check the hash: `(Get-FileHash <zip> -Algorithm SHA256).Hash.ToLower()`, and compare it with the matching line in `SHA256SUMS`.
3. Extract the whole zip, keeping the DLLs next to `godri.exe`, and run `godri.exe`.

There is no installer. The default profile stays in `%APPDATA%\Godri`.

**SmartScreen:** the executable is not code-signed, so Windows may show "Windows protected your PC". Check the SHA256 first. If it matches and you still want to run it, click **More info** and then **Run anyway**. A matching hash shows the file is the one published here; it does not vouch for the code.

## Build and run

Requirements: Windows 10/11, a recent stable Rust toolchain, and the Microsoft Edge WebView2 Runtime (preinstalled on Windows 11).

```powershell
cargo build --release -p godri
target\release\godri.exe servo.org youtube.com
```

Each argument opens a tab. `Ctrl+T` new tab, `Ctrl+L` address bar, `Ctrl+K` command palette; click the `SERVO` / `CHROMIUM` badge to switch engines for the current site.

Shortcut limit: with focus on a Servo page, browser shortcuts do not work; keys go only to the page. Click the browser interface first.

Shortcut limit: with focus on a Chromium page in the native UI, `Ctrl+K`, `Ctrl+F`, `Ctrl+D` and `Ctrl+Shift+N` may not work. Status: in verification.

To use the web UI fallback instead of the native vector UI:

```powershell
target\release\godri.exe --webview-ui
```

When testing locally, isolate `APPDATA`, `LOCALAPPDATA` and `WEBVIEW2_USER_DATA_FOLDER` so benchmarks and experiments do not touch your regular profile.

User guide (Portuguese): [docs/GUIA.md](docs/GUIA.md).

## Tests

```powershell
cargo test --release -p godri --locked
```

Some tests start local servers and can fail under heavy parallel load. If one fails, run it alone by name, for example `cargo test --release -p godri --locked server_without_ranges_falls_back_to_simple_download`.

## Status and limits

Godri is honest about where it stands:

- **No 100× claim.** Measured figures and the proven performance floors are in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).
- **Profiles share global resources**: AI provider keys (Windows Credential Manager) and the local agent channel are shared across all profiles; data, WebView2/Servo storage and extension origins are per profile.
- **PiP** is Chromium-only and its state comes from the page.
- **PWAs** have no management list, removal flow or Start Menu integration; shortcut creation uses synchronous XHR.
- **Automations** are intentionally limited to reader mode and mute; AI skills are configured in the UI, and the MCP integration has no tools/tokens yet.
- **Servo** shares one process for all its tabs and has no per-site process isolation. Printing/screenshots of Servo surfaces use `GODRI_SNAPSHOT` rather than `PrintWindow`.
- Performance figures come from a shared, noisy test machine; see [docs/PERFORMANCE.md](docs/PERFORMANCE.md) for method and limits.
- Default-browser registration is only written to HKCU on an explicit click and is not reverted automatically.
- Known open items and risks are tracked in the issue tracker; the project is still a playtest build, so expect rough edges.

## Credits and license

Godri builds on the work of many open-source projects. Attribution, original licenses and notes on what was actually copied or only used as inspiration are in [CREDITS.md](CREDITS.md). In short: the Godri code, native chrome, icons and Koi vector art are original to this repository; third-party components (Servo, WebView2 bindings, wry/winit, windows-rs, adblock-rust, and others) remain under their own licenses, and filter lists are downloaded at runtime and never committed.

This repository does not currently include a top-level `LICENSE` file. Third-party components and referenced projects keep their respective licenses; see [CREDITS.md](CREDITS.md) before redistributing or reusing code.

## Português

O Godri é um navegador desktop para Windows escrito em Rust. Ele usa o **Chromium via WebView2** para sites que exigem compatibilidade total e o **Servo** embarcado para os que ele renderiza bem, trocando de motor automaticamente por site. A interface é nativa e vetorial (Koi Ink), com fallback para UI web via `--webview-ui`.

Recursos principais: perfis separados com `--profile <slug>` e seletor na interface (nativa e `--webview-ui`) com criar, renomear, remover e cópia seletiva do padrão, importação de preferências, extensões, senhas (CSV) e cookies de outros navegadores com consentimento, abas privadas, omnibox com edição real (cursor, seleção, rolagem, IME), descarte/hibernação de abas em segundo plano respeitando "nunca hibernar", mídia, chamadas e downloads (medição com 100 abas: 3498,7 MB → 503,2 MB, ver docs/WEBVIEW2-DISCARD.md), PiP (somente Chromium), PWA, notas locais atômicas, modo leitor, tradução em paralelo com pool limitado, paleta de comandos (`Ctrl+K`), gestos de mouse, automações por site e política de imagens, bloqueio de anúncios com listas baixadas em runtime, assistente de IA com renderer markdown DOM-only e chaves zeradas em memória no Credential Manager, modo agente com guardas de ação destrutiva/campos sensíveis/egress e Obscura com checagem de DNS e redirect final.

Instalar pelo zip da release (Windows 10/11 de 64 bits com WebView2 Runtime): baixe o zip e o `SHA256SUMS` na [página de releases](../../releases), confira o hash com `Get-FileHash`, extraia tudo e execute `godri.exe`. O executável não é assinado; o SmartScreen pode avisar. Se avisar, confira o SHA256 antes e, se decidir executar, clique em **Mais informações** e **Executar assim mesmo**.

Atalho limitado: com o foco numa página Servo, os atalhos do navegador não funcionam; as teclas vão só para a página. Clique antes na interface.

Atalho limitado: com o foco numa página Chromium na interface nativa, `Ctrl+K`, `Ctrl+F`, `Ctrl+D` e `Ctrl+Shift+N` podem não funcionar. Situação: em verificação.

Compilar e rodar:

```powershell
cargo build --release -p godri
target\release\godri.exe exemplo.com
```

Testes: `cargo test --release -p godri --locked`. Se um teste com servidor local falhar sob carga paralela, rode-o sozinho pelo nome.

Estado real: não há ganho de 100× afirmado; números e pisos de desempenho em docs/PERFORMANCE.md; Perfis compartilham as chaves de IA e o canal do agente entre perfis (dados, WebView2/Servo e extensões ficam separados por perfil); PiP é só no Chromium; PWA ainda não tem lista/remoção nem integração com o Menu Iniciar. Guia de uso: [docs/GUIA.md](docs/GUIA.md). Créditos e licenças de terceiros: [CREDITS.md](CREDITS.md). O repositório ainda não tem um arquivo `LICENSE` na raiz.
