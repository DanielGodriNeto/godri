//! Commands the UI sends (docs/IPC.md) and how the model applies them.


use serde::Deserialize;
use serde_json::Value;
use winit::window::ResizeDirection;

use crate::engine::Bounds;
use crate::library::{self, Dirty};
use crate::model::Model;
use crate::saved_sessions;
use crate::settings::{self, Settings};
use crate::tile_layouts;

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum UiCommand {
    Ready,
    Layout { x: f64, y: f64, width: f64, height: f64 },
    /// `tab`: the tab the text was typed in. Missing or not the active tab means the text is dropped.
    Navigate { text: String, tab: Option<u32> },
    NewTab { url: Option<String> },
    NewPrivateTab { url: Option<String> },
    Select { id: u32 },
    Close { id: u32 },
    ReopenClosed,
    MoveTab { id: u32, index: usize },
    Pin { id: u32, pinned: bool },
    SetGroup { id: u32, group: Option<String> },
    SetWorkspace { id: u32, workspace: String },
    Swap,
    /// The user's answer to the site permission prompt `id`.
    PermissionAnswer { id: u64, allow: bool, remember: Option<bool> },
    /// Forgets a remembered site permission (`kind` absent: all of the origin's).
    PermissionRevoke { origin: String, kind: Option<String> },
    PermissionRevokeAll,
    Back,
    Forward,
    Reload,
    Stop,
    Zoom { level: f64 },
    /// Page actions for the site of the active tab: whether it may load images, run scripts
    /// or never hibernate (absent leaves it as it is); `reset` forgets everything the site remembers.
    SitePref { images: Option<bool>, scripts: Option<bool>, never_hibernate: Option<bool>, reset: Option<bool> },
    /// Asks for the active tab's site info; the answer comes back with `onSiteInfo`. Silent.
    SiteInfo,
    /// Clears the active page's site data (cookies and storage) in its engine.
    SiteClearData,
    /// Find in page: `clear` drops the selection; `backwards` goes to the previous match.
    Find { text: String, backwards: Option<bool>, clear: Option<bool> },
    /// Reader view of the active tab: `on` true shows the article, false leaves; absent toggles.
    Reader { on: Option<bool> },
    /// Mutes or unmutes the sound of tab `id`.
    Mute { id: u32, muted: bool },
    Tile { ids: Vec<u32> },
    /// Keeps the tiles on screen as a named layout of the active workspace.
    TileSave { name: String },
    /// Brings saved layout `id` back (opens missing pages in its workspace).
    TileApply { id: u32 },
    TileDelete { id: u32 },
    /// Column shares (adding up to 1) and top-row share of the tiles on screen.
    TileResize { cols: Vec<f64>, row: f64 },
    /// Pins a site to the side panel (http or https only).
    WebpanelAdd { url: String, title: Option<String> },
    WebpanelRemove { id: u32 },
    /// Shows web panel `id` in the side panel.
    WebpanelOpen { id: u32 },
    WebpanelClose,
    /// Sets web panel `id`'s page zoom (1.0 = 100%).
    WebpanelZoom { id: u32, level: f64 },
    /// Turns web panel `id`'s phone layout on or off.
    WebpanelMobile { id: u32, mobile: bool },
    /// Where the UI put the web panel body; height 0 hides the view.
    Overlay {
        open: bool,
        /// Rects `[x, y, width, height]` of the popups over the page; they stay above a visible page.
        #[serde(default)]
        popups: Vec<[f64; 4]>,
    },
    PanelLayout { x: f64, y: f64, width: f64, height: f64 },
    Untile,
    /// Captures the active page: `area` hands the picture to the UI to crop, `copy` to put on
    /// the clipboard, otherwise it is saved; `full` takes the whole page, not just what shows.
    Capture { area: Option<bool>, full: Option<bool>, copy: Option<bool> },
    /// Opens the print dialog of the active page (Chromium tabs only).
    Print,
    /// Saves the active page as a PDF in Downloads, never over an existing file.
    SavePdf,
    /// Opens the system folder picker; the choice arrives later as `UserEvent::DownloadDirPicked`.
    PickDownloadsDir,
    /// The user chose line `index` of the waiting Servo page menu.
    PageMenuPick { index: usize },
    /// The UI closed the Servo page menu without a choice.
    PageMenuClose,
    /// Saves the PNG (base64) the UI cropped from an area capture.
    CaptureSave { png: String },
    /// Saves open tabs as a named session; `workspace` limits it to that workspace.
    SessionSave { name: String, workspace: Option<String> },
    /// Opens a saved session next to the open tabs.
    SessionOpen { id: u64 },
    SessionDelete { id: u64 },
    Hibernate { id: u32 },
    /// Unloads every background tab that is safe to unload (see `Tabs::free_memory`).
    FreeMemory,
    SettingsSet { settings: Value },
    BookmarkAdd { url: String, title: String, folder: Option<String> },
    BookmarkRemove { id: u64 },
    NoteSave {
        id: Option<u64>,
        text: String,
        url: Option<String>,
        /// Text selected on the page, when the note was made from a selection.
        #[serde(default)]
        quote: Option<String>,
    },
    NoteRemove { id: u64 },
    ReadingAdd { url: String, title: String },
    ReadingRemove { id: u64 },
    HistoryClear,
    HistoryRemove { id: u64 },
    /// Forgets every visit of one address.
    HistoryRemoveUrl { url: String },
    /// The user picked `url` from the address bar: counts for its frecency.
    OmniboxTyped { url: String },
    /// Asks for the address bar rows and inline completion of `text`; the answer goes back
    /// with `onOmnibox(seq, answer)` and no state push.
    OmniboxQuery { text: String, seq: u64, tab: Option<u32> },
    /// Asks the search engine for suggestions for `text` (only with `searchSuggest` on); the
    /// answer goes back with `onSuggest(seq, phrases)`, and nothing at all when off.
    SuggestQuery { text: String, seq: u64 },
    DownloadOpen { id: u32 },
    GroupRename { from: String, to: String },
    /// A question about tabs for the assistant panel. The answer comes back with
    /// `onAssistant(json)` carrying the same `req`. `confirm` lists agent or private tabs the
    /// user approved for this request.
    AssistantAsk { req: u64, mode: crate::assistant::Mode, ids: Vec<u32>, question: Option<String>, confirm: Option<Vec<u32>> },
    /// "Traduzir": the page text of tab `id` goes to the chosen AI model and comes back as
    /// `onTranslate(json)` with the same `req`. `lang` is a language tag such as `pt-BR`.
    /// `confirm` is the user's yes for an agent tab.
    Translate { req: u64, id: u32, lang: String, confirm: Option<bool> },
    /// The feed panel wants the subscriptions and items (`onFeeds`).
    FeedsGet,
    /// Subscribes to the feed at `url` and reads it once.
    FeedAdd { url: String },
    FeedRemove { id: u32 },
    /// Reads every subscribed feed now.
    FeedRefresh,
    /// Marks read: one item (`feed` and `key`), one feed (`feed`) or everything (neither).
    FeedRead { feed: Option<u32>, key: Option<String> },
    /// Asks the active page which feeds it announces (`onFeedCandidates`).
    FeedDetect,
    /// The human hands an agent tab back.
    AgentResume { id: u32 },
    /// "Parar IA": revoke the agent for this run.
    AgentStop,
    /// Chooses the AI model: `kind` is ollama, lmstudio, openai or anthropic; `base_url` empty
    /// means the provider's default; remote hosts need https.
    AiProviderSet { kind: String, base_url: Option<String>, model: String },
    /// Back to the default: no AI model.
    AiProviderClear,
    /// Saves the API key of `kind` in the Credential Manager. It is never sent back.
    AiKeySet { kind: String, key: String },
    AiKeyClear { kind: String },
    /// "Testar conexão": one short request to the chosen model with a 15 s limit. The result
    /// comes back with `onAiTest(json)`.
    AiTest,
    /// Asks for the per-user default-browser registration status; the answer comes back with
    /// `onDefaultBrowser(json)`.
    DefaultBrowserGet,
    /// Registers this executable as a candidate default browser (explicit user action only)
    /// and answers with `onDefaultBrowser(json)`.
    DefaultBrowserRegister,
    /// Opens the Windows default-apps settings page (explicit user action only).
    DefaultBrowserOpenSettings,
    /// Local natural-language command (PT/EN): deterministic parser, no model. The result
    /// comes back with `onNlCommand(json)`.
    NlCommand { text: String },
    /// Tests an MCP server (its `url` or the saved server at `index`) with only the JSON-RPC
    /// initialize handshake. Silent; the answer is `onMcpTest`.
    McpTest { url: Option<String>, index: Option<usize> },
    /// The global stealth switch for the research helper. Turning it on needs
    /// `accept_version`, the version of the notice text the user ticked the box for.
    ObscuraStealth { on: bool, accept_version: Option<u32> },
    /// Starts a read-only research task; the answer comes back with `onObscura(json)` carrying `req`.
    ObscuraRun { req: u64, task: String },
    /// Toggles Picture-in-Picture for a video of the active Chromium tab (`onPictureInPicture`).
    PictureInPicture,
    /// Installs the active site as a web app shortcut in the profile (`onPwa`).
    PwaInstall,
    /// Creates a named profile in the local registry (name optional; auto "Perfil N").
    /// `copy_default` copies only bookmarks, history and settings from the default profile.
    ProfileCreate {
        name: Option<String>,
        #[serde(default)]
        copy_default: bool,
    },
    /// Opens another profile in a new process/window; the current window stays open.
    ProfileOpen { slug: String },
    /// Renames a named profile (display name and avatar initials; slug stays stable).
    ProfileRename { slug: String, name: String },
    /// Removes a named profile and its folders (never the default or the active profile).
    ProfileRemove { slug: String },
    /// Cycles the color of the currently active named profile.
    ProfileColorCycle,
}

