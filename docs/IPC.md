# Godri — UI ↔ core contract (v2)

The browser chrome is an HTML app (`app/ui/`) running in a WebView2 layer that
covers the whole window. Page content (Servo or Chromium views) is drawn ABOVE it,
inside the rectangle the UI reports with `layout`. Anything the UI draws inside
that rectangle is hidden while a web tab is active. Internal pages
(`godri://start`, `godri://settings`) have no engine: the core hides every
engine view and the UI draws the page in that rectangle.

UI files are served by the core from the custom protocol `godri://ui/<path>`
(on Windows WebView2 exposes it as `http://tandem.localhost/<path>`; use only
relative paths inside the UI). `index.html` must also work opened directly from
disk with no `window.ipc`: then it runs on built-in mock state (for design QA).

## UI → core

`window.ipc.postMessage(JSON.stringify({cmd, ...}))`. Unknown commands are ignored.

| cmd | fields | effect |
|---|---|---|
| `ready` | | core replies with a full `onState` |
| `layout` | `x, y, width, height` (CSS px, relative to window) | content rect for engine views |
| `overlay` | `open`, `popups` | the UI draws a menu, dropdown or dialog over the page area (`open: true`) or closed it. The core hides every page view and the web panel view while it is open and shows them again on `false`; the `layout` rects do not change, so pages are not resized. `popups` lists `[x, y, width, height]` (CSS px) of menus, dropdowns and cards: the page stays visible, the core raises the UI view above the pages and clips it (window region) to the chrome plus those rects. Clicks outside a popup reach the page, and the core calls `window.godri.onPopupDismiss()` to close it. A Servo tab hides instead, as for `open`. Sent only when the state changes |
| `navigate` | `text` | URL or search text, active tab |
| `new_tab` | `url?` | default `godri://start` |
| `select` | `id` | |
| `close` | `id` | |
| `reopen_closed` | | last closed tab |
| `move_tab` | `id, index` | reorder |
| `pin` | `id, pinned` | |
| `set_group` | `id, group` (string or null) | user feedback for the grouping model |
| `set_workspace` | `id, workspace` | |
| `swap` | | active tab to the other engine |
| `back` / `forward` / `reload` / `stop` | | active tab |
| `zoom` | `level` (0.25–5.0) | active tab; also saved for the tab's site (`site_prefs.json`), so the site opens with it next time |
| `site_pref` | `images?, scripts?, never_hibernate?, reset?` | page actions for the site of the active tab: `images` false drops its image requests (both engines), `scripts` false turns JavaScript off (Chromium only; Servo tabs get a toast), `never_hibernate` true keeps the site's tabs from being hibernated, `reset` clears zoom and all switches. The tab reloads. Only http(s) hosts are stored, at most 500 sites |
| `site_info` | | silent. Answers with `onSiteInfo` for the active tab: host, origin, HTTPS, certificate issuer (null when the engine cannot report it), permissions of the current origin only, blocked count and engine. Nothing is sent off the machine |
| `site_clear_data` | | clears cookies and site storage of the active page's origin in its engine (Chromium through the DevTools protocol; Servo through its site data manager) and reloads it. Toast with the result; internal pages get a refusal toast |
| `pick_downloads_dir` | | opens the system folder picker; the choice reaches the core only (never as text from the UI), is checked again and saved as `downloadDir`, and a toast says where downloads go |
| `find` | `text, backwards?, clear?` | find in page, active tab. Chromium uses `window.find`; Servo walks the text and wraps matches in `<mark>` (a match split across elements is missed). Hibernated and internal tabs get a toast. `clear` drops the selection and the marks |
| `reader` | `on?` | reader view of the active tab; `on` omitted toggles. Chromium only with a page open: others get a toast. Asks the page for its article (validated in `reader.rs`), then pushes `onReader` |
| `capture` | `area?, full?, copy?` | picture of the active page (a Chromium or Servo tab with a page open; others get a toast; Servo gives the visible part only, so `full` fails there). Without flags the PNG is saved in `Pictures\Godri` (`Godri <date> <time>.png`, never overwriting) and a toast names the file. `area: true` sends the picture to the UI with `onCapture(url, "crop")` and waits for `capture_save`. `copy: true` sends it with `onCapture(url, "copy")` and the UI puts it on the clipboard. `full: true` takes the whole page through the DevTools protocol (`Page.getLayoutMetrics`, then `Page.captureScreenshot` with `captureBeyondViewport`); the page is cut at 8000 x 16000 CSS px and scaled down above 32 million pixels; `full` with `area` ignores `area` |
| `print` | | opens the print dialog of the active page (Chromium tab with a page open; others get a toast) |
| `page_menu_close` | | the UI closed the Servo page menu without a pick (sent after any close, a pick included; silent, no state push) |
| `page_menu_pick` | `index` | picks entry `index` of the Servo page menu last sent with `onPageMenu`; the core ignores it when that menu is gone |
| `save_pdf` | | prints the active page to a PDF in Downloads (`<title>.pdf`, then `<title> (1).pdf`, ..., never overwriting); a toast names the file or says why it failed; layout comes from `pdfOrientation`, `pdfMargins` and `pdfBackgrounds` |
| `capture_save` | `png` | saves a cropped capture the UI made (base64 PNG, no prefix, at most 16 MB, checked as PNG). The UI never chooses the folder |
| `tile` | `ids` | shows 2 to 4 distinct Chromium tabs side by side in the content area (2 and 3 are columns, 4 is a 2x2 grid, in the order of `ids`). The first becomes active unless the active tab is in the set. Servo, internal, reader and agent tabs get a toast. Closing a tab leaves the set; with fewer than 2 left it dissolves |
| `untile` | | separates the tiled tabs |
| `tile_resize` | `cols, row` | silent. Column and row shares of the tiles (`cols` has one share per column, `row` the top row of a 2x2 grid). Clamped so no tile is under 15% and the shares sum to 1; bad input is ignored |
| `tile_save` | `name` | saves the tiled tabs of the active workspace (URLs and shares) as a named layout. 8 per workspace, 60 total, same name replaces |
| `tile_apply` | `id` | opens a saved layout in the active workspace and tiles it |
| `tile_delete` | `id` | deletes a saved layout |
| `webpanel_add` | `url, title?` | pins a site (http or https only, 12 at most) to the side panel and opens it; the same address twice opens the existing panel |
| `webpanel_remove` | `id` | removes a web panel (closes its view if open) |
| `webpanel_open` | `id` | opens web panel `id`: a Chromium view in the rect from `panel_layout` |
| `webpanel_close` | | hides the open web panel; its view keeps running in the background so its unread count updates |
| `webpanel_zoom` | `id, level` | panel page zoom, 0.25 to 3.0, saved with the panel |
| `webpanel_mobile` | `id, mobile` | asks the site for its phone layout (Android Chrome user agent) and reloads; saved with the panel |
| `panel_layout` | `x, y, width, height` | where the web panel body is, in the same units as `layout`; height 0 hides the view (sent when no web panel is shown) |
| `mute` | `id, muted` | mute or unmute the sound of tab `id`. Chromium tabs with an engine only: others get a toast. The state is read back from the page, so the next snapshot shows `muted` |
| `session_save` | `name, workspace?` | saves the open tabs (or only those of `workspace`) as a named session in `sessions.json`. Same name (ignoring case) replaces. Only http, https and godri URLs are kept; at most 300 tabs per session and 50 sessions. Agent tabs are never saved. Toast with the result |
| `session_open` | `id` | adds the saved tabs after the open ones (hibernated, the saved active tab is shown); recreates its workspaces. Nothing is closed |
| `session_delete` | `id` | removes a saved session; open tabs do not change |
| `hibernate` | `id` | unload engine now, keep tab |
| `agent_resume` | `id` | the human hands an agent tab back ("Devolver para a IA") |
| `agent_stop` | | "Parar IA": revoke the agent until restart, cancel what is waiting, drop late replies, rotate the token, close the agent tabs (never the user's) |
| `ai_provider_set` | `kind, base_url?, model` | chooses the AI model: `kind` is `ollama`, `lmstudio`, `openai` (any OpenAI-compatible API) or `anthropic`; empty `base_url` means the provider default; remote hosts need `https`, `http` only to this computer. Refusal comes as a toast; nothing changes. See docs/AI-PROVIDER.md |
| `ai_provider_clear` | | back to the default: no AI model |
| `ai_key_set` | `kind, key` | saves the key of `kind` in the Windows Credential Manager. It is never sent back; the toast is fixed text |
| `ai_key_clear` | `kind` | deletes that key |
| `ai_test` | none | tests the saved provider with a tiny request (15 s limit per phase, one at a time). Silent; the answer is `onAiTest` |
| `default_browser_get` | none | reads the per-user Windows registration of Godri as a default browser candidate and answers with `onDefaultBrowser`. Silent |
| `default_browser_register` | none | writes this executable into `HKCU\Software\Clients\StartMenuInternet\Godri` (client, open command, icon, http/https capabilities) and `HKCU\Software\RegisteredApplications`. It never changes the Windows default: the user still picks Godri in Windows Settings. Answers with `onDefaultBrowser` including a fixed message. Silent; explicit user action only |
| `default_browser_open_settings` | none | opens the Windows default-apps settings page (`ms-settings:defaultapps`). Silent; explicit user action only |
| `nl_command` | `text` | local natural-language command (PT/EN, up to 300 characters): deterministic parser for new/close tab, reload, back/forward, zoom in/out/reset/set N% (25–500), reader on/off/toggle, find text, mute/unmute, open/search text. Dispatches the existing core actions, toasts the result and answers `onNlCommand`; never calls a model. Unknown text changes nothing |
| `mcp_test` | `url?`, `index?` | tests an MCP server (the given `url` or the saved `mcpServers[index]`): validates the address and sends only the JSON-RPC `initialize` + `notifications/initialized` POST handshake (short timeout, one at a time). No tool is called and nothing is saved. Silent; the answer is `onMcpTest` |
| `obscura_stealth` | `on, accept_version?` | the global stealth switch of the research helper (off by default). Turning it on needs `accept_version` equal to `state.obscura.noticeVersion` (the box was ticked for that text); otherwise a toast asks for the acceptance. Turning it off needs nothing. See docs/OBSCURA-STEALTH.md |
| `obscura_run` | `req, task` | starts a read-only research task (at most 2000 characters). One at a time. Silent (no state push); the answer is `onObscura` |
| `permission_answer` | `id, allow, remember?` | answers the site permission prompt `id` (`state.permissionPrompt`). Without an answer, within 45 s, or when the tab closes, the request is denied. `remember` is honoured only for http(s) origins |
| `permission_revoke` | `origin, kind?` | forgets a remembered decision; without `kind`, all of the origin's. An unknown `kind` is ignored |
| `permission_revoke_all` | | forgets every remembered site permission |
| `settings_set` | `settings` (full object) | persisted to `%APPDATA%\Godri\settings.json` |
| `bookmark_add` | `url, title, folder?` | |
| `bookmark_remove` | `id` | |
| `note_save` | `id?, text, url?, quote?` | |
| `note_remove` | `id` | |
| `reading_add` | `url, title` | |
| `reading_remove` | `id` | |
| `history_clear` | | |
| `history_remove` | `id` | |
| `history_remove_url` | `url` | forgets every visit of that address (the × on an address bar suggestion) |
| `suggest_query` | `text, seq` | silent. Only when `searchSuggest` is true, the text passes `suggest::may_send` (at most 100 characters, no control characters, no user name or password in an address) and the engine has an endpoint (DuckDuckGo, Google, Bing, Brave; not Startpage): the core asks the engine over HTTPS through WinHTTP (no cookies, no redirects, about 1 s) and answers with `onSuggest`. Older requests that have not started are dropped. Otherwise nothing happens and nothing leaves the machine |
| `omnibox_typed` | `url` | the user picked this address from the address bar; adds one to the `typedCount` of its newest history entry (frecency bonus) |
| `omnibox_query` | `text, seq` | silent (no state push). The core answers at once with `onOmnibox(seq, answer)`, from the bookmarks and the history, ranked by frecency (see below) |
| `assistant_ask` | `req, mode, ids, question?, confirm?` | question for the assistant panel. `mode` is `summary` or `ask` (`ask` needs a `question`, at most 2000 characters); `ids` are 1 to 6 tabs (repeats dropped). Each web page in a Chromium tab is read with the reader script and sent to the model as untrusted data. Agent tabs (and private tabs, when they exist) are never read unless their id is in `confirm`; without it the core answers `status: "consent"`. One model call at a time. Silent (no state push); the answer is `onAssistant`. See `docs/ASSISTANT.md` |
| `feeds_get` | | asks for the feed list and unread items; the answer is `onFeeds`. Silent |
| `feed_add` | `url` | subscribes to a feed. Only https, public DNS names (no IP, no local names); at most 30 feeds. The page or the feed is fetched by the core, with size and item limits and no DTD or external entities. Silent; the answer is `onFeeds` |
| `feed_remove` | `id` | drops a feed and its cached items. Silent |
| `feed_refresh` | | refreshes every feed now (also runs every 30 minutes). Silent |
| `feed_read` | `feed, key` | marks one item read (`key` is the item key from `onFeeds`). Silent |
| `feed_detect` | | looks for `<link rel=alternate>` feeds in the active tab; the answer is `onFeedCandidates`. Silent |
| `translate` | `req, id, lang, confirm?` | translates the readable text of tab `id` into `lang` (a short whitelist of language tags) with the configured AI provider. Page text goes as untrusted data in a fenced block. Agent or private tabs need `confirm: true`, otherwise the core answers `status: "consent"`. With no provider the answer is a clear `error` and nothing is sent. The page is not changed; the answer is `onTranslate`. Silent |
| `picture_in_picture` | | toggles Picture-in-Picture on the active Chromium tab: leaves PiP when a video is in it, otherwise asks the playing `<video>` (or the first one) for PiP. Internal, agent, hibernated, Servo and tab-less cases are refused with a toast; a page without the API or a browser refusal (for example `NotAllowedError`) becomes a clear message. The answer is `onPictureInPicture`. Silent |
| `pwa_install` | | installs the active http(s) site as a web app: reads `<link rel=manifest>` and its manifest (falling back to the page title and URL when there is none), validates name/start URL/display/color/icon (start URL stays on the page's origin), writes a real `.lnk` shortcut under the profile data folder (`webapps/<slug>.lnk`: `%APPDATA%\Godri\webapps\<slug>.lnk` on the default profile, `%APPDATA%\Godri\profiles\<slug>\webapps\<slug>.lnk` on a named one) pointing to the exe with `--new-window <url>` (plus `--profile <slug>` when installed from a named profile), and updates `webapps.json` in the same folder with `{name,start_url,shortcut}`. Private, agent, internal, hibernated and non-http(s) tabs are refused. The answer is `onPwa`. Silent |
| `download_open` | `id` | open the file's folder |
| `group_rename` | `from, to` | |
| `profile_create` | `name?, copy_default?` | creates a named profile in `%APPDATA%\Godri\profiles.json` (display name optional, default `Perfil N`; slug generated from the name; data folder `%APPDATA%\Godri\profiles\<slug>`, local folder `%LOCALAPPDATA%\Godri\profiles\<slug>`). With `copy_default: true`, copies only `bookmarks.json`, `history.json` and `settings.json` from the default profile; never copies passwords, cookies, keys, sessions, extensions, WebView2 or Servo data. Toast with the result; state is pushed with the updated list |
| `profile_open` | `slug` | opens the profile in a new process/window (`current_exe --profile <slug>`); the current window stays on its profile. Refuses the active profile, unknown slugs and bad slugs with a toast; never changes this process's roots. Success also shows a toast |
| `profile_rename` | `slug, name` | renames a named profile: changes the display name and avatar initials only; the slug, folders, color and creation time stay the same. Never the default profile (toast with the error) |
| `profile_remove` | `slug` | removes a named profile with explicit UI confirmation: stages both profile folders, removes its entry from `profiles.json` atomically, then deletes the staged folders (rollback on any failure before the registry commit). Refuses the default profile, the active profile and unknown slugs |
| `profile_color_cycle` | | cycles the color of the active named profile in the registry (default profile has no own color; toast says so) |

### Janela (frameless; the core handles these, the model never sees them)

| cmd | fields | notes |
|---|---|---|
| `window_drag` | | `pointerdown` (left button) on the empty bar; the core calls `drag_window()` |
| `window_resize` | `direction` | `n s e w ne nw se sw`; `pointerdown` on a 6 px edge; `drag_resize_window()` |
| `window_minimize` | | |
| `window_toggle_maximize` | | also sent by a double click on the empty bar |
| `window_close` | | exits the app like the old close button |

## core → UI

- `window.godri.onState(state)` — full snapshot, sent on `ready`.
- `window.godri.onStatePatch(patch)` — partial snapshot with only the top-level fields that changed since the last push (or `tabUpdates: [tab, ...]` when only a subset of existing tabs changed). Unchanged ticks emit nothing.
- `window.godri.onToast(text)` — short user message.
- `window.godri.onWindowState({maximized})` — sent on every window resize; the UI switches the maximize/restore icon and hides the resize edges while maximized.
- `window.godri.onThumb(id, dataUrl)` — page picture (JPEG data URL, full size) of the active Chromium tab, sent about a second after a page finishes loading or a tab is shown (at most every 4 s per tab). The UI shrinks it, keeps at most 40 in memory and never saves them.
- `window.godri.onKey({key, ctrlKey, shiftKey, altKey})` — a shortcut the user pressed while a Chromium page had the keyboard. The core keeps only Godri-owned combinations (`shortcut_keys.rs`), moves focus to the UI and sends them here; the UI replays them as a `keydown` on the window.
- `window.godri.onCapture(dataUrl, mode)` — PNG data URL of the page; `mode` is `"crop"` (answer to `area`) or `"copy"` (answer to `copy`).
- `window.godri.onPageMenu({items:[{label,enabled,sep?}], x, y})` — page menu of a Servo tab (the core builds the entries from what Servo reports). The UI draws it and answers with `page_menu_pick{index}`; the selected text is read first, so the menu appears a moment after the click; the UI sends `page_menu_close` when the menu closes.
- `window.godri.onOmnibox(seq, {inline, items})` — answer to `omnibox_query`; `seq` is the number the UI sent, so it can drop late answers. `items` has at most 6 rows `{url, title, bookmark, historyId}` (every word of `text` found in the title or the address; `historyId` is null for a bookmark never visited, and is what `history_remove` takes). `inline` is `text` plus the rest of the best host (`yo` gives `youtube.com`), or null; it only completes up to the end of the host, and never for text with a space, a path (`/ ? # @ :`) or a scheme other than http(s). Empty `text` gives no rows. Frecency per address: each visit counts 100 (up to 4 days old), 70 (14), 50 (31), 30 (90) or 10, plus 40 per `omnibox_typed` and 150 for a bookmark; a host adds the scores of its addresses.
- `window.godri.onSuggest(seq, phrases)` — answer to `suggest_query`: at most 6 phrases, possibly none (timeout, error). The UI drops answers whose `seq` is not the last one.
- `window.godri.onFind({n, ok})` — answer to `find`: `n` matches in the page text, `ok` true when one was selected.
- `window.godri.onAiTest({status, message, action?})` — answer to `ai_test`. `status` is `ok` or `error`; `message` is a fixed sentence (never network text); `action` may be `open_settings`. The UI draws it with `textContent`.
- `window.godri.onDefaultBrowser({registered, matchesCurrent, command?, message?})` - answer to `default_browser_get`/`default_browser_register`. `registered` is true when the open command and the `RegisteredApplications` entry exist; `matchesCurrent` compares the open command with this executable; `message` is a fixed sentence shown as text. The UI draws every field with `textContent`.
- `window.godri.onNlCommand({status, action, message})` — answer to `nl_command`. `status` is `ok`, `error` or `unknown`; `action` is the intent name or null; `message` is plain text.
- `window.godri.onMcpTest({status, message})` — answer to `mcp_test`. `status` is `ok` or `error`; `message` is a fixed sentence (never server or network text). The UI draws it with `textContent`.
- `window.godri.onAssistant({req, status, ...})` — answer to `assistant_ask` (same `req`; the UI drops other numbers). `status` is `done` (`text`, `citations: [{n, tab, title, url}]`, `skipped: [tab ids with no readable text]`), `consent` (`tabs: [{id, title}]` waiting for the user's yes) or `error` (`message`). `text` is plain text with `[n]` markers; the UI draws it with `textContent` and turns `[n]` into a button only when citation `n` exists and its `url` is http(s). A citation `url` is the page address plus a `#:~:text=` fragment of the quoted passage.
- `window.godri.onFeeds({feeds, items, unread, busy})` — `feeds: [{id, title, url, unread, failed}]`, `items: [{feed, key, title, url, time, summary, read}]`. `summary` is plain text (markup stripped by the core); the UI draws it with `textContent`. The cache is erased with "limpar histórico"; subscriptions stay.
- `window.godri.onFeedCandidates({feeds: [{url, title, subscribed}]})` - answer to `feed_detect`.
- `window.godri.onPictureInPicture({status, message})` - answer to `picture_in_picture`. `status` is `entered`, `exited`, `no-video`, `unsupported` or `error`; `message` is a fixed plain sentence for the toast (never page text).
- `window.godri.onPwa({status, ...})` - answer to `pwa_install`. `status` is `ok` (`name`, `start_url`, `shortcut`, `path`, `display`, `theme_color`, `icon`, `message`) or `error` (`message`). `shortcut` is relative to the profile data folder (`webapps/<slug>.lnk`); `path` is the full file path.
- `window.godri.onSiteInfo(info | null)` - answer to `site_info`. `info` is `{host, origin, https, certificateIssuer, permissions: [{origin, kind, decision}], blocked, engine, clearDataSupported}` for the active tab, or null for internal/non-web pages. Only the current origin's permissions are included. `certificateIssuer` is null when the engine has no API for it (both engines today), shown as "indisponível".
- `window.godri.onTranslate({req, status, ...})` — answer to `translate`. `status` is `done` (`lang`, `url`, `title`, `paragraphs`, `truncated`), `consent` (`tabs`) or `error` (`message`). The UI shows the text in a reading dialog with `textContent`; the page DOM is not rewritten.
- `window.godri.onObscura({req, status, ...})` — answer to `obscura_run` (same `req`). `status` is `done` (`text`, plain text written by the model from web pages: the UI draws it with text nodes only), `captcha` (`message`: a site asked for a CAPTCHA and the task stopped) or `error` (`message`). `state.obscura` is `{stealth, needsNotice, noticeVersion, noticeText, binary}` with `binary` one of `ready`, `missing` or `unpinned`.
- `window.godri.onReader(id, article)` — article for the reader view of tab `id`: `{title, byline, site, lang, minutes, blocks}`, blocks being `{t:"h2"|"h3"|"p"|"li"|"quote"|"pre", x}` or `{t:"img", src, alt}` (https only). Without an article the core sends a toast and no `onReader`. The UI draws it with `textContent` only.

```jsonc
{
  "tabs": [{
    "id": 1, "url": "https://…", "title": "…",
    "engine": "servo" | "chromium" | "internal",
    "active": true, "pinned": false, "hibernated": false, "loading": false,
    "group": "Trabalho" | null,          // null = ungrouped
    "groupSuggested": true,             // set by the model, not by the user
    "workspace": "Geral",
    "zoom": 1.0,
    "blocked": 0,                        // requests the blocker dropped on the current page
    "reader": false,                    // showing the article, see onReader
    "hoverUrl": "https://…" | null,         // the link under the mouse, active tab only (cleaned, at most 2048 characters)
    "canBack": true, "canForward": false,   // the engine has history in that direction (true while the tab has no engine)
    "audible": false,                   // the page makes sound (true even when muted)
    "muted": false,
    "tiled": false,                     // shown side by side with other tabs (see tile)
    "tabMB": 42 | null,                 // last Servo memory report for this tab; null = indisponível (no report yet)
    "agent": false,                     // true for tabs in workspace "Agentes"
    "agentWaiting": null | "reason"     // set while the agent waits for the human
  }],
  "closedCount": 2,
  "workspaces": ["Geral", "Trabalho"],
  "groups": [{ "name": "Trabalho", "color": "#4fa3a5" }],
  "bookmarks": [{ "id": 1, "url": "", "title": "", "folder": "Favoritos" }],
  "history": [{ "id": 1, "url": "", "title": "", "time": 1765100000, "typed_count": 0 }],   // newest first, max 300
  "notes": [{ "id": 1, "text": "", "url": null, "time": 0 }],
  "reading": [{ "id": 1, "url": "", "title": "", "time": 0 }],
  "sessions": [{ "id": 1, "name": "Pesquisa", "time": 1765100000, "tabs": 6, "workspaces": ["Geral"] }],   // named sessions, newest first
  "downloads": [{ "id": 1, "url": "", "file": "C:\\…\\x.zip", "state": "running" | "done" | "failed" }],
  "blocker": { "mode": "off" | "trackers" | "ads", "ready": true },   // ready = rules loaded; until then nothing is blocked
  "webPanels": [{ "id": 1, "title": "Chat", "url": "https://…", "zoom": 1.0, "mobile": false }],   // sites pinned to the side panel
  "webPanel": 1 | null,                // web panel open now
  "panelUnread": { "1": 3 },          // panel id to the count at the start of its page title, "(3) Chat"; absent when 0
  "tile": { "ids": [1, 2], "cols": [0.5, 0.5], "row": 0.5 } | null,   // tiles on screen and their shares
  "tileLayouts": [{ "id": 1, "name": "…", "workspace": "…", "count": 2 }],   // saved tile layouts
  "memory": { "appMB": 480, "liveTabs": 3, "hibernatedTabs": 2 },
  "agent": { "enabled": true, "active": true },   // enabled: pipe is up; active: not revoked
  "ai": { "configured": false, "ready": false, "kind": null, "baseUrl": null, "model": null, "needsKey": false, "keyHints": { "openai": "••••1234" } },   // never a key, only masks
  "permissionPrompt": null,     // or { id, origin, kind: "camera"|"microphone"|"geolocation"|"notifications"|"clipboard"|"multiple_downloads", canRemember, topOrigin? }
  "permissions": [],            // remembered decisions: [{ origin, kind, decision: "allow"|"block" }]
  "site": { "host": "example.com", "zoom": 1.25, "images": true, "scripts": true, "neverHibernate": false, "scriptsSupported": true },   // page actions of the active tab; zoom is null when unset
  "profile": { "slug": "default", "name": "Padrão", "initials": "P", "color": "#6f9fd8", "isDefault": true, "active": true },   // active profile of this process
  "profiles": [{ "slug": "default", "name": "Padrão", "initials": "P", "color": "#6f9fd8", "isDefault": true, "active": true }],   // registry list, default first
  "settings": { /* see below */ }
}
```

## Settings (UI owns defaults; core reads the fields it needs)

```jsonc
{
  "theme": "dark" | "light" | "system",
  "accent": "#e8743b",
  "density": "compact" | "comfortable",
  "tabPosition": "top" | "left",
  "panelSide": "left" | "right",
  "showStatusBar": true,
  "searchEngine": "duckduckgo" | "google" | "bing" | "brave" | "startpage",
  "enginePolicy": "auto" | "servo" | "chromium",
  "hibernateMinutes": 10,            // 0 = never
  "proxyMode": "system" | "none" | "manual",   // read once at start; a change needs a restart
  "proxyServer": "host:port",        // manual only; http proxy, no credentials, bad value = system proxy
  "autoGroup": true,
  "searchSuggest": false,            // search suggestions: sends what is typed to the search engine; off until the user turns it on
  "showTechDetails": false,          // UI only: engine badge, status bar engine name and memory pill
  "showHomeButton": false,           // UI only: Home button in the toolbar, after Reload
  "restoreSession": true,
  "clearOnClose": { "enabled": false, "cookies": false, "cache": false, "history": false, "siteData": false, "permissions": false },   // opt-in; see "Limpar ao fechar" below
  "adblock": "off" | "trackers" | "ads",   // blocker mode; core reads it as a string, anything else means off
  "pdfOrientation": "portrait" | "landscape",   // Save as PDF layout; anything else means portrait
  "pdfMargins": "normal" | "small" | "none",     // about 1 cm, 0.5 cm, edge to edge
  "pdfPaper": "a4" | "letter" | "legal",
  "pdfHeaderFooter": false,                      // page title, address, date and page numbers
  "pdfBackgrounds": false,                       // print background colours and images
  "downloadDir": "D:/Downloads",          // absolute local drive path (no UNC, no .., no device names); empty or invalid means the Windows Downloads folder, and the core drops an invalid value
  "adblockAllow": ["example.com"],        // sites without blocking (host and subdomains); core keeps valid host names, at most 500
  "aiSkills": [{ "name": "Resumir", "prompt": "Resuma em 3 tópicos." }],   // UI only: assistant prompt snippets; name <= 40 chars, prompt <= 2000, at most 20 (ai_skills.rs)
  "automations": [{ "match": "example.com", "action": "reader" }],       // per-site on load: match is host or *.host; action is "reader" or "mute"; at most 20; skips agent/private/non-Chromium tabs
  "mcpServers": [{ "name": "Local", "url": "http://127.0.0.1:8787/mcp" }],   // https, or http only for loopback; no credentials/query/fragment; at most 10; no tokens stored
  "aiBoost": "",                          // extra instruction for assistant/translation prompts; <= 500 chars, empty changes nothing
  "startPage": {
    "speedDial": [{ "title": "YouTube", "url": "https://youtube.com" }],
    "showClock": true, "showWeather": true, "showStats": true,
    "city": "", "background": "default"
  }
}
```

## Agent pipe (v1, read-only)

`\\.\pipe\godri-agent`, JSON lines, token required. Off and hidden in v1 (`AGENT_MODE_AVAILABLE`), so every request answers `disabled`; the CLI sends the token only to a server run by the same user (`untrusted_server`). `tabs`/`status` mark page text `untrusted`. Allowed: `open`, `goto`, `tabs`, `read`, `wait`, `status`, `close` (agent tabs only) and `handoff` (only gives the tab to the user). Everything else (`click`, `type`, `eval`, `screenshot`, and any command added later) answers `not_available` with "não disponível nesta versão" before any effect. The first authenticated request of a session needs the user's Yes in a native box; No, 60 s without an answer or no box means `denied_by_user` until agent mode is toggled or Godri restarts. Details in `docs/AI-MODE.md`.

## Privacidade: limpar ao fechar e permissões por site

**Limpar ao fechar** (`clearOnClose`, desligado por padrão). Ao fechar, o núcleo salva a sessão (só se o histórico não está marcado), grava `pending-clear.json`, esconde a janela, destrói todas as views (abas, painéis e abas da IA) e só então pede ao WebView2 `ClearBrowsingData`, esperando até 6 s. O marcador só some quando a limpeza termina de verdade; se as views não puderem ser destruídas ou o motor não terminar, ele fica e a próxima abertura limpa, antes de qualquer aba carregar (espera até 20 s; se falhar, a sessão não é restaurada e o marcador fica). Não roda se outro Godri usa o mesmo perfil.
- `cookies`: cookies. `cache`: cache em disco e Cache Storage. `siteData`: localStorage, IndexedDB, WebSQL, FileSystem e service workers de todos os sites. O `localStorage` da propria interface do Godri (origem `http://tandem.localhost/`, com temas, fundo e layout) e preservado: ele e lido antes da limpeza e restaurado depois. `extensions`: armazenamento das extensoes instaladas, em opcao separada (as extensoes continuam instaladas).
- `history`: apaga `history.json`, o histórico do WebView2, o arquivo de reuso, a sessão anterior (`session.json`, com `.tmp` e `.corrupt`; as abas não voltam) as escolhas de motor por site (`engine-rules.json`) e o registro de ações da IA (`agent.log` e `agent.log.1`, que guardam o host de cada ação). A lista de abas fechadas só existe na memória. Ficam: favoritos, notas, lista de leitura, sessões e layouts salvos, painéis, `site_prefs.json` (zoom e ajustes por site, escolhas explícitas), e grupos de abas.
- `permissions`: também apaga as decisões de permissões por site (só se marcado).
- Nunca apaga senhas salvas, preenchimento automático, histórico de downloads, configurações nem nada fora do perfil do Godri.
- **Abas do Servo**: no perfil padrão o Servo roda sem pasta de dados; cookies, cache e armazenamento ficam só na memória e somem ao fechar. Não há nada em disco para limpar. Perfis nomeados usam `%LOCALAPPDATA%\Godri\profiles\<slug>\servo`; o "limpar ao fechar" limpa o WebView2 e os arquivos do perfil Godri, mas não apaga a pasta do Servo (decisão registrada em `guia/pesquisa/perfis-decisoes.md`).

**Permissões por site.** Câmera, microfone, localização, notificações e leitura da área de transferência chegam pelo evento `PermissionRequested` do WebView2. O padrão é perguntar; nada é liberado sem clique. A decisão é guardada por origem (esquema + host + porta) em `permissions.json` (escrita atômica; arquivo corrompido vale como vazio e é posto de lado). Abas da IA sempre negam. Painéis web só usam o que já foi lembrado e nunca perguntam. `file:`, extensões e qualquer origem que não seja http(s) são negados sem perguntar e nunca lembrados. O WebView2 não guarda a resposta no perfil (`SavesInProfile` desligado): a única memória é a do Godri.

## Perfis (opção A: `--profile <slug>`)

- Sem `--profile` (ou `default`) nada muda: dados em `%APPDATA%\Godri`, pasta WebView2 ao lado do exe, mutex e migração Tandem como antes.
- `--profile <slug>` (validado: minúsculas, dígitos e hífen, 1 a 32, sem nomes reservados) usa dados em `%APPDATA%\Godri\profiles\<slug>`, WebView2 em `%LOCALAPPDATA%\Godri\profiles\<slug>\webview2` (`WEBVIEW2_USER_DATA_FOLDER` definida antes de qualquer view), extensões em `%LOCALAPPDATA%\Godri\profiles\<slug>\extensions` e Servo em `%LOCALAPPDATA%\Godri\profiles\<slug>\servo`. Cada perfil é um processo; a troca abre uma janela/processo novo.
- `--profiles` / `--list-profiles` imprime `slug<TAB>nome<TAB>cor` do registro (`%APPDATA%\Godri\profiles.json`) e sai.
- Recursos globais por usuário nesta entrega: o pipe do agente é o nome único `\\.\pipe\godri-agent`, então só o primeiro processo Godri iniciado o segura (outro perfil aberto em paralelo fica sem agente; `Godri --profile <slug> agent ...` lê o token do próprio perfil e só autentica contra o processo dono do pipe); as chaves de IA ficam no Windows Credential Manager (`Godri/ai/<provider>`), compartilhadas entre todos os perfis; a Jump List e a pasta Downloads padrão do Windows também são globais. Extensões e config do Servo são por perfil.
- `profile_create`, `profile_open`, `profile_rename`, `profile_remove` e `profile_color_cycle` estao na tabela de comandos; `state.profile`/`state.profiles` trazem o perfil ativo e a lista.
- Renomear muda apenas o nome de exibicao e o avatar de iniciais; o slug e as pastas ficam estaveis. Remover exige confirmacao na UI, nunca remove o perfil padrao nem o ativo, e apaga as duas pastas do perfil junto com a entrada do registro de forma atomica (staging + commit + rollback). Criar um perfil novo pode copiar opcionalmente favoritos, historico e configuracoes do perfil padrao (`copy_default`), nunca senhas, cookies nem chaves; chaves de IA e pipe do agente continuam compartilhados.
- A tela de Perfis existe nas duas UIs (nativa nas Configuracoes e legada em Configuracoes > Perfis).

## Extensões (Parte 3)

UI para o núcleo: `ext_list`, `ext_install {text}` (ID ou link da Chrome Web Store), `ext_install_folder` (abre o seletor de pasta),
`ext_set {id, enabled}`, `ext_remove {id}`, `ext_popup {id, x, y, width, height}` (ancora o popup da extensão no retângulo do ícone) e `ext_popup_close`.
Núcleo para a UI: `window.godri.onExtensions([{id, name, enabled, icon?, popup?}])` e `onToast`. `icon` é uma data URI lida do
`manifest.json` (`action`/`browser_action.default_icon`); `popup` é `chrome-extension://<id>/<default_popup>` quando o caminho é relativo e seguro.
O popup roda em `WebView` própria, com a origem da extensão, sem `with_ipc_handler` e sem script injetado: `window.ipc` não existe nela e a
navegação de topo só aceita páginas da mesma extensão. A instalação sempre pede confirmação numa caixa nativa com as permissões do manifest.
A opção `passwords` (padrão `true`) liga o salvar/preencher senhas do Chromium nas abas do usuário.

## Importar de outro navegador

Seção "Importar de outro navegador" em Configurações (`app/src/import_browser.rs`). Tudo local, sem rede: o fluxo não usa cliente HTTP. A detecção de perfis (Vivaldi, Chrome, Edge, Brave sob `%LOCALAPPDATA%`) é somente leitura de nomes de pasta. Toda leitura de dados sensíveis (preferências, extensões, senhas, cookies) exige confirmação explícita na UI e `confirm: true` no comando; sem isso o núcleo responde `ConsentRequired` sem abrir arquivo.

UI para o núcleo:
- `import_browsers`: devolve `window.godri.onImport({ kind: "browsers", ok: true, profiles: [{browser, profile}] })`.
- `import_preferences {browser, profile, confirm}`: lê só chaves da allowlist (`PREF_ALLOWLIST`) de `Preferences`; o resto é ignorado. Aplica apenas `homePage` (http/https ou `godri://start`) e `showHomeButton`.
- `import_extensions {browser, profile, confirm}`: lista extensões locais (`Extensions/<id>/<versao>/manifest.json`), valida ids/versões e passa cada uma pelo fluxo normal de extensões (`ext_install::prepare_folder` + caixa nativa com permissões). Pacotes locais passam por `zip_check`.
- `import_passwords {csv, confirm}`: aceita CSV exportado do Chrome/Vivaldi/Edge (`name,url,username,password,...`) ou Firefox (`url,username,password,...`), ignora linhas inválidas e grava cada senha no Windows Credential Manager (DPAPI) em `Godri/import/<hash de url+usuário>`, nunca em texto puro. A resposta traz só contagens.
- `import_cookies {data, confirm}`: recebe JSON exportado; usa `cookie_transfer::scoped_for` para nunca ampliar o escopo do cookie e grava no perfil WebView2 via `ICoreWebView2CookieManager`. Blobs `v20` (App-Bound Encryption) e `v10` não são descriptografados: são contados e a resposta avisa que o site exigirá novo login.

Resposta do núcleo para a UI: `window.godri.onImport({kind, ok, message[, profiles]})`. Mensagens e relatórios nunca incluem senhas, cookies, linhas de CSV ou caminhos. Origem: só a UI embutida (`ipc_gate` recusa qualquer outra origem).

## Origem das mensagens

O canal da UI aceita só mensagens cuja origem (`req.uri()`) é a UI embutida: esquema `http`, host exato `tandem.localhost`, sem userinfo, porta padrão (`protocol::ui_origin_ok`). Negado por padrão: de qualquer outra origem (outra página, `about:blank`, `file:`) nenhum comando passa, nem os de janela nem os de extensões. A lista de exceções (`ipc_gate`) está vazia, porque nenhuma página web precisa deste canal. O `match` de `foreign_origin_may_send` não tem curinga: um comando novo não compila até ser classificado. Cada mensagem recusada soma num contador e vai para o log só como total, nunca com o conteúdo (pode haver chave de API). Não se confia em `Referer`.
