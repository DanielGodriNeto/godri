# Godri

**Every site gets the engine it deserves.**

Godri is a Windows browser written in Rust. One window, two engines: Chromium (through WebView2) for pages that need full compatibility, and Servo, embedded in the same process, for pages it renders well.

By default (`Auto`), a site goes to the engine remembered for it. Without a memory, it goes to Chromium if it is on the built-in list, and to Servo otherwise. If Servo fails on a page, that tab moves to Chromium and the choice is remembered for the site. Private tabs do not remember it. You can also switch any tab by hand.

[Download v0.3.0-beta.1](../../releases/tag/v0.3.0-beta.1) · [Português](README.pt-BR.md) · [![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

> **Beta.** Windows only, unsigned executable, playtest-grade. Read [Status and limits](#status-and-limits) before you rely on it.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/hero-dark.png" />
    <img src="docs/media/hero-light.png" alt="Godri logo in the dark and light themes, with koi drawn in ASCII characters" width="840" />
  </picture>
  <br/><sub>Illustration, not a screenshot of the app.</sub>
</p>

## Why it exists

Most browsers ship one engine and one interface. Godri tests a different split:

- **Two engines per tab.** Chromium handles the sites that need it. Servo, written in Rust, handles the sites it can render. A site can move between them without losing cookies.
- **A native interface.** The default UI is drawn in Rust with Win32 GDI and ClearType. It does not run a web page for its chrome. A web UI stays available with `--webview-ui`.
- **A koi.** The native UI carries a koi simulation. It is the background of the start page and part of the app's visual identity. It is a small thing, but it is the reason the interface does not look like every other browser.

<p align="center">
  <img src="docs/media/koi.gif" alt="Animated koi drawn in ASCII characters, swimming in a loop" width="840" />
  <br/><sub>Rendered in headless Chrome from the web start page's Koi background (<code>app/ui/js/koi.js</code>). The native start page runs the same simulation (<code>app/src/native_ui/koi.rs</code>). This GIF is not a capture of the app.</sub>
</p>

[Logo studies (work in progress)](https://github.com/DanielGodriNeto/godri-logos)

## Screens

<p align="center">
  <img src="docs/media/classic.png" alt="Classic interface, tab strip on top" width="840" />
  <br/><sub>Real screenshot: the native Classic interface, with the tab strip on top.</sub>
</p>

<p align="center">
  <img src="docs/media/v4-sumi.png" alt="UI v4 in the sumi theme" width="840" />
  <br/><sub>Real screenshot: UI v4, sumi theme. UI v4 is optional and off by default. Turn it on with <code>GODRI_UI_V4=1</code>.</sub>
</p>

<p align="center">
  <img src="docs/media/v4-washi.png" alt="UI v4 in the washi theme" width="840" />
  <br/><sub>Real screenshot: UI v4, washi theme.</sub>
</p>

## Highlights

- Per-site routing between Chromium and Servo, with fallback to Chromium when Servo fails or shows an empty page.
- Background tabs drop their engine and keep URL, title and scroll position. Selecting them again restores the page.
- Private tabs (`Ctrl+Shift+N`), with no hibernation.
- Profiles with `--profile <slug>`. Each profile keeps its own data.
- Ad and tracker blocking with filter lists downloaded at runtime. No list lives in the repository.
- An AI assistant that takes your own API keys (kept in Windows Credential Manager). Buy, send, submit, delete and confirm buttons or links ask first when their text shows it. In this beta it works in the web UI (`--webview-ui`) only. See [Status and limits](#status-and-limits).
- Reader mode, notes, reading list, history, bookmarks and segmented downloads with resume.

<details>
<summary><strong>What works today, and where</strong></summary>

| Area | Native UI (default) | Web UI (`--webview-ui`) |
|---|---|---|
| Top tab strip | yes | yes |
| Vertical tabs | no | yes |
| Picture-in-Picture | no | yes, Chromium pages only |
| Install a site as a PWA | no | yes, no removal list yet |
| Import from other browsers | no | yes, with consent |
| Extensions | Chromium only | Chromium only |

UI v4 is optional (`GODRI_UI_V4=1`). It does not read the tab position in this release.

</details>

## How it compares with Vivaldi

[docs/COMPARISON.md](docs/COMPARISON.md) lists where Vivaldi is ahead today, where Godri differs, and what is not measured yet. Short version: Vivaldi has far more features. Godri is an experiment in engines and memory.

Memory, measured on 2026-12-09 on Windows 11 with the release build of `main` at `438c849`. Five tabs, one run per browser, shared and noisy machine:

| Browser | 5 tabs (MB, private working set) |
|---|---|
| Chrome | 400 |
| Godri, Chromium forced | 424 |
| Godri, Servo auto | 553 |
| Vivaldi | 604 |

Method, idle CPU and startup numbers are in [docs/PERFORMANCE.md](docs/PERFORMANCE.md). Godri does not claim a 100× gain. The performance floors are listed there.

## Architecture

<p align="center">
  <img src="docs/media/engines.svg" alt="Godri routes each tab to Servo or Chromium, with the same native UI" width="840" />
</p>


```mermaid
flowchart LR
    UI["Native UI in Rust<br/>Win32 GDI, tabs, omnibox"] --> R["Router<br/>per site"]
    R -->|"needs full compatibility"| C["Chromium<br/>via WebView2"]
    R -->|"renders well"| S["Servo<br/>embedded"]
    C -. "cookies carry over" .-> S
    UI --> P["Profiles<br/>per-profile data"]
    UI --> A["AI layer<br/>keys in Credential Manager"]
```

Design details live in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/IPC.md](docs/IPC.md).

## Quick start

Requirements: Windows 10 or 11, a recent stable Rust toolchain, and the Microsoft Edge WebView2 Runtime (preinstalled on Windows 11).

```powershell
cargo build --release -p godri
target\release\godri.exe servo.org youtube.com
```

Each argument opens a tab. Or use the release zip: check `SHA256SUMS`, extract everything and run `godri.exe`. The executable is not signed, so SmartScreen may warn. Details are in [Install from the release zip](#install-from-the-release-zip).

Start the web UI fallback:

```powershell
target\release\godri.exe --webview-ui
```

## Shortcuts

| Keys | Action |
|---|---|
| `Ctrl+T` | New tab |
| `Ctrl+Shift+N` | New private tab |
| `Ctrl+W` | Close tab |
| `Ctrl+Shift+T` | Reopen closed tab |
| `Ctrl+Tab` | Next tab |
| `Ctrl+1` to `Ctrl+9` | Select tab |
| `Ctrl+L` or `F6` | Focus address bar |
| `F2` | Command palette (web UI only) |
| `Alt+Left` / `Alt+Right` | Back / forward |
| `Ctrl+R` or `F5` | Reload |
| `Ctrl+F`, `F3` | Find, find next (no find bar in the native UI yet) |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Zoom in / out / reset |
| `Ctrl+D` | Bookmark (no visual confirmation in the native UI) |
| `F9` | Reader mode |
| `Ctrl+Shift+S` / `Ctrl+Shift+A` | Screenshot capture |
| `F10` | Main menu |

Limits: with focus on a Servo page, browser shortcuts do not work. Click the interface first. In the native UI, the command palette (`F2`) and a find bar do not exist yet. `Ctrl+K` moves focus to the address bar. `Ctrl+D` saves a bookmark with no visual confirmation. `Ctrl+Shift+N` opens a private tab, but the native UI shows no indicator yet. With focus on a Chromium page, `Ctrl+F` has not been verified. The zoom shortcuts (`Ctrl+=`, `Ctrl+-`, `Ctrl+0`) in the native UI were not yet confirmed by a manual test for this version. Zoom works through the on-screen buttons.

## Privacy

- AI provider keys go to Windows Credential Manager. The app overwrites the key buffers it controls after use. It does not guarantee that no copies remain in memory.
- Ad and tracker lists download over HTTPS at runtime and refresh weekly.
- Clearing data on close is documented per storage type in [docs/GUIA.md](docs/GUIA.md).
- When the AI agent is on, it asks for your yes before it clicks a button or link whose text looks like buy, send, submit, delete or confirm, and before it leaves the site of the task. The check goes by the text, so a button with a vague label can slip through, and typing into a field does not ask. Keep an eye on it.

## Install from the release zip

Requirements: 64-bit Windows 10 or 11, and the WebView2 Runtime. The runtime is not in the zip.

1. From the [releases page](../../releases), download `godri-v<version>-win64.zip` and `SHA256SUMS`.
2. Check the hash: `(Get-FileHash <zip> -Algorithm SHA256).Hash.ToLower()`, and compare it with the matching line in `SHA256SUMS`.
3. Extract the whole zip, keeping the DLLs next to `godri.exe`, and run `godri.exe`.

There is no installer. The default profile stays in `%APPDATA%\Godri`.

**SmartScreen:** the executable is not code-signed. If Windows shows "Windows protected your PC", check the SHA256 first. If it matches, click **More info**, then **Run anyway**. A matching hash shows the file is the published one. It does not vouch for the code.

## Status and limits

- **Beta.** Good enough for everyday browsing in testing. Expect rough edges.
- **Known issue.** during testing this build closed unexpectedly on some real websites, including Wikipedia. We are investigating; a fixed beta will follow.
- **Native UI gaps.** The command palette (`F2`) is web UI only. The native UI has no find bar yet and no private-tab indicator, and `Ctrl+D` gives no visual confirmation.
- **Windows only.**
- **Profiles share AI keys and the agent channel.** Data, WebView2 and Servo storage, and extension origins are per profile.
- **PiP, PWA and import** work only in the web UI (`--webview-ui`).
- **AI assistant.** The native AI panel is still an empty placeholder. Native settings pick the provider, but the key is entered only with `--webview-ui`.
- **Zoom shortcuts** in the native UI are not yet confirmed by a manual test. Zoom works through the on-screen buttons.
- **UI v4** is optional and experimental (`GODRI_UI_V4=1`). It does not read the tab position in this release.
- **PWAs** have no management list, removal flow or Start Menu entry.
- **No http warning** in the Classic UI yet.
- **Servo** shares one process for all its tabs. It has no per-site process isolation.
- **Performance figures** come from one noisy machine. See [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Roadmap

The full plan is in [docs/ROADMAP.md](docs/ROADMAP.md). It has seven parts. The main ones:

1. Window foundation.
2. Address bar.
3. Passwords and extensions, with Chromium as the first target.
4. Visual polish.
5. Sidebar, start page and status.
6. Extras.
7. AI setup and improvements.

## Contributing

Open an issue before a large change. For code, keep one logical change per commit, and run the tests before you push:

```powershell
cargo test --release -p godri --locked
```

Some tests start local servers and fail under heavy parallel load. Run such a test alone by name.

When you test locally, isolate `APPDATA`, `LOCALAPPDATA` and `WEBVIEW2_USER_DATA_FOLDER`. Then your regular profile stays untouched.

<details>
<summary><strong>Tests</strong></summary>

```powershell
cargo test --release -p godri --locked
```

Example of a single test run by name: `cargo test --release -p godri --locked server_without_ranges_falls_back_to_simple_download`.

</details>

## Credits

Godri builds on open-source work: Servo, WebView2 bindings, wry, winit, windows-rs, adblock-rust and others. [CREDITS.md](CREDITS.md) lists each project, its license, and whether its code was copied or only used as a reference. Third-party components keep their own licenses (Servo, for example, is MPL-2.0).

## License

Godri is licensed under the [Apache License 2.0](LICENSE). You can use, modify and distribute it, including commercially. If you redistribute the code or a derivative work, keep the notices in [NOTICE](NOTICE), in the app, the documentation or the repository.

Credit you can copy:

```
Based on Godri (https://github.com/DanielGodriNeto/godri), Apache-2.0
```

If you only take ideas, a credit is appreciated but not required by the license: a code license does not cover ideas.

## Português

Leia o [README em português](README.pt-BR.md).
