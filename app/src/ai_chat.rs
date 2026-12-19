//! The single door to a language model: `complete()`. Everything else in the app (assistant
//! panel, summaries, tab organiser) builds a `ChatRequest` and calls it from a worker thread.
//! It picks the protocol from the chosen provider, reads the key from the Credential Manager
//! at the moment of the call and nowhere else, and never logs prompts or answers: `Message`
//! hides its text in `Debug` and `AiError` carries no text from the wire.

use serde_json::{json, Value};

use crate::ai_http::{self, HttpError, Response};
use crate::ai_provider::{Kind, Protocol, ProviderConfig};
use crate::secret_store::{CredentialManager, Secret, SecretStore};

const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const ANTHROPIC_VERSION: &str = "2023-06-01";
/// Most output tokens a caller may ask for.
pub const MAX_TOKENS_CAP: u32 = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
}

impl Role {
    fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Message({:?}, <{} bytes hidden>)", self.role, self.content.len())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatRequest {
    pub messages: Vec<Message>,
    pub max_tokens: u32,
}

/// Why a call failed. No variant holds text from the request or the response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiError {
    /// No provider is chosen (the default).
    NoProvider,
    /// The provider needs an API key and none is saved.
    MissingKey,
    /// A key is saved but the address is plain HTTP: the key would travel in clear. Use HTTPS or
    /// remove the key.
    KeyNeedsHttps,
    /// Plain HTTP to a name that does not resolve only to this computer; nothing was sent.
    NotLocal,
    /// The request has no user message or no model-visible content.
    EmptyRequest,
    Network,
    /// The provider answered with this HTTP status (401 usually means a wrong key).
    Status(u32),
    /// The answer was not in the expected shape.
    BadResponse,
    /// The answer passed the size cap and was dropped.
    TooBig,
}

/// What the user can do about an error, beyond reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserAction {
    /// Show the AI section of the settings page.
    OpenSettings,
}

impl UserAction {
    /// Name the UI switches on.
    pub fn id(self) -> &'static str {
        match self {
            Self::OpenSettings => "open_settings",
        }
    }
}

/// An error as the user reads it: a short sentence in Portuguese and, when it helps, an action.
/// The text is a fixed string, so nothing from the provider's answer or the key can reach it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserMessage {
    pub text: &'static str,
    pub action: Option<UserAction>,
}

impl AiError {
    /// The sentence the UI shows for this error (table in `docs/AI-PROVIDER.md`).
    pub fn user_message(&self) -> UserMessage {
        let (text, action) = match self {
            Self::NoProvider => ("Nenhum modelo de IA está configurado. Escolha um nas configurações.", Some(UserAction::OpenSettings)),
            Self::MissingKey => ("Falta a chave de API deste provedor. Cole a chave nas configurações.", Some(UserAction::OpenSettings)),
            Self::KeyNeedsHttps => ("Há uma chave salva, mas o endereço usa HTTP e a chave iria sem proteção. Use HTTPS ou remova a chave nas configurações.", Some(UserAction::OpenSettings)),
            Self::NotLocal => ("O endereço usa HTTP, que só vale para este computador. Use HTTPS nas configurações.", Some(UserAction::OpenSettings)),
            Self::EmptyRequest => ("O pedido veio vazio. Escreva algo e tente de novo.", None),
            Self::Network => ("Não consegui falar com o provedor, ou ele demorou demais. Confira a conexão e o endereço e tente de novo.", None),
            Self::BadResponse => ("A resposta do provedor veio fora do formato esperado. Confira se o endereço e o modelo são desse provedor.", Some(UserAction::OpenSettings)),
            Self::TooBig => ("A resposta passou do tamanho permitido e foi descartada. Peça algo mais curto.", None),
            Self::Status(code) => return status_message(*code),
        };
        UserMessage { text, action }
    }
}