impl UiCommand {
    /// Parses a message from the UI; unknown or malformed commands give `None`.
    pub fn parse(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }

    /// Commands that change nothing the UI shows.
    pub fn is_silent(&self) -> bool {
        matches!(self, Self::Layout { .. } | Self::Overlay { .. } | Self::PanelLayout { .. } | Self::TileResize { .. } | Self::PageMenuClose | Self::AssistantAsk { .. } | Self::ObscuraRun { .. } | Self::Translate { .. } | Self::AiTest | Self::DefaultBrowserGet | Self::DefaultBrowserRegister | Self::DefaultBrowserOpenSettings | Self::McpTest { .. } | Self::FeedsGet | Self::FeedAdd { .. } | Self::FeedRemove { .. } | Self::FeedRefresh | Self::FeedRead { .. } | Self::FeedDetect | Self::SiteInfo)
    }

    /// Stable short name used in per-action metrics.
    pub fn metric_name(&self) -> &'static str {
        use UiCommand as C;
        match self {
            C::Navigate { .. } => "navigate",
            C::NewTab { .. } => "new_tab",
            C::NewPrivateTab { .. } => "new_private_tab",
            C::Select { .. } => "select",
            C::Close { .. } => "close",
            C::Reload => "reload",
            C::Back => "back",
            C::Forward => "forward",
            C::Stop => "stop",
            C::Swap => "swap",
            C::Zoom { .. } => "zoom",
            C::Hibernate { .. } => "hibernate",
            C::FreeMemory => "free_memory",
            C::SettingsSet { .. } => "settings_set",
            _ => "command",
        }
    }
}

/// Decides `Model::owns_active`: a missing id never matches, and neither does an id from another tab.
pub(crate) fn owns_tab(active: Option<u32>, tab: Option<u32>) -> bool {
    tab.is_some() && tab == active
}

impl Model {
    /// True when `tab` is the active tab. Text from the address bar carries the tab it was typed in, so
    /// text typed in a tab that is no longer active (a switch is still on its way) is dropped, never navigated.
    pub(crate) fn owns_active(&self, tab: Option<u32>) -> bool {
        owns_tab(self.tabs.active_id(), tab)
    }

