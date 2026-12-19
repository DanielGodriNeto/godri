//! What the UI may see and change about the AI model choice (bring your own model). The
//! provider (kind, address, model) is plain settings. The API key goes in through
//! `save_key` once and is never returned: the UI reads `keyHints` ("••••1234") only.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use crate::ai_chat::{self, AiError, ChatRequest, Message, Role, Transport, WinHttpQuick};
use crate::ai_provider::{self, ConfigError, Kind, ProviderConfig};
use crate::secret_store::{CredentialManager, Secret, SecretStore};
use crate::settings::Settings;

/// Wait per network phase in the connection test.
const TEST_TIMEOUT_MS: i32 = 15_000;
/// The test asks for a few tokens only.
const TEST_MAX_TOKENS: u32 = 8;

const KINDS: [Kind; 4] = [Kind::Ollama, Kind::LmStudio, Kind::OpenAi, Kind::Anthropic];

#[derive(Debug, PartialEq, Eq)]
pub enum KeyError {
    BadKind,
    /// Empty, too long, or not printable ASCII.
    BadKey,
    Store,
}

/// The AI choice as the UI shows it (`state.ai`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiView {
    /// A valid provider is chosen (false is the default: AI off).
    pub configured: bool,
    /// A provider is chosen and, if it needs a key, one is saved.
    pub ready: bool,
    pub kind: Option<&'static str>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub needs_key: bool,
    /// Masked key per provider kind that has one saved.
    pub key_hints: BTreeMap<&'static str, String>,
}

/// The masked keys of every provider that has one.
pub fn key_hints(store: &dyn SecretStore) -> BTreeMap<&'static str, String> {
    KINDS.iter().filter_map(|k| store.get(k.id()).map(|s| (k.id(), s.hint()))).collect()
}

pub fn view(settings: &Settings, hints: &BTreeMap<&'static str, String>) -> AiView {
    let config = settings.ai_provider();
    let text = |name: &str| settings.value().get("aiProvider").and_then(|b| b.get(name)).and_then(Value::as_str).map(str::to_string);
    let kind = config.as_ref().map(|c| c.kind);
    let needs_key = kind.is_some_and(Kind::needs_key);
    AiView {
        configured: config.is_some(),
        ready: kind.is_some_and(|k| !k.needs_key() || hints.contains_key(k.id())),
        kind: kind.map(Kind::id),
        base_url: config.as_ref().and(text("baseUrl")),
        model: config.map(|c| c.model),
        needs_key,
        key_hints: hints.clone(),
    }
}

/// `settings` with the provider replaced by the validated choice; nothing changes on error.
pub fn with_provider(settings: &Settings, kind: &str, base_url: &str, model: &str) -> Result<Settings, ConfigError> {
    let config = ai_provider::validate(kind, base_url, model)?;
    let mut value = settings.value().clone();
    value["aiProvider"] = ai_provider::to_settings_block(&config, base_url);
    Settings::from_value(value).ok_or(ConfigError::BadKind)
}

/// `settings` without a provider (back to the default: AI off).
pub fn without_provider(settings: &Settings) -> Settings {
    let mut value = settings.value().clone();
    if let Some(map) = value.as_object_mut() {
        map.remove("aiProvider");
    }
    Settings::from_value(value).unwrap_or_default()
}

/// Saves the key for provider `kind`; returns its mask.
pub fn save_key(store: &dyn SecretStore, kind: &str, key: &str) -> Result<String, KeyError> {
    let kind = Kind::parse(kind).ok_or(KeyError::BadKind)?;
    let secret = Secret::new(key).ok_or(KeyError::BadKey)?;
    store.set(kind.id(), &secret).map_err(|_| KeyError::Store)?;
    Ok(secret.hint())
}

pub fn forget_key(store: &dyn SecretStore, kind: &str) -> Result<(), KeyError> {
    let kind = Kind::parse(kind).ok_or(KeyError::BadKind)?;
    store.delete(kind.id());
    Ok(())
}

/// How the connection test ended.
#[derive(Debug, PartialEq, Eq)]
pub enum TestOutcome {
    Working,
    Failed(AiError),
}