fn status_message(code: u32) -> UserMessage {
    let (text, action) = match code {
        400 => ("O provedor recusou o pedido por ser inválido. Tente outro modelo ou um texto menor.", None),
        401 | 403 => ("O provedor recusou a chave. Confira a chave nas configurações.", Some(UserAction::OpenSettings)),
        404 => ("O provedor não achou o modelo ou o endereço. Confira os dois nas configurações.", Some(UserAction::OpenSettings)),
        408 => ("O provedor demorou demais para responder. Tente de novo.", None),
        429 => ("O limite de uso ou a cota do provedor acabou. Espere um pouco ou confira o seu plano.", None),
        500..=599 => ("O provedor está com problema agora. Tente de novo mais tarde.", None),
        _ => ("O provedor devolveu um erro inesperado. Tente de novo.", None),
    };
    UserMessage { text, action }
}

/// What the transport needs to send; the host comes from the provider.
#[derive(Debug, PartialEq, Eq)]
pub struct WireRequest {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Drop for WireRequest {
    fn drop(&mut self) {
        for (k, v) in &mut self.headers {
            crate::secret_store::zero_string(k);
            crate::secret_store::zero_string(v);
        }
    }
}

/// How a request reaches the provider. The real one is WinHTTP; tests use a local server.
pub trait Transport {
    fn post(&self, config: &ProviderConfig, wire: &WireRequest) -> Result<Response, HttpError>;
}

pub struct WinHttp;

impl Transport for WinHttp {
    fn post(&self, config: &ProviderConfig, wire: &WireRequest) -> Result<Response, HttpError> {
        ai_http::post(&config.endpoint, &wire.path, &wire.headers, &wire.body, MAX_RESPONSE_BYTES, ai_http::TIMEOUT_MS)
    }
}

/// WinHTTP with a shorter wait per phase, for quick checks such as the connection test.
pub struct WinHttpQuick(pub i32);

impl Transport for WinHttpQuick {
    fn post(&self, config: &ProviderConfig, wire: &WireRequest) -> Result<Response, HttpError> {
        ai_http::post(&config.endpoint, &wire.path, &wire.headers, &wire.body, MAX_RESPONSE_BYTES, self.0)
    }
}

fn api_path(base_path: &str, tail: &str) -> String {
    let base = if base_path.ends_with("/v1") { base_path.to_string() } else { format!("{base_path}/v1") };
    format!("{base}/{tail}")
}

fn message_json(m: &Message) -> Value {
    json!({ "role": m.role.id(), "content": m.content })
}

fn openai_body(config: &ProviderConfig, req: &ChatRequest) -> Value {
    let messages: Vec<Value> = req.messages.iter().map(message_json).collect();
    json!({ "model": config.model, "messages": messages, "max_tokens": req.max_tokens, "stream": false })
}

fn anthropic_body(config: &ProviderConfig, req: &ChatRequest) -> Value {
    let system: Vec<&str> = req.messages.iter().filter(|m| m.role == Role::System).map(|m| m.content.as_str()).collect();
    let chat: Vec<Value> = req.messages.iter().filter(|m| m.role != Role::System).map(message_json).collect();
    let mut body = json!({ "model": config.model, "messages": chat, "max_tokens": req.max_tokens, "stream": false });
    if !system.is_empty() {
        body["system"] = Value::String(system.join("\n\n"));
    }
    body
}

/// The key that may go out with this request. A key is never attached to a request that is not
/// HTTPS: over plain HTTP (loopback only) a saved key is an error, so it is never sent in clear
/// and never silently dropped. Over HTTPS a provider that needs a key must have one.
fn key_for<'a>(config: &ProviderConfig, key: Option<&'a Secret>) -> Result<Option<&'a Secret>, AiError> {
    match (config.endpoint.https, key) {
        (false, Some(_)) => Err(AiError::KeyNeedsHttps),
        (false, None) => Ok(None),
        (true, None) if config.kind.needs_key() => Err(AiError::MissingKey),
        (true, key) => Ok(key),
    }
}