    /// Applies one command. `now` is Unix seconds. Returns a toast, if any.
    pub fn dispatch(&mut self, cmd: UiCommand, now: i64) -> Option<String> {
        use UiCommand as C;
        match cmd {
            C::Ready => {}
            // Needs the event-loop proxy, so `Browser::on_model_command` takes it before this point.
            C::AssistantAsk { .. } | C::ObscuraRun { .. } | C::PictureInPicture | C::PwaInstall | C::SiteInfo => {}
            C::ObscuraStealth { on, accept_version } => return self.obscura_stealth(on, accept_version, now),
            C::Translate { .. } => {}
            // Needs the event-loop proxy, so `Browser::on_model_command` takes it first.
            C::AiTest | C::DefaultBrowserGet | C::DefaultBrowserRegister | C::DefaultBrowserOpenSettings => {}
            // Handled by `Browser::nl_command` before the model sees it.
            C::NlCommand { .. } => {}
            // Needs the event-loop proxy and a worker thread; taken by `Browser::mcp_test`.
            C::McpTest { .. } => {}
            // The feeds live in `Browser`, which takes these first.
            C::FeedsGet | C::FeedAdd { .. } | C::FeedRemove { .. } | C::FeedRefresh | C::FeedRead { .. } | C::FeedDetect => {}
            C::PermissionAnswer { id, allow, remember } => self.answer_permission(id, allow, remember.unwrap_or(false)),
            C::PermissionRevoke { origin, kind } => self.revoke_permission(&origin, kind.as_deref()),
            C::PermissionRevokeAll => {
                self.permissions.borrow_mut().revoke_all();
            }
            C::Layout { x, y, width, height } => {
                let bounds = Bounds { x, y, width: width.max(1.0), height: height.max(1.0) };
                self.tabs.set_layout(bounds);
            }
            C::SitePref { images, scripts, never_hibernate, reset } => return self.site_pref(images, scripts, never_hibernate, reset.unwrap_or(false)),
            C::SiteClearData => return self.clear_site_data(),
            C::NewPrivateTab { url } => return self.new_private_tab(url),
            C::Hibernate { id } => return self.hibernate(id),
            C::FreeMemory => return self.free_memory(),
            C::Mute { id, muted } => return self.mute(id, muted),
            C::Tile { ids } => return self.tabs.tile_tabs(&ids, &self.settings).err().map(String::from),
            C::TileResize { cols, row } => {
                self.tabs.tile_resize(&cols, row);
            }
            C::TileSave { name } => return self.save_tile_layout(&name),
            C::TileApply { id } => return self.apply_tile_layout(id),
            C::TileDelete { id } => {
                if self.tile_layouts.remove(id) {
                    tile_layouts::save(&self.tile_layouts);
                }
            }
            C::Untile => self.tabs.untile(),
            C::WebpanelAdd { url, title } => return self.add_webpanel(&url, title.as_deref().unwrap_or("")),
            C::WebpanelRemove { id } => self.remove_webpanel(id),
            C::WebpanelOpen { id } => return self.open_webpanel(id),
            C::WebpanelClose => self.tabs.close_panel(),
            C::WebpanelZoom { id, level } => self.zoom_webpanel(id, level),
            C::WebpanelMobile { id, mobile } => self.mobile_webpanel(id, mobile),
            C::Overlay { open, popups } => {
                self.tabs.set_overlay(open);
                self.tabs.set_popups(popups.into_iter().map(|[x, y, width, height]| Bounds { x, y, width, height }).collect());
            }
            C::PanelLayout { x, y, width, height } => self.tabs.set_panel_rect(Bounds { x, y, width, height }),
            C::Capture { area, full, copy } => return self.capture(full.unwrap_or(false), area.unwrap_or(false), copy.unwrap_or(false)),
            C::Print => return self.print(),
            C::SavePdf => return self.save_pdf(),
            C::PickDownloadsDir => return self.pick_downloads_dir(),
            C::PageMenuPick { index } => return self.page_menu_pick(index),
            C::PageMenuClose => {
                if let Some(host) = self.tabs.servo_host() {
                    host.menu_close();
                }
            }
            C::CaptureSave { png } => return Some(saved_capture_message(crate::capture::save_user_capture(&png))),
            C::SessionSave { name, workspace } => return self.save_named_session(&name, workspace.as_deref(), now),
            C::SessionOpen { id } => return self.open_named_session(id),
            C::SessionDelete { id } => {
                if self.sessions.remove(id) {
                    saved_sessions::save(&self.sessions);
                }
            }
            C::Reader { on } => return self.reader(on),
            C::Find { text, backwards, clear } => return self.find(&text, backwards.unwrap_or(false), clear.unwrap_or(false)),
            C::DownloadOpen { id } => self.open_download(id),
            C::AgentResume { id } => {
                self.tabs.agent_resume(id);
            }
            C::AgentStop => return self.stop_agent(),
            C::AiProviderSet { kind, base_url, model } => return self.ai_provider_set(&kind, base_url.as_deref().unwrap_or(""), &model),
            C::AiProviderClear => return self.ai_provider_clear(),
            C::AiKeySet { kind, mut key } => {
                let r = self.ai_key_set(&kind, &key);
                crate::secret_store::zero_string(&mut key);
                return r;
            }
            C::AiKeyClear { kind } => return self.ai_key_clear(&kind),
            C::ProfileCreate { name, copy_default } => return self.create_profile(name.as_deref(), copy_default),
            C::ProfileOpen { slug } => return self.open_profile(&slug),
            C::ProfileRename { slug, name } => return self.rename_profile(&slug, &name),
            C::ProfileRemove { slug } => return self.remove_profile(&slug),
            C::ProfileColorCycle => return self.cycle_profile_color(),
            C::Navigate { .. } | C::Swap | C::Back | C::Forward | C::Reload | C::Stop | C::Zoom { .. } => {
                self.page_command(cmd);
            }
            C::NewTab { .. }
            | C::Select { .. }
            | C::Close { .. }
            | C::ReopenClosed
            | C::MoveTab { .. }
            | C::Pin { .. }
            | C::SetGroup { .. }
            | C::SetWorkspace { .. }
            | C::GroupRename { .. } => self.tab_command(cmd),
            other => self.library_command(other, now),
        }
        None
    }

    fn save_tile_layout(&mut self, name: &str) -> Option<String> {
        let Some((workspace, urls, split)) = self.tabs.tile_snapshot() else {
            return Some("Coloque abas lado a lado antes de salvar o layout.".into());
        };
        match self.tile_layouts.save(name, &workspace, &urls, &split) {
            Ok(_) => {
                tile_layouts::save(&self.tile_layouts);
                Some(format!("Layout \"{}\" salvo no espaço {workspace}.", name.trim().chars().take(60).collect::<String>()))
            }
            Err(message) => Some(message.into()),
        }
    }

    fn apply_tile_layout(&mut self, id: u32) -> Option<String> {
        let saved = self.tile_layouts.get(id)?.clone();
        self.tabs.apply_tile(&saved.workspace, &saved.urls, &saved.split(), &self.settings).err().map(String::from)
    }

    fn ai_provider_set(&mut self, kind: &str, base_url: &str, model: &str) -> Option<String> {
        match crate::ai_service::with_provider(&self.settings, kind, base_url, model) {
            Ok(new) => {
                self.settings = new;
                settings::save(&self.settings);
                Some("Modelo de IA salvo.".into())
            }
            Err(error) => Some(ai_config_message(&error).into()),
        }
    }

    fn obscura_stealth(&mut self, on: bool, accept_version: Option<u32>, now: i64) -> Option<String> {
        let mut state = crate::obscura::consent::load();
        match state.set(on, accept_version, now) {
            Ok(()) => {
                crate::obscura::consent::save(&state);
                Some(if on { "Modo furtivo ligado para a pesquisa." } else { "Modo furtivo desligado." }.into())
            }
            Err(_) => Some("Aceite o aviso para ligar o modo furtivo.".into()),
        }
    }

    fn ai_provider_clear(&mut self) -> Option<String> {
        self.settings = crate::ai_service::without_provider(&self.settings);
        settings::save(&self.settings);
        Some("IA desligada.".into())
    }

    fn ai_key_set(&mut self, kind: &str, key: &str) -> Option<String> {
        let store = crate::secret_store::CredentialManager;
        let result = crate::ai_service::save_key(&store, kind, key);
        self.ai_key_hints = crate::ai_service::key_hints(&store);
        Some(match result {
            Ok(_) => "Chave salva no Gerenciador de Credenciais do Windows.",
            Err(crate::ai_service::KeyError::BadKey) => "Chave inválida.",
            Err(crate::ai_service::KeyError::BadKind) => "Provedor desconhecido.",
            Err(crate::ai_service::KeyError::Store) => "Não consegui salvar a chave.",
        }
        .into())
    }

    fn ai_key_clear(&mut self, kind: &str) -> Option<String> {
        let store = crate::secret_store::CredentialManager;
        let result = crate::ai_service::forget_key(&store, kind);
        self.ai_key_hints = crate::ai_service::key_hints(&store);
        result.err().map(|_| "Provedor desconhecido.".into())
    }

    fn stop_agent(&mut self) -> Option<String> {
        let gateway = self.agent.as_ref()?;
        gateway.revoke();
        Some("IA parada. Reinicie o Godri para liberar a IA de novo.".into())
    }

    fn refresh_profiles(&mut self) {
        self.profile = crate::profiles::current_profile();
        self.profiles = crate::profiles::all_profiles();
    }

