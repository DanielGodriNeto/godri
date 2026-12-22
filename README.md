# Godri

A Windows desktop browser written in Rust. Godri routes each site between two engines in one window: **Chromium via WebView2** for pages that need full compatibility, and **Servo** embedded directly in the process where it renders well. The interface is a native vector UI (Koi Ink) drawn with Win32 GDI/ClearType, with a web-based UI fallback (`--webview-ui`).

Godri also ships an optional AI layer: a BYOM assistant (API keys kept in the Windows Credential Manager), an agent mode that drives tabs through a local authenticated pipe, and a small set of deterministic per-site automations.

> **Status: playtest build.** The browser works and is usable for everyday browsing, but it is an in-progress project with known limits. See [Status and limits](#status-and-limits).

## Features

- **Dual engine**: per-site routing between Chromium (WebView2) and Servo, with automatic fallback to Chromium when Servo fails or renders an empty page, carrying cookies across the switch.
- **Profiles**: separate profiles via `--profile <slug>` or the avatar/settings selector, each with its own data folder, WebView2 folder, Servo config and extension origins. The default profile keeps the existing `%APPDATA%\Godri` location.
- **Import from other browsers**: with explicit consent, import preferences, extensions, passwords (CSV, stored in Windows Credential Manager) and cookies from Chrome/Edge/Firefox profiles.
- **Private tabs**: private tabs with shortcut (`Ctrl+Shift+N`), visible indicator, private theme and start-page notice; private tabs are skipped by hibernation.
- **Tab discard and hibernation**: background tabs drop their engine and restore URL, title and scroll position when selected again. Hibernation respects the per-site "never hibernate" list and skips tabs with media, calls, downloads, forms or private tabs. Measured with 100 tabs: 3498.7 MB → 503.2 MB (-85.6%); 10-tab measurement after integration: ~429 MB → 229 MB.
- **Low idle cost**: event-driven background work instead of constant polling. Idle CPU cycles measured ~52× lower (133.3M → 2.54M cycles, -98.1%).
- **Tab management**: top or vertical tab strip, workspaces, colored groups, pinned tabs, session restore, reopen closed tab, automatic group suggestions (naive Bayes, can be disabled).
- **Picture-in-Picture**: PiP for Chromium-backed pages (status is reported by the page; Servo is not supported).
- **PWAs**: install a site as an app (shortcut plus entry in the local web-app registry). No app list/removal UI or Start Menu integration yet.
- **Built-in tools**: notes, reader mode, reading list, history, bookmarks, downloads with adaptive parallel segmented download and persistent resume.
- **Omnibox editing**: real caret, selection, horizontal scroll, clipboard shortcuts, arrow/Home/End navigation and IME preedit in the native address bar.
- **Command palette**: `Ctrl+K` (or `F2`) to run actions, switch tabs and open settings.
- **Parallel translation**: page translation splits text into chunks processed by a bounded worker pool, keeping original order and falling back sequentially when throttled.
- **Clear on close**: documented storage matrix plus optional cleanup of popups, DevTools, extension storage and UI localStorage.
- **Mouse gestures**: back/forward and navigation gestures on page content.
- **Per-site automations**: rules that apply reader mode or mute when a matching site finishes loading (host patterns, including wildcards).
- **AI and agents**: assistant panel, provider configuration (OpenAI-compatible and local endpoints), AI guard that always confirms sensitive actions such as passwords, payments and CAPTCHAs, Obscura stealth mode with consent (checks DNS resolution and final URL/redirects on the Godri side before showing content), and an agent CLI for scripted/agent-driven browsing under the "Agentes" workspace.
- **Native sidebar**: Feeds and AI side panels rewritten in Rust, showing real data or an honest empty state.
- **Ad and tracker blocking**: filter lists are downloaded at runtime over HTTPS and refreshed weekly; no list is bundled in the repository.
- **Other**: Start Page with speed dials/widgets, settings with search, light/dark themes and accent colors, native taskbar Jump List, `--new-tab`, `--new-window`, `--private`.

## Install from the release zip

Requirements: 64-bit Windows 10/11 and the Microsoft Edge WebView2 Runtime (preinstalled on Windows 11). No Rust toolchain is needed.

1. From the [releases page](../../releases), download `godri-v<version>-win64.zip` and `SHA256SUMS`.
2. Check that `(Get-FileHash <zip> -Algorithm SHA256).Hash.ToLower()` matches the line in `SHA256SUMS`.
3. Extract the whole zip, keeping the DLLs next to `godri.exe`, and run `godri.exe`.

The executable is not code-signed, so Windows SmartScreen may warn before the first run.

## Build and run

Requirements: Windows 10/11, a recent stable Rust toolchain, and the Microsoft Edge WebView2 Runtime (preinstalled on Windows 11).

```powershell
cargo build --release -p godri
target\release\godri.exe servo.org youtube.com
```

Each argument opens a tab. `Ctrl+T` new tab, `Ctrl+L` address bar, `Ctrl+K` command palette; click the `SERVO` / `CHROMIUM` badge to switch engines for the current site.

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

Latest run: **1165 passed, 0 failed, 7 ignored**.

## Status and limits

Godri is honest about where it stands:

- **No action reached 100×.** Of 184 tracked actions, 180 were measured, 4 could not be measured, and 6 have proven floors (page load, navigation, engine startup, native UI idle cost, WebView2 idle cost, and WebView2 clear). Don't expect 100× wins; the real gains are in the idle/CPU, memory-on-discard and per-tab cost areas listed above.
- **Profiles share global resources**: AI provider keys (Windows Credential Manager) and the local agent channel are shared across all profiles; data, WebView2/Servo storage and extension origins are per profile.
- **PiP** is Chromium-only and its state comes from the page.
- **PWAs** have no management list, removal flow or Start Menu integration; shortcut creation uses synchronous XHR.
- **Automations** are intentionally limited to reader mode and mute; AI skills are configured in the UI, and the MCP integration has no tools/tokens yet.
- **Servo** shares one process for all its tabs and has no per-site process isolation. Printing/screenshots of Servo surfaces use `GODRI_SNAPSHOT` rather than `PrintWindow`.
- Performance figures come from a shared test machine, mostly with small sample counts (n=1/2), and a few features were validated in integration builds only.
- Default-browser registration is only written to HKCU on an explicit click and is not reverted automatically.
- Known open items and risks are tracked in the issue tracker; the project is still a playtest build, so expect rough edges.

## Credits and license

Godri builds on the work of many open-source projects. Attribution, original licenses and notes on what was actually copied or only used as inspiration are in [CREDITS.md](CREDITS.md). In short: the Godri code, native chrome, icons and Koi vector art are original to this repository; third-party components (Servo, WebView2 bindings, wry/winit, windows-rs, adblock-rust, and others) remain under their own licenses, and filter lists are downloaded at runtime and never committed.

This repository does not currently include a top-level `LICENSE` file. Third-party components and referenced projects keep their respective licenses; see [CREDITS.md](CREDITS.md) before redistributing or reusing code.

## Português

O Godri é um navegador desktop para Windows escrito em Rust. Ele usa o **Chromium via WebView2** para sites que exigem compatibilidade total e o **Servo** embarcado para os que ele renderiza bem, trocando de motor automaticamente por site. A interface é nativa e vetorial (Koi Ink), com fallback para UI web via `--webview-ui`.

Recursos principais: perfis separados com `--profile <slug>` e seletor na interface, importação de preferências, extensões, senhas (CSV) e cookies de outros navegadores com consentimento, abas privadas, omnibox com edição real (cursor, seleção, rolagem, IME), descarte/hibernação de abas em segundo plano respeitando "nunca hibernar", mídia, chamadas e downloads (medição com 100 abas: 3498,7 MB → 503,2 MB; 10 abas: ~429 MB → 229 MB), custo ocioso ~52× menor em ciclos de CPU, PiP (somente Chromium), PWA, notas, modo leitor, tradução em paralelo com pool limitado, paleta de comandos (`Ctrl+K`), gestos de mouse, automações por site (leitor/silenciar), bloqueio de anúncios com listas baixadas em runtime, assistente de IA com chaves no Credential Manager, modo agente e Obscura com checagem de DNS e redirect final.

Instalar pelo zip da release (Windows 10/11 de 64 bits com WebView2 Runtime): baixe o zip e o `SHA256SUMS` na [página de releases](../../releases), confira o hash com `Get-FileHash`, extraia tudo e execute `godri.exe`. O executável não é assinado; o SmartScreen pode avisar.

Compilar e rodar:

```powershell
cargo build --release -p godri
target\release\godri.exe exemplo.com
```

Testes: `cargo test --release -p godri --locked` — **1165 passaram, 0 falharam, 7 ignorados**.

Estado real: nenhuma das 184 ações acompanhadas chegou a 100× (180 medidas, 4 sem medição, 6 pisos comprovados); Perfis compartilham as chaves de IA e o canal do agente entre perfis (dados, WebView2/Servo e extensões ficam separados por perfil); PiP é só no Chromium; PWA ainda não tem lista/remoção nem integração com o Menu Iniciar. Guia de uso: [docs/GUIA.md](docs/GUIA.md). Créditos e licenças de terceiros: [CREDITS.md](CREDITS.md). O repositório ainda não tem um arquivo `LICENSE` na raiz.