/// Builds the HTTP request for `config`. Pure: no network, no key lookup.
pub fn build_request(config: &ProviderConfig, key: Option<&Secret>, req: &ChatRequest) -> Result<WireRequest, AiError> {
    if !req.messages.iter().any(|m| m.role == Role::User && !m.content.trim().is_empty()) {
        return Err(AiError::EmptyRequest);
    }
    let key = key_for(config, key)?;
    let req = ChatRequest { messages: req.messages.clone(), max_tokens: req.max_tokens.clamp(1, MAX_TOKENS_CAP) };
    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    let (tail, body) = match config.kind.protocol() {
        Protocol::OpenAi => {
            if let Some(key) = key {
                headers.push(("Authorization".into(), format!("Bearer {}", key.expose())));
            }
            ("chat/completions", openai_body(config, &req))
        }
        Protocol::Anthropic => {
            headers.push(("anthropic-version".into(), ANTHROPIC_VERSION.into()));
            if let Some(key) = key {
                headers.push(("x-api-key".into(), key.expose().to_string()));
            }
            ("messages", anthropic_body(config, &req))
        }
    };
    let body = serde_json::to_vec(&body).map_err(|_| AiError::BadResponse)?;
    Ok(WireRequest { path: api_path(&config.endpoint.base_path, tail), headers, body })
}

fn openai_text(value: &Value) -> Option<String> {
    Some(value.get("choices")?.get(0)?.get("message")?.get("content")?.as_str()?.to_string())
}

fn anthropic_text(value: &Value) -> Option<String> {
    let blocks = value.get("content")?.as_array()?;
    let parts: Vec<&str> = blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|b| b.get("text")?.as_str()).collect();
    (!parts.is_empty()).then(|| parts.concat())
}

/// The model's text from a provider answer.
pub fn parse_response(kind: Kind, response: &Response) -> Result<String, AiError> {
    if !(200..300).contains(&response.status) {
        return Err(AiError::Status(response.status));
    }
    let value: Value = serde_json::from_slice(&response.body).map_err(|_| AiError::BadResponse)?;
    let text = match kind.protocol() {
        Protocol::OpenAi => openai_text(&value),
        Protocol::Anthropic => anthropic_text(&value),
    };
    text.filter(|t| !t.trim().is_empty()).ok_or(AiError::BadResponse)
}

/// `complete` with its two edges injected (key store and transport), for tests.
pub fn complete_with(config: &ProviderConfig, store: &dyn SecretStore, transport: &dyn Transport, req: &ChatRequest) -> Result<String, AiError> {
    // Local kinds never use a key, so none is read for them.
    let key = if config.kind.needs_key() { store.get(config.kind.id()) } else { None };
    let wire = build_request(config, key.as_ref(), req)?;
    let response = transport.post(config, &wire).map_err(|e| match e {
        HttpError::NotLoopback => AiError::NotLocal,
        HttpError::TooBig => AiError::TooBig,
        HttpError::Network => AiError::Network,
    })?;
    parse_response(config.kind, &response)
}

/// Sends `req` to the provider the user chose and returns the model's text. Blocking: call it
/// from a worker thread, never the UI loop. `config` comes from `ai_provider::from_settings`.
pub fn complete(config: &ProviderConfig, req: &ChatRequest) -> Result<String, AiError> {
    complete_with(config, &CredentialManager, &WinHttp, req)
}

/// Builds the embeddings request for `config`. Pure: no network, no key lookup.
/// Anthropic has no embeddings endpoint, so it is refused before any network.
pub fn build_embed_request(config: &ProviderConfig, key: Option<&Secret>, texts: &[String]) -> Result<WireRequest, AiError> {
    if config.kind == Kind::Anthropic {
        return Err(AiError::BadResponse);
    }
    let key = key_for(config, key)?;
    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    let body = json!({ "model": config.model, "input": texts });
    let path = if config.kind == Kind::Ollama {
        let base = &config.endpoint.base_path;
        if base.ends_with("/v1") { format!("{base}/embeddings") } else { format!("{base}/api/embed") }
    } else {
        if let Some(key) = key {
            headers.push(("Authorization".into(), format!("Bearer {}", key.expose())));
        }
        api_path(&config.endpoint.base_path, "embeddings")
    };
    let body = serde_json::to_vec(&body).map_err(|_| AiError::BadResponse)?;
    Ok(WireRequest { path, headers, body })
}