    fn create_profile(&mut self, name: Option<&str>, copy_default: bool) -> Option<String> {
        match crate::profiles::create_next_profile_with_copy(name, copy_default) {
            Ok(profile) => {
                self.refresh_profiles();
                Some(format!("Perfil \"{}\" criado. Clique nele para abrir em uma nova janela.", profile.name))
            }
            Err(error) => Some(error.to_string()),
        }
    }

    fn open_profile(&mut self, slug: &str) -> Option<String> {
        if crate::profiles::is_active_profile(crate::profiles::active_slug().as_deref(), slug) {
            return Some("Este perfil ja esta aberto.".into());
        }
        match crate::profiles::open_profile_process(slug) {
            Ok(()) => Some("Perfil aberto em uma nova janela.".into()),
            Err(error) => Some(error),
        }
    }

    fn rename_profile(&mut self, slug: &str, name: &str) -> Option<String> {
        match crate::profiles::rename_profile(slug, name) {
            Ok(profile) => {
                self.refresh_profiles();
                Some(format!("Perfil renomeado para \"{}\".", profile.name))
            }
            Err(error) => Some(error.to_string()),
        }
    }

    fn remove_profile(&mut self, slug: &str) -> Option<String> {
        match crate::profiles::remove_profile(slug) {
            Ok(profile) => {
                self.refresh_profiles();
                Some(format!("Perfil \"{}\" removido.", profile.name))
            }
            Err(error) => Some(error.to_string()),
        }
    }

    fn cycle_profile_color(&mut self) -> Option<String> {
        match crate::profiles::cycle_active_color() {
            Ok(profile) => {
                self.refresh_profiles();
                Some(format!("Cor do perfil {} atualizada.", profile.name))
            }
            Err(error) => Some(error.to_string()),
        }
    }

    fn find(&mut self, text: &str, backwards: bool, clear: bool) -> Option<String> {
        if self.tabs.find(text, backwards, clear) || clear {
            return None;
        }
        Some("Localizar na página precisa de uma aba com página aberta (não vale para páginas internas nem abas hibernadas).".into())
    }

    fn reader(&mut self, on: Option<bool>) -> Option<String> {
        let want = on.unwrap_or(!self.tabs.reader_active());
        if !want {
            self.tabs.close_reader();
            return None;
        }
        if self.tabs.reader_active() || self.tabs.start_reader() {
            return None;
        }
        Some("O modo leitura precisa de uma aba com uma página aberta (não vale para páginas internas nem abas hibernadas).".into())
    }

    fn save_named_session(&mut self, name: &str, workspace: Option<&str>, now: i64) -> Option<String> {
        let part = saved_sessions::scoped(&self.tabs.session(), workspace);
        if !self.sessions.save(name, &part, now) {
            return Some("Não foi possível salvar: dê um nome e abra ao menos uma aba (limite de 50 sessões).".into());
        }
        saved_sessions::save(&self.sessions);
        Some(format!("Sessão \"{}\" salva.", name.trim().chars().take(60).collect::<String>()))
    }

    fn open_named_session(&mut self, id: u64) -> Option<String> {
        let session = self.sessions.get(id)?.clone();
        self.tabs.append_session(&session, &self.settings);
        None
    }

    fn capture(&mut self, full: bool, area: bool, copy: bool) -> Option<String> {
        let delivery = crate::capture::Delivery::from_flags(area && !full, copy);
        if self.tabs.capture_active(full, delivery) {
            return None;
        }
        Some("Não foi possível capturar esta aba. A página inteira só funciona no Chromium.".into())
    }

    fn print(&mut self) -> Option<String> {
        (!self.tabs.print_active()).then(|| UNPRINTABLE.into())
    }

    /// Runs the chosen line of the Servo page menu: Servo's own actions inside Servo, opening a
    /// page or copying here. The lines come from the core, so the UI can only pick by number.
    fn page_menu_pick(&mut self, index: usize) -> Option<String> {
        use crate::servo_menu::Do;
        let (webview, what) = self.tabs.servo_host()?.menu_pick(index)?;
        match what {
            Do::Open(placement, goal) => {
                self.tabs.open_from_servo(webview, &goal, placement, &self.settings);
                None
            }
            Do::Copy(text) => (!crate::clipboard::set_text(&text)).then(|| "Não foi possível copiar.".to_string()),
            Do::Note(text) => {
                let url = self.tabs.url_of_servo(webview)?;
                if self.library.save_note(None, "", Some(url), Some(text), crate::unix_now()) {
                    crate::library::save(&self.library, Dirty::Notes);
                }
                Some("Trecho salvo em Notas".into())
            }
            Do::Native(_) => None,
        }
    }

    fn save_pdf(&mut self) -> Option<String> {
        let dir = self.downloads.borrow().dir(std::path::Path::new(""));
        match self.tabs.save_pdf_active(&dir, self.settings.pdf_options()) {
            Ok(()) => None,
            Err(crate::print::Refusal::Engine) => Some(UNPRINTABLE.into()),
            Err(crate::print::Refusal::Folder) => Some("Não foi possível criar o PDF na pasta Downloads.".into()),
        }
    }

    /// Opens the folder picker. The UI never sends a path: only the dialog can choose one.
    fn pick_downloads_dir(&mut self) -> Option<String> {
        let proxy = self.proxy.clone();
        let opened = crate::folder_picker::pick(move |chosen| {
            if let Some(path) = chosen {
                let _ = proxy.send_event(crate::UserEvent::DownloadDirPicked(path));
            }
        });
        (!opened).then(|| "O seletor de pasta já está aberto.".to_string())
    }

    /// Uses the folder the dialog returned, after checking it again as text and on disk.
    pub fn use_picked_downloads_dir(&mut self, path: &std::path::Path) -> String {
        let text = path.to_string_lossy();
        let Ok(dir) = crate::download_dir::resolve(&text) else {
            return "Pasta inválida: use uma pasta local deste computador.".to_string();
        };
        self.settings.set_download_dir(Some(&dir.to_string_lossy()));
        self.sync_download_dir();
        settings::save(&self.settings);
        format!("Downloads agora vão para {}", dir.display())
    }

    fn add_webpanel(&mut self, url: &str, title: &str) -> Option<String> {
        match self.webpanels.add(url, title) {
            Ok(id) => {
                crate::webpanels::save(&self.webpanels);
                self.open_webpanel(id)
            }
            Err(message) => Some(message.into()),
        }
    }

    fn remove_webpanel(&mut self, id: u32) {
        self.tabs.drop_panel(id);
        if self.webpanels.remove(id) {
            crate::webpanels::save(&self.webpanels);
        }
    }

    fn zoom_webpanel(&mut self, id: u32, level: f64) {
        if let Some(kept) = self.webpanels.set_zoom(id, level) {
            crate::webpanels::save(&self.webpanels);
            self.tabs.set_panel_zoom(id, kept);
        }
    }

    fn mobile_webpanel(&mut self, id: u32, mobile: bool) {
        if self.webpanels.set_mobile(id, mobile) {
            crate::webpanels::save(&self.webpanels);
            self.tabs.set_panel_mobile(id, mobile);
        }
    }

    fn open_webpanel(&mut self, id: u32) -> Option<String> {
        let panel = self.webpanels.get(id)?;
        let (url, zoom, mobile) = (panel.url.clone(), panel.zoom, panel.mobile);
        if self.tabs.open_panel(id, &url, zoom, mobile) {
            return None;
        }
        Some("Não foi possível abrir o painel web.".into())
    }