/// The short request the test sends: the answer text is dropped, only success counts.
fn test_request() -> ChatRequest {
    ChatRequest { messages: vec![Message { role: Role::User, content: "Responda apenas: ok".into() }], max_tokens: TEST_MAX_TOKENS }
}

/// Asks the chosen provider for one short answer. `None` means no provider is chosen: nothing is sent.
pub fn run_test(config: Option<&ProviderConfig>, store: &dyn SecretStore, transport: &dyn Transport) -> TestOutcome {
    let Some(config) = config else { return TestOutcome::Failed(AiError::NoProvider) };
    match ai_chat::complete_with(config, store, transport, &test_request()) {
        Ok(_) => TestOutcome::Working,
        Err(error) => TestOutcome::Failed(error),
    }
}

/// `run_test` against the real Credential Manager and network with the 15 s limit. Blocking.
pub fn run_test_live(config: Option<&ProviderConfig>) -> TestOutcome {
    run_test(config, &CredentialManager, &WinHttpQuick(TEST_TIMEOUT_MS))
}

/// Embeds one history visit when semantic search is on and a provider is configured.
/// `None` means nothing was sent (feature off, no provider, private/agent/Authorization page,
/// or a URL that may not leave the machine). The outgoing text is only the clean title and
/// the host: no URL path, query, fragment or credentials.
pub fn embed_visit(
    settings: &Settings,
    url: &str,
    title: &str,
    ctx: crate::embed_index::PageContext,
    store: &dyn SecretStore,
    transport: &dyn Transport,
) -> Option<Result<(String, Vec<f32>), AiError>> {
    if !settings.semantic_history() {
        return None;
    }
    let text = crate::embed_index::embedding_text(url, title, ctx)?;
    let config = settings.ai_provider()?;
    let result = ai_chat::embed_with(&config, store, transport, std::slice::from_ref(&text)).map(|mut vectors| {
        let vector = vectors.drain(..).next().unwrap_or_default();
        (text, vector)
    });
    Some(result)
}