fn embedding_floats(value: &Value) -> Option<Vec<f32>> {
    let list = value.as_array()?;
    if list.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let number = item.as_f64()?;
        if !number.is_finite() {
            return None;
        }
        out.push(number as f32);
    }
    Some(out)
}

/// Parses the provider's embeddings answer into one vector per input text.
pub fn parse_embedding_response(kind: Kind, response: &Response) -> Result<Vec<Vec<f32>>, AiError> {
    if !(200..300).contains(&response.status) {
        return Err(AiError::Status(response.status));
    }
    let value: Value = serde_json::from_slice(&response.body).map_err(|_| AiError::BadResponse)?;
    let vectors: Vec<Vec<f32>> = match kind {
        Kind::Anthropic => return Err(AiError::BadResponse),
        Kind::Ollama => value
            .get("embeddings")
            .and_then(Value::as_array)
            .ok_or(AiError::BadResponse)?
            .iter()
            .map(|v| embedding_floats(v).ok_or(AiError::BadResponse))
            .collect::<Result<_, _>>()?,
        Kind::OpenAi | Kind::LmStudio => value
            .get("data")
            .and_then(Value::as_array)
            .ok_or(AiError::BadResponse)?
            .iter()
            .map(|item| item.get("embedding").and_then(embedding_floats).ok_or(AiError::BadResponse))
            .collect::<Result<_, _>>()?,
    };
    if vectors.is_empty() {
        return Err(AiError::BadResponse);
    }
    Ok(vectors)
}

/// `embed` with its two edges injected (key store and transport), for tests.
pub fn embed_with(config: &ProviderConfig, store: &dyn SecretStore, transport: &dyn Transport, texts: &[String]) -> Result<Vec<Vec<f32>>, AiError> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let key = if config.kind.needs_key() { store.get(config.kind.id()) } else { None };
    let wire = build_embed_request(config, key.as_ref(), texts)?;
    let response = transport.post(config, &wire).map_err(|e| match e {
        HttpError::NotLoopback => AiError::NotLocal,
        HttpError::TooBig => AiError::TooBig,
        HttpError::Network => AiError::Network,
    })?;
    let vectors = parse_embedding_response(config.kind, &response)?;
    if vectors.len() != texts.len() {
        return Err(AiError::BadResponse);
    }
    Ok(vectors)
}