    fn mute(&mut self, id: u32, muted: bool) -> Option<String> {
        if self.tabs.set_muted(id, muted) {
            return None;
        }
        Some("Só abas Chromium abertas podem ser silenciadas.".into())
    }

    /// Opens a private tab, or refuses it when the legacy UI is active. A refusal opens nothing.
    fn new_private_tab(&mut self, url: Option<String>) -> Option<String> {
        let target = url.as_deref().unwrap_or(crate::tabs::START_PAGE);
        if self.tabs.open_private(target, &self.settings) {
            return None;
        }
        Some(PRIVATE_REFUSED.into())
    }

    fn hibernate(&mut self, id: u32) -> Option<String> {
        if self.tabs.is_active(id) {
            return Some("A aba ativa não pode ser hibernada.".into());
        }
        self.tabs.hibernate(id);
        None
    }

    fn free_memory(&mut self) -> Option<String> {
        let downloading = self.downloads.borrow().any_running();
        let count = self.tabs.free_memory(downloading);
        match (downloading, count) {
            (true, _) => Some("Há um download em andamento; nenhuma aba foi hibernada.".into()),
            (_, 0) => Some("Nenhuma aba pode ser hibernada agora.".into()),
            _ => None,
        }
    }

    fn page_command(&mut self, cmd: UiCommand) {
        use UiCommand as C;
        match cmd {
            C::Navigate { text, tab } => {
                if self.owns_active(tab) {
                    self.tabs.navigate(&text, &self.settings);
                }
            }
            C::Swap => self.tabs.swap_engine(),
            C::Back => self.tabs.with_active(|e| e.back()),
            C::Forward => self.tabs.with_active(|e| e.forward()),
            C::Reload => self.tabs.with_active(|e| e.reload()),
            C::Stop => self.tabs.with_active(|e| e.stop()),
            C::Zoom { level } => {
                let page = self.tabs.set_zoom(level);
                self.remember_zoom(page);
            }
            _ => {}
        }
    }

    fn tab_command(&mut self, cmd: UiCommand) {
        use UiCommand as C;
        let settings = &self.settings;
        match cmd {
            C::NewTab { url } => self.tabs.open(url.as_deref().unwrap_or(crate::tabs::START_PAGE), settings),
            C::Select { id } => self.tabs.select(id, settings),
            C::Close { id } => self.tabs.close(id, settings),
            C::ReopenClosed => self.tabs.reopen_closed(settings),
            C::MoveTab { id, index } => self.tabs.reorder(id, index),
            C::Pin { id, pinned } => self.tabs.set_pinned(id, pinned),
            C::SetGroup { id, group } => self.tabs.set_group(id, group),
            C::SetWorkspace { id, workspace } => self.tabs.set_workspace(id, &workspace),
            C::GroupRename { from, to } => self.tabs.rename_group(&from, &to),
            _ => {}
        }
    }

    fn answer_permission(&mut self, id: u64, allow: bool, remember: bool) {
        let answer = crate::permissions::Answer { allow, remember };
        let done = self.permissions.borrow_mut().answer(id, answer);
        if let Some((decision, resolve)) = done {
            resolve(decision);
        }
    }

    fn revoke_permission(&mut self, origin: &str, kind: Option<&str>) {
        let kind = match kind {
            None => None,
            Some(raw) => match crate::permissions::Kind::parse(raw) {
                Some(kind) => Some(kind),
                // An unknown kind must never widen into "all of the origin's".
                None => return,
            },
        };
        self.permissions.borrow_mut().revoke(origin, kind);
    }

    fn library_command(&mut self, cmd: UiCommand, now: i64) {
        use crate::history_log::Op;
        use UiCommand as C;
        let persists = self.tabs.active_persists();
        let lib = &mut self.library;
        let mut history_op = None;
        let mut history_clear = false;
        let dirty = match cmd {
            C::SettingsSet { settings } => return self.set_settings(settings),
            C::BookmarkAdd { url, title, folder } => {
                lib.add_bookmark(&url, &title, folder.as_deref()).then_some(Dirty::Bookmarks)
            }
            C::BookmarkRemove { id } => lib.remove_bookmark(id).then_some(Dirty::Bookmarks),
            C::NoteSave { id, text, url, quote } => lib.save_note(id, &text, url, quote, now).then_some(Dirty::Notes),
            C::NoteRemove { id } => lib.remove_note(id).then_some(Dirty::Notes),
            C::ReadingAdd { url, title } => lib.add_reading(&url, &title, now).then_some(Dirty::Reading),
            C::ReadingRemove { id } => lib.remove_reading(id).then_some(Dirty::Reading),
            C::HistoryClear => {
                self.tabs.clear_reuse();
                crate::obscura::audit::erase();
                crate::embed_index::erase();
                history_clear = lib.clear_history();
                None
            }
            C::HistoryRemove { id } => {
                if let Some(url) = lib.history_url(id) {
                    self.tabs.forget_reuse(url);
                }
                let changed = lib.remove_history(id);
                if changed {
                    crate::embed_index::save(&lib.semantic);
                    history_op = Some(Op::Remove { id });
                }
                None
            }
            C::HistoryRemoveUrl { url } => {
                self.tabs.forget_reuse(&url);
                let changed = lib.remove_history_url(&url);
                if changed {
                    crate::embed_index::save(&lib.semantic);
                    history_op = Some(Op::RemoveUrl { url: url.clone() });
                }
                None
            }
            C::OmniboxTyped { url } => {
                history_op = typed_dirty(persists, lib, &url);
                None
            }
            _ => None,
        };
        if history_clear {
            self.clear_history_log();
        }
        if let Some(op) = history_op {
            self.log_history(op);
        }
        if let Some(dirty) = dirty {
            library::save(&self.library, dirty);
        }
    }

    fn set_settings(&mut self, value: Value) {
        let Some(new) = Settings::from_value(value) else { return };
        self.settings = new;
        self.sync_download_dir();
        settings::save(&self.settings);
        self.tabs.set_gestures(self.settings.gestures());
        self.tabs.set_rocker(self.settings.rocker());
        self.tabs.set_passwords(self.settings.passwords());
        self.tabs.set_https_only(self.settings.https_only());
        self.sites.borrow_mut().set_default_zoom(self.settings.default_zoom());
        self.sync_blocker();
        if let Some(agent) = &self.agent {
            agent.set_enabled(self.settings.agent_mode());
        }
    }

    /// Opens the folder that holds a download, with the file selected.
    fn open_download(&self, id: u32) {
        let downloads = self.downloads.borrow();
        let Some(file) = downloads.file_of(id) else { return };
        crate::downloads::reveal(file);
    }
}

/// Counts an address picked from the address bar, unless the active tab is private or an
/// agent's: what was typed there must not reach the history file.
fn typed_dirty(active_persists: bool, lib: &mut library::Library, url: &str) -> Option<crate::history_log::Op> {
    if !active_persists || !lib.bump_typed(url) {
        return None;
    }
    let typed_count = lib.history.iter().find(|h| h.url == url).map_or(0, |h| h.typed_count);
    Some(crate::history_log::Op::Typed { url: url.into(), typed_count })
}