/// The JSON for `onAiTest`: a status and a fixed sentence, never text from the provider.
pub fn test_json(outcome: &TestOutcome) -> String {
    match outcome {
        TestOutcome::Working => serde_json::json!({ "status": "ok", "message": "Conexão funcionando: o modelo respondeu." }),
        TestOutcome::Failed(error) => {
            let message = error.user_message();
            serde_json::json!({ "status": "error", "message": message.text, "action": message.action.map(|a| a.id()) })
        }
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret_store::MemoryStore;
    use serde_json::json;

    const KEY: &str = "sk-test-0123456789abcdef";

    fn empty() -> Settings {
        Settings::from_value(json!({ "theme": "dark" })).unwrap()
    }

    #[test]
    fn default_view_is_off_and_ready_is_false() {
        let view = view(&empty(), &BTreeMap::new());
        assert_eq!((view.configured, view.ready, view.kind), (false, false, None));
    }

    #[test]
    fn a_saved_key_never_reaches_the_view_or_the_settings() {
        let store = MemoryStore::default();
        let hint = save_key(&store, "openai", KEY).unwrap();
        assert_eq!(hint, "••••cdef");
        let settings = with_provider(&empty(), "openai", "https://api.example.com", "gpt-x").unwrap();
        let shown = serde_json::to_string(&view(&settings, &key_hints(&store))).unwrap();
        assert!(shown.contains("••••cdef") && !shown.contains(KEY) && !shown.contains("0123456789"));
        assert!(!settings.value().to_string().contains("0123456789"));
        assert!(!format!("{:?}", store.get("openai")).contains("0123456789"));
    }

    #[test]
    fn ready_needs_a_key_only_for_remote_providers() {
        let store = MemoryStore::default();
        let remote = with_provider(&empty(), "openai", "https://api.example.com", "m").unwrap();
        assert!(!view(&remote, &key_hints(&store)).ready);
        save_key(&store, "openai", KEY).unwrap();
        assert!(view(&remote, &key_hints(&store)).ready);
        let local = with_provider(&empty(), "ollama", "", "llama3").unwrap();
        assert!(view(&local, &BTreeMap::new()).ready);
    }

    #[test]
    fn bad_providers_change_nothing() {
        assert!(with_provider(&empty(), "openai", "http://api.example.com", "m").is_err());
        assert!(with_provider(&empty(), "openai", "https://api.example.com", "bad model").is_err());
        assert!(with_provider(&empty(), "nope", "", "m").is_err());
    }

    #[test]
    fn bad_keys_and_kinds_are_refused_and_the_store_stays_empty() {
        let store = MemoryStore::default();
        assert_eq!(save_key(&store, "nope", KEY), Err(KeyError::BadKind));
        assert_eq!(save_key(&store, "openai", "sk-abc\r\nX-Evil: 1"), Err(KeyError::BadKey));
        assert_eq!(save_key(&store, "openai", "  "), Err(KeyError::BadKey));
        assert!(key_hints(&store).is_empty());
    }

    #[test]
    fn forgetting_a_key_removes_it() {
        let store = MemoryStore::default();
        save_key(&store, "anthropic", KEY).unwrap();
        forget_key(&store, "anthropic").unwrap();
        assert!(key_hints(&store).is_empty());
        assert_eq!(forget_key(&store, "nope"), Err(KeyError::BadKind));
    }

    struct Fake {
        status: u32,
        body: &'static str,
        seen: std::cell::RefCell<Vec<(Vec<(String, String)>, Vec<u8>)>>,
    }

    impl Fake {
        fn new(status: u32, body: &'static str) -> Self {
            Self { status, body, seen: Default::default() }
        }
    }

    impl Transport for Fake {
        fn post(&self, _: &ProviderConfig, wire: &crate::ai_chat::WireRequest) -> Result<crate::ai_http::Response, crate::ai_http::HttpError> {
            self.seen.borrow_mut().push((wire.headers.clone(), wire.body.clone()));
            Ok(crate::ai_http::Response { status: self.status, body: self.body.as_bytes().to_vec() })
        }
    }

    fn remote() -> ProviderConfig {
        ai_provider::validate("openai", "https://api.example.com", "gpt-x").unwrap()
    }

    #[test]
    fn a_working_provider_passes_the_test_with_one_short_request() {
        let store = MemoryStore::default();
        save_key(&store, "openai", KEY).unwrap();
        let fake = Fake::new(200, r#"{"choices":[{"message":{"content":"ok"}}]}"#);
        assert_eq!(run_test(Some(&remote()), &store, &fake), TestOutcome::Working);
        let seen = fake.seen.borrow();
        assert_eq!(seen.len(), 1);
        let body: Value = serde_json::from_slice(&seen[0].1).unwrap();
        assert_eq!(body["max_tokens"], TEST_MAX_TOKENS);
        assert!(test_json(&TestOutcome::Working).contains("\"ok\""));
    }

    #[test]
    fn a_refused_key_gives_the_friendly_message_and_never_the_body() {
        let store = MemoryStore::default();
        save_key(&store, "openai", KEY).unwrap();
        let fake = Fake::new(401, r#"{"error":"Incorrect API key sk-test-0123456789abcdef"}"#);
        let outcome = run_test(Some(&remote()), &store, &fake);
        assert_eq!(outcome, TestOutcome::Failed(AiError::Status(401)));
        let json = test_json(&outcome);
        assert!(json.contains("recusou a chave") && json.contains("open_settings"), "{json}");
        assert!(!json.contains("Incorrect") && !json.contains("0123456789") && !json.contains("401"), "{json}");
    }

    #[test]
    fn no_provider_or_no_key_sends_nothing() {
        let fake = Fake::new(200, "{}");
        assert_eq!(run_test(None, &MemoryStore::default(), &fake), TestOutcome::Failed(AiError::NoProvider));
        assert_eq!(run_test(Some(&remote()), &MemoryStore::default(), &fake), TestOutcome::Failed(AiError::MissingKey));
        assert!(fake.seen.borrow().is_empty());
    }

    #[test]
    fn a_reply_with_no_text_is_a_failed_test() {
        let store = MemoryStore::default();
        save_key(&store, "openai", KEY).unwrap();
        let fake = Fake::new(200, r#"{"choices":[]}"#);
        assert_eq!(run_test(Some(&remote()), &store, &fake), TestOutcome::Failed(AiError::BadResponse));
    }

    #[test]
    fn removing_the_provider_goes_back_to_off() {
        let on = with_provider(&empty(), "ollama", "", "llama3").unwrap();
        let off = without_provider(&on);
        assert!(off.ai_provider().is_none());
        assert_eq!(off.value()["theme"], "dark");
    }

    struct EmbedFake {
        seen: std::cell::RefCell<Vec<crate::ai_chat::WireRequest>>,
    }

    impl Transport for EmbedFake {
        fn post(&self, _: &ProviderConfig, wire: &crate::ai_chat::WireRequest) -> Result<crate::ai_http::Response, crate::ai_http::HttpError> {
            self.seen.borrow_mut().push(crate::ai_chat::WireRequest { path: wire.path.clone(), headers: wire.headers.clone(), body: wire.body.clone() });
            Ok(crate::ai_http::Response { status: 200, body: br#"{"embeddings":[[0.25,0.5]]}"#.to_vec() })
        }
    }

    fn semantic_settings(on: bool) -> Settings {
        Settings::from_value(json!({
            "semanticHistory": on,
            "aiProvider": { "kind": "ollama", "model": "nomic-embed-text" }
        }))
        .unwrap()
    }

    #[test]
    fn semantic_search_off_sends_nothing() {
        let fake = EmbedFake { seen: Default::default() };
        let result = embed_visit(&semantic_settings(false), "https://cpu.example/cache", "Cache de CPU", Default::default(), &MemoryStore::default(), &fake);
        assert!(result.is_none());
        assert!(fake.seen.borrow().is_empty(), "off is the default and must not contact the provider");
        let no_provider = Settings::from_value(json!({ "semanticHistory": true })).unwrap();
        assert!(embed_visit(&no_provider, "https://cpu.example/cache", "Cache de CPU", Default::default(), &MemoryStore::default(), &fake).is_none());
        assert!(fake.seen.borrow().is_empty(), "no provider means nothing leaves the machine");
    }

    #[test]
    fn semantic_a_url_with_query_or_path_never_leaves_the_machine() {
        let fake = EmbedFake { seen: Default::default() };
        let url = "https://news.example/search?q=segredo&token=abc123";
        let got = embed_visit(&semantic_settings(true), url, "Artigo sobre cache de CPU", Default::default(), &MemoryStore::default(), &fake).unwrap().unwrap();
        assert_eq!(got.0, "Artigo sobre cache de CPU\nnews.example");
        assert_eq!(got.1, vec![0.25, 0.5]);
        let seen = fake.seen.borrow();
        assert_eq!(seen.len(), 1);
        let body = String::from_utf8_lossy(&seen[0].body);
        assert!(body.contains("Artigo sobre cache de CPU") && body.contains("news.example"), "{body}");
        for forbidden in ["segredo", "abc123", "token", "search", "q=", "https://", "news.example/search"] {
            assert!(!body.contains(forbidden), "must not send {forbidden}: {body}");
        }
    }

    #[test]
    fn semantic_private_agent_and_authorization_pages_are_not_indexed() {
        let fake = EmbedFake { seen: Default::default() };
        let settings = semantic_settings(true);
        let url = "https://secret.example/page";
        for ctx in [
            crate::embed_index::PageContext { private: true, ..Default::default() },
            crate::embed_index::PageContext { agent: true, ..Default::default() },
            crate::embed_index::PageContext { authorization: true, ..Default::default() },
        ] {
            let result = embed_visit(&settings, url, "Segredo", ctx, &MemoryStore::default(), &fake);
            assert!(result.is_none(), "{ctx:?}");
        }
        assert!(embed_visit(&settings, "https://user:pw@secret.example/", "Segredo", Default::default(), &MemoryStore::default(), &fake).is_none());
        assert!(fake.seen.borrow().is_empty(), "nothing was sent");
    }
}