/// Embeds `texts` with the user's chosen provider. Blocking: call it from a worker thread.
pub fn embed(config: &ProviderConfig, texts: &[String]) -> Result<Vec<Vec<f32>>, AiError> {
    embed_with(config, &CredentialManager, &WinHttp, texts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_provider::validate;
    use crate::secret_store::MemoryStore;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    const KEY: &str = "sk-test-0123456789abcdef";

    fn ask(text: &str) -> ChatRequest {
        ChatRequest { messages: vec![Message { role: Role::System, content: "be brief".into() }, Message { role: Role::User, content: text.into() }], max_tokens: 64 }
    }

    /// A one-shot fake provider on loopback: returns what it received and answers with `reply`.
    fn fake_server(status: &str, reply: &str) -> (u16, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        let (status, reply) = (status.to_string(), reply.to_string());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap();
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                if let Some(split) = text.find("\r\n\r\n") {
                    let length = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    if raw.len() >= split + 4 + length {
                        break;
                    }
                }
            }
            tx.send(String::from_utf8_lossy(&raw).to_string()).unwrap();
            let answer = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
            stream.write_all(answer.as_bytes()).unwrap();
        });
        (port, rx)
    }

    fn local(kind: &str, port: u16) -> ProviderConfig {
        validate(kind, &format!("http://127.0.0.1:{port}"), "test-model").unwrap()
    }

    #[test]
    fn openai_request_has_bearer_key_and_model() {
        let config = validate("openai", "https://api.example.com", "gpt-x").unwrap();
        let wire = build_request(&config, Some(&Secret::new(KEY).unwrap()), &ask("hi")).unwrap();
        assert_eq!(wire.path, "/v1/chat/completions");
        assert!(wire.headers.contains(&("Authorization".into(), format!("Bearer {KEY}"))));
        let body: Value = serde_json::from_slice(&wire.body).unwrap();
        assert_eq!((body["model"].as_str(), body["messages"].as_array().map(Vec::len)), (Some("gpt-x"), Some(2)));
        assert!(!String::from_utf8_lossy(&wire.body).contains(KEY));
    }

    #[test]
    fn a_base_url_ending_in_v1_is_not_doubled() {
        let config = validate("openai", "https://openrouter.example.com/api/v1", "m").unwrap();
        let wire = build_request(&config, Some(&Secret::new(KEY).unwrap()), &ask("hi")).unwrap();
        assert_eq!(wire.path, "/api/v1/chat/completions");
    }

    #[test]
    fn anthropic_request_moves_system_out_and_uses_x_api_key() {
        let config = validate("anthropic", "", "claude-x").unwrap();
        let wire = build_request(&config, Some(&Secret::new(KEY).unwrap()), &ask("hi")).unwrap();
        assert_eq!(wire.path, "/v1/messages");
        assert!(wire.headers.contains(&("x-api-key".into(), KEY.into())));
        assert!(wire.headers.iter().any(|(k, _)| k == "anthropic-version"));
        let body: Value = serde_json::from_slice(&wire.body).unwrap();
        assert_eq!((body["system"].as_str(), body["messages"].as_array().map(Vec::len)), (Some("be brief"), Some(1)));
    }

    #[test]
    fn local_providers_send_no_key() {
        let config = validate("ollama", "", "llama3").unwrap();
        let wire = build_request(&config, None, &ask("hi")).unwrap();
        assert!(!wire.headers.iter().any(|(k, _)| k == "Authorization" || k == "x-api-key"));
    }

    #[test]
    fn remote_providers_without_a_key_fail_before_any_network() {
        let config = validate("openai", "https://api.example.com", "m").unwrap();
        assert_eq!(build_request(&config, None, &ask("hi")), Err(AiError::MissingKey));
    }

    #[test]
    fn empty_requests_and_big_token_asks_are_handled() {
        let config = validate("ollama", "", "m").unwrap();
        assert_eq!(build_request(&config, None, &ask("   ")), Err(AiError::EmptyRequest));
        let mut big = ask("hi");
        big.max_tokens = u32::MAX;
        let body: Value = serde_json::from_slice(&build_request(&config, None, &big).unwrap().body).unwrap();
        assert_eq!(body["max_tokens"], MAX_TOKENS_CAP);
    }

    #[test]
    fn debug_output_hides_prompts_and_keys() {
        let text = format!("{:?}", ask("my private question"));
        assert!(!text.contains("private"), "{text}");
        let wire_err = format!("{:?}", parse_response(Kind::OpenAi, &Response { status: 500, body: b"secret echo".to_vec() }));
        assert!(!wire_err.contains("echo"));
    }

    #[test]
    fn parses_both_protocols_and_rejects_bad_answers() {
        let ok = |body: &str| Response { status: 200, body: body.as_bytes().to_vec() };
        assert_eq!(parse_response(Kind::OpenAi, &ok(r#"{"choices":[{"message":{"content":"yo"}}]}"#)), Ok("yo".into()));
        assert_eq!(parse_response(Kind::Anthropic, &ok(r#"{"content":[{"type":"text","text":"a"},{"type":"text","text":"b"}]}"#)), Ok("ab".into()));
        assert_eq!(parse_response(Kind::OpenAi, &ok("not json")), Err(AiError::BadResponse));
        assert_eq!(parse_response(Kind::OpenAi, &ok(r#"{"choices":[]}"#)), Err(AiError::BadResponse));
        assert_eq!(parse_response(Kind::OpenAi, &Response { status: 401, body: vec![] }), Err(AiError::Status(401)));
    }

    #[test]
    fn local_server_round_trip_without_a_key() {
        let (port, seen) = fake_server("200 OK", r#"{"choices":[{"message":{"content":"pong"}}]}"#);
        let answer = complete_with(&local("ollama", port), &MemoryStore::default(), &WinHttp, &ask("ping")).unwrap();
        assert_eq!(answer, "pong");
        let raw = seen.recv().unwrap();
        assert!(raw.starts_with("POST /v1/chat/completions"), "{raw}");
        assert!(!raw.to_ascii_lowercase().contains("authorization"));
        assert!(raw.contains("\"ping\""));
    }

    #[test]
    fn a_key_is_never_sent_over_plain_http() {
        let (port, seen) = fake_server("200 OK", r#"{"choices":[{"message":{"content":"ok"}}]}"#);
        let store = MemoryStore::default();
        store.set("openai", &Secret::new(KEY).unwrap()).unwrap();
        let config = validate("openai", &format!("http://127.0.0.1:{port}"), "m").unwrap();
        assert_eq!(complete_with(&config, &store, &WinHttp, &ask("hi")), Err(AiError::KeyNeedsHttps));
        assert!(seen.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "nothing may reach the server");
        assert_eq!(build_request(&config, Some(&Secret::new(KEY).unwrap()), &ask("hi")), Err(AiError::KeyNeedsHttps));
    }

    #[test]
    fn plain_http_without_a_saved_key_sends_no_auth_header() {
        let (port, seen) = fake_server("200 OK", r#"{"choices":[{"message":{"content":"ok"}}]}"#);
        let config = validate("openai", &format!("http://localhost:{port}"), "m").unwrap();
        assert_eq!(complete_with(&config, &MemoryStore::default(), &WinHttp, &ask("hi")).unwrap(), "ok");
        assert!(!seen.recv().unwrap().to_ascii_lowercase().contains("authorization"));
    }

    #[test]
    fn local_kinds_ignore_a_saved_key() {
        let (port, seen) = fake_server("200 OK", r#"{"choices":[{"message":{"content":"ok"}}]}"#);
        let store = MemoryStore::default();
        store.set("ollama", &Secret::new(KEY).unwrap()).unwrap();
        assert_eq!(complete_with(&local("ollama", port), &store, &WinHttp, &ask("hi")).unwrap(), "ok");
        assert!(!seen.recv().unwrap().contains(KEY));
    }

    #[test]
    fn a_remote_name_over_plain_http_is_refused_before_any_network() {
        let mut config = validate("ollama", "", "m").unwrap();
        config.endpoint.host = "localhost.evil.com".into();
        assert_eq!(complete_with(&config, &MemoryStore::default(), &WinHttp, &ask("hi")), Err(AiError::NotLocal));
        config.endpoint.host = "203.0.113.9".into();
        assert_eq!(complete_with(&config, &MemoryStore::default(), &WinHttp, &ask("hi")), Err(AiError::NotLocal));
    }

    #[test]
    fn provider_errors_become_a_status_without_the_body() {
        let (port, _seen) = fake_server("401 Unauthorized", r#"{"error":"bad key sk-echoed"}"#);
        let result = complete_with(&local("lmstudio", port), &MemoryStore::default(), &WinHttp, &ask("hi"));
        assert_eq!(result, Err(AiError::Status(401)));
    }

    const ALL_ERRORS: [AiError; 8] = [AiError::NoProvider, AiError::MissingKey, AiError::KeyNeedsHttps, AiError::NotLocal, AiError::EmptyRequest, AiError::Network, AiError::BadResponse, AiError::TooBig];

    #[test]
    fn every_error_has_a_short_sentence_in_portuguese() {
        let statuses = [400, 401, 403, 404, 408, 429, 500, 502, 503, 599, 302, 418].map(AiError::Status);
        for error in ALL_ERRORS.iter().chain(statuses.iter()) {
            let message = error.user_message();
            assert!(message.text.ends_with('.') && message.text.len() > 20 && message.text.len() < 170, "{error:?}: {}", message.text);
            assert!(!message.text.contains("Status(") && !message.text.contains("Error"), "{error:?}: {}", message.text);
        }
    }

    #[test]
    fn status_codes_map_to_the_table() {
        let text = |code| AiError::Status(code).user_message();
        assert!(text(400).text.contains("inválido") && text(400).action.is_none());
        for code in [401, 403] {
            assert!(text(code).text.contains("chave") && text(code).action == Some(UserAction::OpenSettings));
        }
        assert!(text(404).text.contains("modelo") && text(404).action == Some(UserAction::OpenSettings));
        assert!(text(408).text.contains("demorou") && text(408).action.is_none());
        assert!(text(429).text.contains("cota") && text(429).action.is_none());
        for code in [500, 502, 503, 504] {
            assert!(text(code).text.contains("problema"), "{code}");
        }
        assert!(text(418).text.contains("inesperado") && text(302).text.contains("inesperado"));
    }

    #[test]
    fn settings_action_is_offered_where_the_fix_is_in_settings() {
        for error in [AiError::NoProvider, AiError::MissingKey, AiError::KeyNeedsHttps, AiError::NotLocal] {
            assert_eq!(error.user_message().action, Some(UserAction::OpenSettings), "{error:?}");
        }
        for error in [AiError::Network, AiError::TooBig, AiError::EmptyRequest] {
            assert_eq!(error.user_message().action, None, "{error:?}");
        }
        assert_eq!(UserAction::OpenSettings.id(), "open_settings");
    }

    #[test]
    fn the_message_never_holds_the_provider_body_or_the_key() {
        let (port, _seen) = fake_server("401 Unauthorized", r#"{"error":"bad key sk-echoed-0123456789 for user"}"#);
        let error = complete_with(&local("lmstudio", port), &MemoryStore::default(), &WinHttp, &ask("hi")).unwrap_err();
        let message = error.user_message();
        assert!(!message.text.contains("echoed") && !message.text.contains("sk-") && !message.text.contains("bad key"), "{}", message.text);
        assert!(!message.text.contains(KEY));
    }

    struct Failing(HttpError);

    impl Transport for Failing {
        fn post(&self, _: &ProviderConfig, _: &WireRequest) -> Result<Response, HttpError> {
            Err(self.0)
        }
    }

    #[test]
    fn transport_failures_keep_their_kind() {
        let config = local("ollama", 9);
        let store = MemoryStore::default();
        assert_eq!(complete_with(&config, &store, &Failing(HttpError::TooBig), &ask("hi")), Err(AiError::TooBig));
        assert_eq!(complete_with(&config, &store, &Failing(HttpError::Network), &ask("hi")), Err(AiError::Network));
        assert_eq!(complete_with(&config, &store, &Failing(HttpError::NotLoopback), &ask("hi")), Err(AiError::NotLocal));
    }

    #[test]
    fn a_dead_port_is_a_network_error() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let result = complete_with(&local("ollama", port), &MemoryStore::default(), &WinHttp, &ask("hi"));
        assert_eq!(result, Err(AiError::Network));
    }

    struct EmbedFake {
        status: u32,
        body: &'static str,
        seen: std::cell::RefCell<Vec<WireRequest>>,
    }

    impl Transport for EmbedFake {
        fn post(&self, _: &ProviderConfig, wire: &WireRequest) -> Result<Response, HttpError> {
            self.seen.borrow_mut().push(WireRequest { path: wire.path.clone(), headers: wire.headers.clone(), body: wire.body.clone() });
            Ok(Response { status: self.status, body: self.body.as_bytes().to_vec() })
        }
    }

    #[test]
    fn openai_embeddings_request_uses_v1_embeddings_and_bearer_key() {
        let config = validate("openai", "https://api.example.com", "text-embedding-3-small").unwrap();
        let wire = build_embed_request(&config, Some(&Secret::new(KEY).unwrap()), &["cache de CPU".into()]).unwrap();
        assert_eq!(wire.path, "/v1/embeddings");
        assert!(wire.headers.contains(&("Authorization".into(), format!("Bearer {KEY}"))));
        let body: Value = serde_json::from_slice(&wire.body).unwrap();
        assert_eq!(body["model"], "text-embedding-3-small");
        assert_eq!(body["input"], json!(["cache de CPU"]));
        assert!(!String::from_utf8_lossy(&wire.body).contains(KEY));
        let parsed = parse_embedding_response(Kind::OpenAi, &Response { status: 200, body: br#"{"data":[{"embedding":[0.5,-0.25]}]}"#.to_vec() }).unwrap();
        assert_eq!(parsed, vec![vec![0.5, -0.25]]);
    }

    #[test]
    fn ollama_uses_native_api_embed_and_parses_embeddings() {
        let config = validate("ollama", "", "nomic-embed-text").unwrap();
        let wire = build_embed_request(&config, None, &["t".into()]).unwrap();
        assert_eq!(wire.path, "/api/embed");
        assert!(wire.body.len() < 512 && String::from_utf8_lossy(&wire.body).contains("nomic-embed-text"));
        let parsed = parse_embedding_response(Kind::Ollama, &Response { status: 200, body: br#"{"embeddings":[[1,0.5]]}"#.to_vec() }).unwrap();
        assert_eq!(parsed, vec![vec![1.0, 0.5]]);
    }

    #[test]
    fn embeddings_refuse_missing_key_bad_status_and_bad_shape() {
        let config = validate("openai", "https://api.example.com", "m").unwrap();
        assert_eq!(build_embed_request(&config, None, &["x".into()]), Err(AiError::MissingKey));
        assert_eq!(parse_embedding_response(Kind::OpenAi, &Response { status: 401, body: vec![] }), Err(AiError::Status(401)));
        assert_eq!(parse_embedding_response(Kind::OpenAi, &Response { status: 200, body: b"{}".to_vec() }), Err(AiError::BadResponse));
        assert_eq!(parse_embedding_response(Kind::OpenAi, &Response { status: 200, body: br#"{"data":[{"embedding":[]}]}"#.to_vec() }), Err(AiError::BadResponse));
        let anthropic = validate("anthropic", "", "claude").unwrap();
        assert_eq!(build_embed_request(&anthropic, Some(&Secret::new(KEY).unwrap()), &["x".into()]), Err(AiError::BadResponse));
    }

    #[test]
    fn embed_with_sends_one_request_and_empty_input_sends_nothing() {
        let config = validate("openai", "https://api.example.com", "m").unwrap();
        let store = MemoryStore::default();
        store.set("openai", &Secret::new(KEY).unwrap()).unwrap();
        let fake = EmbedFake { status: 200, body: r#"{"data":[{"embedding":[0.1,0.2]}]}"#, seen: Default::default() };
        assert_eq!(embed_with(&config, &store, &fake, &[]), Ok(vec![]));
        assert!(fake.seen.borrow().is_empty(), "no input means no request");
        let got = embed_with(&config, &store, &fake, &["cache".into()]).unwrap();
        assert_eq!(got, vec![vec![0.1, 0.2]]);
        assert_eq!(fake.seen.borrow().len(), 1);
    }
}