/// The toast after a capture was saved (or not); shows the file name only.
/// Commands for the native window itself (docs/IPC.md, "Janela"). The model never sees them.
#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum WindowCommand {
    WindowDrag,
    WindowResize { direction: String },
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
}

impl WindowCommand {
    pub fn parse(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }
}

/// The toast for a refused AI provider choice. Fixed text: nothing the user typed is echoed.
fn ai_config_message(error: &crate::ai_provider::ConfigError) -> &'static str {
    use crate::ai_provider::ConfigError as E;
    match error {
        E::BadKind => "Provedor de IA desconhecido.",
        E::BadUrl => "Endereço inválido: use https (http só para o seu computador).",
        E::BadModel => "Nome de modelo inválido.",
    }
}

/// Maps the UI's compass name ("n", "se", ...) to the edge the window resizes from.
pub fn resize_direction(name: &str) -> Option<ResizeDirection> {
    Some(match name {
        "n" => ResizeDirection::North,
        "s" => ResizeDirection::South,
        "e" => ResizeDirection::East,
        "w" => ResizeDirection::West,
        "ne" => ResizeDirection::NorthEast,
        "nw" => ResizeDirection::NorthWest,
        "se" => ResizeDirection::SouthEast,
        "sw" => ResizeDirection::SouthWest,
        _ => return None,
    })
}

/// Shown when a private tab is requested while the legacy UI (no private tabs) is active.
pub const PRIVATE_REFUSED: &str = "Aba privada só na interface nova. Troque em Configurações.";

const UNPRINTABLE: &str = "Imprimir só funciona em abas Chromium abertas. Troque o motor da aba.";

pub fn saved_capture_message(result: Result<std::path::PathBuf, &'static str>) -> String {
    match result {
        Ok(path) => {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            format!("Captura salva em Imagens\\Godri: {name}")
        }
        Err(_) => "Não foi possível salvar a captura.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_in_a_private_or_agent_tab_leaves_the_history_alone() {
        let mut lib = library::Library::default();
        lib.record_visit("https://a.com/", "A", 1);
        assert!(typed_dirty(false, &mut lib, "https://a.com/").is_none());
        assert_eq!(lib.history[0].typed_count, 0);
        assert!(typed_dirty(true, &mut lib, "https://a.com/").is_some());
        assert_eq!(lib.history[0].typed_count, 1);
    }

    #[test]
    fn capture_toast_names_only_the_file() {
        let ok = saved_capture_message(Ok(std::path::PathBuf::from("C:/p/Godri a.png")));
        assert_eq!(ok, "Captura salva em Imagens\\Godri: Godri a.png");
        assert!(saved_capture_message(Err("write_failed")).starts_with("Não foi possível"));
    }

    #[test]
    fn parses_window_commands() {
        assert!(matches!(WindowCommand::parse(r#"{"cmd":"window_drag"}"#), Some(WindowCommand::WindowDrag)));
        assert!(matches!(WindowCommand::parse(r#"{"cmd":"window_minimize"}"#), Some(WindowCommand::WindowMinimize)));
        assert!(matches!(WindowCommand::parse(r#"{"cmd":"window_toggle_maximize"}"#), Some(WindowCommand::WindowToggleMaximize)));
        assert!(matches!(WindowCommand::parse(r#"{"cmd":"window_close"}"#), Some(WindowCommand::WindowClose)));
        assert!(matches!(
            WindowCommand::parse(r#"{"cmd":"window_resize","direction":"se"}"#),
            Some(WindowCommand::WindowResize { .. })
        ));
        assert!(WindowCommand::parse(r#"{"cmd":"window_resize"}"#).is_none());
        assert!(WindowCommand::parse(r#"{"cmd":"new_tab"}"#).is_none());
        assert!(UiCommand::parse(r#"{"cmd":"window_close"}"#).is_none());
    }

    #[test]
    fn resize_directions_cover_the_compass_and_reject_the_rest() {
        for name in ["n", "s", "e", "w", "ne", "nw", "se", "sw"] {
            assert!(resize_direction(name).is_some(), "{name}");
        }
        assert!(matches!(resize_direction("se"), Some(ResizeDirection::SouthEast)));
        assert!(resize_direction("up").is_none());
        assert!(resize_direction("").is_none());
    }

    fn parse(body: &str) -> Option<UiCommand> {
        UiCommand::parse(body)
    }

    #[test]
    fn parses_documented_commands() {
        assert!(matches!(parse(r#"{"cmd":"permission_answer","id":4,"allow":true}"#), Some(UiCommand::PermissionAnswer { id: 4, allow: true, remember: None })));
        assert!(matches!(parse(r#"{"cmd":"permission_revoke","origin":"https://a.com"}"#), Some(UiCommand::PermissionRevoke { kind: None, .. })));
        assert!(matches!(parse(r#"{"cmd":"permission_revoke_all"}"#), Some(UiCommand::PermissionRevokeAll)));
        assert!(matches!(parse(r#"{"cmd":"ready"}"#), Some(UiCommand::Ready)));
        assert!(matches!(
            parse(r#"{"cmd":"layout","x":1,"y":2,"width":300.5,"height":200}"#),
            Some(UiCommand::Layout { .. })
        ));
        assert!(matches!(parse(r#"{"cmd":"new_tab"}"#), Some(UiCommand::NewTab { url: None })));
        assert!(matches!(parse(r#"{"cmd":"new_private_tab"}"#), Some(UiCommand::NewPrivateTab { url: None })));
        assert!(matches!(
            parse(r#"{"cmd":"set_group","id":3,"group":null}"#),
            Some(UiCommand::SetGroup { id: 3, group: None })
        ));
        assert!(matches!(
            parse(r#"{"cmd":"note_save","text":"hi"}"#),
            Some(UiCommand::NoteSave { id: None, quote: None, .. })
        ));
        assert!(matches!(
            parse(r#"{"cmd":"note_save","text":"","url":"https://a.com","quote":"trecho"}"#),
            Some(UiCommand::NoteSave { quote: Some(ref q), .. }) if q == "trecho"
        ));
        assert!(matches!(parse(r#"{"cmd":"group_rename","from":"a","to":"b"}"#), Some(UiCommand::GroupRename { .. })));
        assert!(matches!(parse(r#"{"cmd":"agent_resume","id":4}"#), Some(UiCommand::AgentResume { id: 4 })));
        assert!(matches!(parse(r#"{"cmd":"agent_stop"}"#), Some(UiCommand::AgentStop)));
        assert!(matches!(parse(r#"{"cmd":"capture"}"#), Some(UiCommand::Capture { area: None, full: None, copy: None })));
        assert!(matches!(parse(r#"{"cmd":"capture","area":true}"#), Some(UiCommand::Capture { area: Some(true), full: None, copy: None })));
        assert!(matches!(parse(r#"{"cmd":"capture","full":true,"copy":true}"#), Some(UiCommand::Capture { area: None, full: Some(true), copy: Some(true) })));
        assert!(matches!(parse(r#"{"cmd":"site_pref","images":false}"#), Some(UiCommand::SitePref { images: Some(false), scripts: None, never_hibernate: None, reset: None })));
        assert!(matches!(parse(r#"{"cmd":"site_pref","never_hibernate":true}"#), Some(UiCommand::SitePref { never_hibernate: Some(true), .. })));
        assert!(matches!(parse(r#"{"cmd":"site_pref","reset":true}"#), Some(UiCommand::SitePref { reset: Some(true), .. })));
        assert!(parse(r#"{"cmd":"site_pref","images":"no"}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"print"}"#), Some(UiCommand::Print)));
        assert!(matches!(parse(r#"{"cmd":"save_pdf"}"#), Some(UiCommand::SavePdf)));
        assert!(matches!(parse(r#"{"cmd":"pick_downloads_dir"}"#), Some(UiCommand::PickDownloadsDir)));
        assert!(matches!(parse(r#"{"cmd":"page_menu_pick","index":3}"#), Some(UiCommand::PageMenuPick { index: 3 })));
        assert!(parse(r#"{"cmd":"page_menu_pick"}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"page_menu_close"}"#), Some(UiCommand::PageMenuClose)));
        assert!(UiCommand::PageMenuClose.is_silent());
        let ask = parse(r#"{"cmd":"assistant_ask","req":4,"mode":"ask","ids":[1,2],"question":"o que?","confirm":[2]}"#);
        assert!(matches!(&ask, Some(UiCommand::AssistantAsk { req: 4, mode: crate::assistant::Mode::Ask, ids, confirm: Some(c), .. }) if ids == &[1, 2] && c == &[2]));
        assert!(ask.is_some_and(|c| c.is_silent()));
        assert!(matches!(parse(r#"{"cmd":"obscura_stealth","on":true,"accept_version":1}"#), Some(UiCommand::ObscuraStealth { on: true, accept_version: Some(1) })));
        assert!(matches!(parse(r#"{"cmd":"obscura_stealth","on":false}"#), Some(UiCommand::ObscuraStealth { on: false, accept_version: None })));
        let run = parse(r#"{"cmd":"obscura_run","req":3,"task":"achar x"}"#);
        assert!(matches!(&run, Some(UiCommand::ObscuraRun { req: 3, task }) if task == "achar x"));
        assert!(run.is_some_and(|c| c.is_silent()));
        assert!(parse(r#"{"cmd":"assistant_ask","req":1,"mode":"chat","ids":[]}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"translate","req":3,"id":5,"lang":"pt-BR"}"#), Some(UiCommand::Translate { req: 3, id: 5, confirm: None, .. })));
        assert!(parse(r#"{"cmd":"translate","req":3,"lang":"pt"}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"feed_add","url":"https://a.com/feed"}"#), Some(UiCommand::FeedAdd { .. })));
        assert!(matches!(parse(r#"{"cmd":"feed_read","feed":2,"key":"k"}"#), Some(UiCommand::FeedRead { feed: Some(2), .. })));
        assert!(matches!(parse(r#"{"cmd":"feed_read"}"#), Some(UiCommand::FeedRead { feed: None, key: None })));
        assert!(parse(r#"{"cmd":"feed_remove"}"#).is_none());
        assert!(UiCommand::FeedsGet.is_silent() && UiCommand::FeedDetect.is_silent());
        assert!(parse(r#"{"cmd":"page_menu_pick","index":-1}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"capture_save","png":"AAAA"}"#), Some(UiCommand::CaptureSave { .. })));
        assert!(parse(r#"{"cmd":"capture_save"}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"reader"}"#), Some(UiCommand::Reader { on: None })));
        assert!(matches!(parse(r#"{"cmd":"reader","on":false}"#), Some(UiCommand::Reader { on: Some(false) })));
        assert!(matches!(parse(r#"{"cmd":"mute","id":2,"muted":true}"#), Some(UiCommand::Mute { id: 2, muted: true })));
        assert!(matches!(parse(r#"{"cmd":"tile","ids":[3,1]}"#), Some(UiCommand::Tile { ids }) if ids == [3, 1]));
        assert!(matches!(parse(r#"{"cmd":"untile"}"#), Some(UiCommand::Untile)));
        assert!(matches!(parse(r#"{"cmd":"tile_save","name":"Estudo"}"#), Some(UiCommand::TileSave { .. })));
        assert!(matches!(parse(r#"{"cmd":"tile_apply","id":2}"#), Some(UiCommand::TileApply { id: 2 })));
        assert!(matches!(parse(r#"{"cmd":"tile_delete","id":2}"#), Some(UiCommand::TileDelete { id: 2 })));
        assert!(parse(r#"{"cmd":"tile_save"}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"tile_resize","cols":[0.4,0.6],"row":0.5}"#), Some(UiCommand::TileResize { cols, .. }) if cols.len() == 2));
        assert!(parse(r#"{"cmd":"tile_resize","cols":[0.4,0.6],"row":0.5}"#).unwrap().is_silent());
        assert!(parse(r#"{"cmd":"tile_resize","cols":[0.4,0.6]}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"profile_create","name":"X","copy_default":true}"#), Some(UiCommand::ProfileCreate { name: Some(_), copy_default: true })));
        assert!(matches!(parse(r#"{"cmd":"profile_rename","slug":"x","name":"Y"}"#), Some(UiCommand::ProfileRename { .. })));
        assert!(matches!(parse(r#"{"cmd":"profile_remove","slug":"x"}"#), Some(UiCommand::ProfileRemove { .. })));
        assert!(parse(r#"{"cmd":"profile_rename","slug":"x"}"#).is_none());
        assert!(parse(r#"{"cmd":"profile_remove"}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"webpanel_add","url":"https://a.com"}"#), Some(UiCommand::WebpanelAdd { title: None, .. })));
        assert!(matches!(parse(r#"{"cmd":"webpanel_open","id":2}"#), Some(UiCommand::WebpanelOpen { id: 2 })));
        assert!(matches!(parse(r#"{"cmd":"webpanel_close"}"#), Some(UiCommand::WebpanelClose)));
        assert!(matches!(parse(r#"{"cmd":"webpanel_zoom","id":2,"level":1.25}"#), Some(UiCommand::WebpanelZoom { id: 2, .. })));
        assert!(matches!(parse(r#"{"cmd":"webpanel_mobile","id":2,"mobile":true}"#), Some(UiCommand::WebpanelMobile { id: 2, mobile: true })));
        assert!(parse(r#"{"cmd":"webpanel_zoom","id":2}"#).is_none());
        assert!(parse(r#"{"cmd":"panel_layout","x":1,"y":2,"width":3,"height":0}"#).unwrap().is_silent());
        assert!(parse(r#"{"cmd":"mute","id":2}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"session_save","name":"a"}"#), Some(UiCommand::SessionSave { workspace: None, .. })));
        assert!(matches!(parse(r#"{"cmd":"session_save","name":"a","workspace":"Geral"}"#), Some(UiCommand::SessionSave { workspace: Some(_), .. })));
        assert!(matches!(parse(r#"{"cmd":"session_open","id":3}"#), Some(UiCommand::SessionOpen { id: 3 })));
        assert!(matches!(parse(r#"{"cmd":"session_delete","id":3}"#), Some(UiCommand::SessionDelete { id: 3 })));
        assert!(parse(r#"{"cmd":"session_save"}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"find","text":"a"}"#), Some(UiCommand::Find { backwards: None, clear: None, .. })));
        assert!(matches!(parse(r#"{"cmd":"find","text":"","clear":true}"#), Some(UiCommand::Find { clear: Some(true), .. })));
    }

    #[test]
    fn ai_commands_parse_and_need_their_fields() {
        assert!(matches!(parse(r#"{"cmd":"nl_command","text":"nova aba"}"#), Some(UiCommand::NlCommand { ref text }) if text == "nova aba"));
        assert!(parse(r#"{"cmd":"nl_command"}"#).is_none());
        assert!(matches!(parse(r#"{"cmd":"mcp_test","url":"https://a.example.com/mcp"}"#), Some(UiCommand::McpTest { url: Some(_), index: None })));
        assert!(matches!(parse(r#"{"cmd":"mcp_test","index":2}"#), Some(UiCommand::McpTest { url: None, index: Some(2) })));
        assert!(matches!(parse(r#"{"cmd":"ai_provider_set","kind":"ollama","model":"llama3"}"#), Some(UiCommand::AiProviderSet { base_url: None, .. })));
        assert!(matches!(parse(r#"{"cmd":"ai_provider_set","kind":"openai","base_url":"https://a.example.com","model":"m"}"#), Some(UiCommand::AiProviderSet { base_url: Some(_), .. })));
        assert!(matches!(parse(r#"{"cmd":"ai_provider_clear"}"#), Some(UiCommand::AiProviderClear)));
        assert!(matches!(parse(r#"{"cmd":"ai_key_set","kind":"openai","key":"k"}"#), Some(UiCommand::AiKeySet { .. })));
        assert!(matches!(parse(r#"{"cmd":"ai_key_clear","kind":"openai"}"#), Some(UiCommand::AiKeyClear { .. })));
        assert!(matches!(parse(r#"{"cmd":"ai_test"}"#), Some(UiCommand::AiTest)));
        assert!(matches!(parse(r#"{"cmd":"picture_in_picture"}"#), Some(UiCommand::PictureInPicture)));
        assert!(matches!(parse(r#"{"cmd":"pwa_install"}"#), Some(UiCommand::PwaInstall)));
        assert!(parse(r#"{"cmd":"picture_in_picture","extra":1}"#).is_some());
        assert!(parse(r#"{"cmd":"pwa_install","url":"https://evil.test"}"#).is_some(), "extra fields are ignored");
        assert!(UiCommand::AiTest.is_silent());
        assert!(matches!(parse(r#"{"cmd":"default_browser_get"}"#), Some(UiCommand::DefaultBrowserGet)));
        assert!(matches!(parse(r#"{"cmd":"default_browser_register"}"#), Some(UiCommand::DefaultBrowserRegister)));
        assert!(matches!(parse(r#"{"cmd":"default_browser_open_settings"}"#), Some(UiCommand::DefaultBrowserOpenSettings)));
        assert!(UiCommand::DefaultBrowserGet.is_silent() && UiCommand::DefaultBrowserRegister.is_silent() && UiCommand::DefaultBrowserOpenSettings.is_silent());
        assert!(parse(r#"{"cmd":"ai_key_set","kind":"openai"}"#).is_none());
        assert!(parse(r#"{"cmd":"ai_provider_set","kind":"openai"}"#).is_none());
    }

    #[test]
    fn site_info_and_clear_commands_parse_and_are_silent_as_needed() {
        assert!(matches!(parse(r#"{"cmd":"site_info"}"#), Some(UiCommand::SiteInfo)));
        assert!(parse(r#"{"cmd":"site_info"}"#).unwrap().is_silent());
        assert!(matches!(parse(r#"{"cmd":"site_clear_data"}"#), Some(UiCommand::SiteClearData)));
        assert!(!parse(r#"{"cmd":"site_clear_data"}"#).unwrap().is_silent());
    }

    #[test]
    fn refusal_toasts_never_echo_what_the_user_typed() {
        use crate::ai_provider::ConfigError;
        for error in [ConfigError::BadKind, ConfigError::BadUrl, ConfigError::BadModel] {
            assert!(!ai_config_message(&error).contains("sk-"));
        }
    }

    #[test]
    fn ignores_unknown_or_broken_commands() {
        assert!(parse(r#"{"cmd":"format_disk"}"#).is_none());
        assert!(parse("not json").is_none());
        assert!(parse(r#"{"cmd":"select"}"#).is_none());
    }

    #[test]
    fn only_layout_is_silent() {
        assert!(parse(r#"{"cmd":"layout","x":0,"y":0,"width":1,"height":1}"#).unwrap().is_silent());
        assert!(!parse(r#"{"cmd":"ready"}"#).unwrap().is_silent());
    }

    #[test]
    fn overlay_command_parses_and_is_silent() {
        let cmd = parse(r#"{"cmd":"overlay","open":true}"#).unwrap();
        assert!(matches!(cmd, UiCommand::Overlay { open: true, .. }));
        assert!(cmd.is_silent());
        assert!(parse(r#"{"cmd":"overlay"}"#).is_none());
    }

    #[test]
    fn overlay_command_carries_popup_rects() {
        let cmd = parse(r#"{"cmd":"overlay","open":false,"popups":[[1,2,30,40]]}"#).unwrap();
        let UiCommand::Overlay { popups, .. } = cmd else { panic!("not an overlay") };
        assert_eq!(popups, vec![[1.0, 2.0, 30.0, 40.0]]);
    }
}

#[cfg(test)]
mod owns_tab_tests {
    use super::*;

    #[test]
    fn text_needs_the_active_tab() {
        assert!(!owns_tab(Some(4), None), "a missing id is dropped");
        assert!(!owns_tab(Some(4), Some(3)), "an old tab id is dropped");
        assert!(!owns_tab(None, Some(3)), "no active tab drops it too");
        assert!(owns_tab(Some(4), Some(4)), "the active tab id is kept");
    }

    #[test]
    fn navigate_without_a_tab_parses_as_none() {
        let tab = |body: &str| match UiCommand::parse(body) {
            Some(UiCommand::Navigate { tab, .. }) => tab,
            _ => panic!("not a navigate"),
        };
        assert_eq!(tab(r#"{"cmd":"navigate","text":"x"}"#), None);
        assert_eq!(tab(r#"{"cmd":"navigate","text":"x","tab":7}"#), Some(7));
    }

    /// Private tabs are refused in the legacy UI. Removing any guard makes one of these fail.
    #[test]
    fn legacy_ui_refuses_private_tabs_at_the_single_birth_point() {
        let tabs = include_str!("tabs.rs");
        assert!(tabs.contains("if !private_tab_allowed(self.legacy_ui, private) {"), "open_with lost its guard");
        assert!(tabs.contains("!(legacy_ui && private)"), "private_tab_allowed lost its rule");
        let main = include_str!("main.rs");
        assert!(main.contains("tabs.set_legacy_ui(legacy_ui);"), "main.rs lost the legacy flag");
        assert!(main.contains("let legacy_ui = ui.is_some();"), "main.rs lost the legacy flag source");
        let commands = include_str!("commands.rs");
        assert!(commands.contains("C::NewPrivateTab { url } => return self.new_private_tab(url),"));
        assert!(commands.contains("if self.tabs.open_private(target, &self.settings) {"));
        assert_eq!(PRIVATE_REFUSED, "Aba privada só na interface nova. Troque em Configurações.");
    }
}
