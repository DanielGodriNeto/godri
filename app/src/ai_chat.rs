//! The single door to a language model: `complete()`. Everything else in the app (assistant
//! panel, summaries, tab organiser) builds a `ChatRequest` and calls it from a worker thread.
//! It picks the protocol from the chosen provider, reads the key from the Credential Manager
//! at the moment of the call and nowhere else, and never logs prompts or answers: `Message`
//! hides its text in `Debug` and `AiError` carries no text from the wire.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{json, Value};

use crate::ai_http::{self, HttpError, Response, StreamError};
use crate::ai_provider::{Kind, Protocol, ProviderConfig};
use crate::ai_sse::{Event, SseError, SseParser};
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

/// How a streaming callback wants the transport to continue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Stop,
}

/// How a streaming call ended: the answer finished, or the user stopped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamEnd {
    Done,
    Stopped,
}

/// How a request reaches the provider. The real one is WinHTTP; tests use a local server.
pub trait Transport {
    fn post(&self, config: &ProviderConfig, wire: &WireRequest) -> Result<Response, HttpError>;

    /// Reads the answer in chunks. The default says this transport does not stream, so
    /// `complete_stream_with` falls back to `post` (the non-streaming path).
    fn post_stream(
        &self,
        config: &ProviderConfig,
        wire: &WireRequest,
        cancel: &AtomicBool,
        on_chunk: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<u32, StreamError> {
        let _ = (config, wire, cancel, on_chunk);
        Err(StreamError::Unsupported)
    }
}

pub struct WinHttp;

impl Transport for WinHttp {
    fn post(&self, config: &ProviderConfig, wire: &WireRequest) -> Result<Response, HttpError> {
        ai_http::post(&config.endpoint, &wire.path, &wire.headers, &wire.body, MAX_RESPONSE_BYTES, ai_http::TIMEOUT_MS)
    }

    fn post_stream(
        &self,
        config: &ProviderConfig,
        wire: &WireRequest,
        cancel: &AtomicBool,
        on_chunk: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<u32, StreamError> {
        ai_http::post_stream(&config.endpoint, &wire.path, &wire.headers, &wire.body, MAX_RESPONSE_BYTES, ai_http::TIMEOUT_MS, cancel, on_chunk)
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

fn openai_body(config: &ProviderConfig, req: &ChatRequest, stream: bool) -> Value {
    let messages: Vec<Value> = req.messages.iter().map(message_json).collect();
    json!({ "model": config.model, "messages": messages, "max_tokens": req.max_tokens, "stream": stream })
}

fn anthropic_body(config: &ProviderConfig, req: &ChatRequest, stream: bool) -> Value {
    let system: Vec<&str> = req.messages.iter().filter(|m| m.role == Role::System).map(|m| m.content.as_str()).collect();
    let chat: Vec<Value> = req.messages.iter().filter(|m| m.role != Role::System).map(message_json).collect();
    let mut body = json!({ "model": config.model, "messages": chat, "max_tokens": req.max_tokens, "stream": stream });
    if !system.is_empty() {
        body["system"] = Value::String(system.join("\n\n"));
    }
    body
}

fn ollama_body(config: &ProviderConfig, req: &ChatRequest) -> Value {
    let messages: Vec<Value> = req.messages.iter().map(message_json).collect();
    json!({ "model": config.model, "messages": messages, "stream": true, "options": { "num_predict": req.max_tokens } })
}

fn request_headers(config: &ProviderConfig, key: Option<&Secret>) -> Vec<(String, String)> {
    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    match config.kind.protocol() {
        Protocol::OpenAi => {
            if let Some(key) = key {
                headers.push(("Authorization".into(), format!("Bearer {}", key.expose())));
            }
        }
        Protocol::Anthropic => {
            headers.push(("anthropic-version".into(), ANTHROPIC_VERSION.into()));
            if let Some(key) = key {
                headers.push(("x-api-key".into(), key.expose().to_string()));
            }
        }
    }
    headers
}

fn non_empty_request(req: &ChatRequest) -> Result<ChatRequest, AiError> {
    if !req.messages.iter().any(|m| m.role == Role::User && !m.content.trim().is_empty()) {
        return Err(AiError::EmptyRequest);
    }
    Ok(ChatRequest { messages: req.messages.clone(), max_tokens: req.max_tokens.clamp(1, MAX_TOKENS_CAP) })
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
    let key = key_for(config, key)?;
    let req = non_empty_request(req)?;
    let headers = request_headers(config, key);
    let (tail, body) = match config.kind.protocol() {
        Protocol::OpenAi => ("chat/completions", openai_body(config, &req, false)),
        Protocol::Anthropic => ("messages", anthropic_body(config, &req, false)),
    };
    let body = serde_json::to_vec(&body).map_err(|_| AiError::BadResponse)?;
    Ok(WireRequest { path: api_path(&config.endpoint.base_path, tail), headers, body })
}

/// The streaming variant of `build_request`: asks the provider for SSE or NDJSON deltas.
/// Ollama uses its native `/api/chat` NDJSON endpoint; OpenAI/LM Studio use `/v1/chat/completions`
/// and Anthropic `/v1/messages` with `"stream": true`.
pub fn build_stream_request(config: &ProviderConfig, key: Option<&Secret>, req: &ChatRequest) -> Result<WireRequest, AiError> {
    let key = key_for(config, key)?;
    let req = non_empty_request(req)?;
    let headers = request_headers(config, key);
    let (path, body) = match config.kind {
        Kind::Ollama => {
            let base = config.endpoint.base_path.trim_end_matches('/');
            (format!("{base}/api/chat"), ollama_body(config, &req))
        }
        Kind::LmStudio | Kind::OpenAi => (api_path(&config.endpoint.base_path, "chat/completions"), openai_body(config, &req, true)),
        Kind::Anthropic => (api_path(&config.endpoint.base_path, "messages"), anthropic_body(config, &req, true)),
    };
    let body = serde_json::to_vec(&body).map_err(|_| AiError::BadResponse)?;
    Ok(WireRequest { path, headers, body })
}

fn openai_text(value: &Value) -> Option<String> {
    Some(value.get("choices")?.get(0)?.get("message")?.get("content")?.as_str()?.to_string())
}

fn anthropic_text(value: &Value) -> Option<String> {
    let blocks = value.get("content")?.as_array()?;
    let parts: Vec<&str> = blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|b| b.get("text")?.as_str()).collect();
    (!parts.is_empty()).then(|| parts.concat())
}

fn ollama_text(value: &Value) -> Option<String> {
    Some(value.get("message")?.get("content")?.as_str()?.to_string())
}

/// The model's text from a provider answer.
pub fn parse_response(kind: Kind, response: &Response) -> Result<String, AiError> {
    if !(200..300).contains(&response.status) {
        return Err(AiError::Status(response.status));
    }
    let value: Value = serde_json::from_slice(&response.body).map_err(|_| AiError::BadResponse)?;
    let text = match kind.protocol() {
        Protocol::OpenAi => openai_text(&value).or_else(|| (kind == Kind::Ollama).then(|| ollama_text(&value)).flatten()),
        Protocol::Anthropic => anthropic_text(&value),
    };
    text.filter(|t| !t.trim().is_empty()).ok_or(AiError::BadResponse)
}

fn http_error(error: HttpError) -> AiError {
    match error {
        HttpError::NotLoopback => AiError::NotLocal,
        HttpError::TooBig => AiError::TooBig,
        HttpError::Network => AiError::Network,
    }
}

/// `complete` with its two edges injected (key store and transport), for tests.
pub fn complete_with(config: &ProviderConfig, store: &dyn SecretStore, transport: &dyn Transport, req: &ChatRequest) -> Result<String, AiError> {
    // Local kinds never use a key, so none is read for them.
    let key = if config.kind.needs_key() { store.get(config.kind.id()) } else { None };
    let wire = build_request(config, key.as_ref(), req)?;
    let response = transport.post(config, &wire).map_err(http_error)?;
    parse_response(config.kind, &response)
}

/// Sends `req` to the provider the user chose and returns the model's text. Blocking: call it
/// from a worker thread, never the UI loop. `config` comes from `ai_provider::from_settings`.
pub fn complete(config: &ProviderConfig, req: &ChatRequest) -> Result<String, AiError> {
    complete_with(config, &CredentialManager, &WinHttp, req)
}

/// The text delta (and whether the stream is finished) from one stream frame.
fn stream_piece(kind: Kind, data: &str) -> Option<(String, bool)> {
    let value: Value = serde_json::from_str(data).ok()?;
    match kind.protocol() {
        Protocol::Anthropic => {
            let kind_tag = value.get("type").and_then(Value::as_str)?;
            match kind_tag {
                "message_stop" => Some((String::new(), true)),
                "content_block_delta" => {
                    let delta = value.get("delta")?;
                    if delta.get("type").and_then(Value::as_str) != Some("text_delta") {
                        return None;
                    }
                    let text = delta.get("text")?.as_str()?.to_string();
                    Some((text, false))
                }
                _ => None,
            }
        }
        Protocol::OpenAi => {
            if kind == Kind::Ollama {
                let done = value.get("done").and_then(Value::as_bool).unwrap_or(false);
                if done {
                    let text = value.get("message").and_then(|m| m.get("content")).and_then(Value::as_str).unwrap_or("").to_string();
                    return Some((text, true));
                }
                if let Some(text) = value.get("message").and_then(|m| m.get("content")).and_then(Value::as_str) {
                    return Some((text.to_string(), false));
                }
            }
            let delta = value.get("choices")?.get(0)?.get("delta")?;
            let text = delta.get("content")?.as_str()?;
            Some((text.to_string(), false))
        }
    }
}

struct StreamAcc {
    parser: SseParser,
    out: String,
    raw: Vec<u8>,
    stopped: bool,
    done: bool,
    error: Option<SseError>,
}

impl StreamAcc {
    fn new() -> Self {
        Self { parser: SseParser::new(), out: String::new(), raw: Vec::new(), stopped: false, done: false, error: None }
    }

    fn feed(&mut self, chunk: &[u8], kind: Kind, cancel: &AtomicBool, on_delta: &mut dyn FnMut(&str) -> Flow) -> bool {
        self.raw.extend_from_slice(chunk);
        let events = self.parser.feed(chunk);
        self.events(events, kind, cancel, on_delta)
    }

    fn finish(&mut self, kind: Kind, cancel: &AtomicBool, on_delta: &mut dyn FnMut(&str) -> Flow) -> bool {
        let events = self.parser.finish();
        self.events(events, kind, cancel, on_delta)
    }

    fn events(&mut self, events: Vec<Event>, kind: Kind, cancel: &AtomicBool, on_delta: &mut dyn FnMut(&str) -> Flow) -> bool {
        for event in events {
            match event {
                Event::Data(data) => {
                    if let Some((text, done)) = stream_piece(kind, &data) {
                        if !text.is_empty() {
                            self.out.push_str(&text);
                            if on_delta(&text) == Flow::Stop {
                                self.stopped = true;
                            }
                        }
                        if done {
                            self.done = true;
                        }
                    }
                }
                Event::Done => self.done = true,
                Event::Error(e) => self.error = Some(e),
            }
            if self.stopped || self.done || self.error.is_some() || cancel.load(Ordering::Relaxed) {
                return false;
            }
        }
        !cancel.load(Ordering::Relaxed)
    }
}

fn sse_error(error: SseError) -> AiError {
    match error {
        SseError::LineTooLong | SseError::TooBig => AiError::TooBig,
    }
}

/// The non-streaming path, also used when the provider ignores `"stream": true`.
fn complete_via_post(
    config: &ProviderConfig,
    key: Option<&Secret>,
    transport: &dyn Transport,
    req: &ChatRequest,
    cancel: &AtomicBool,
    on_delta: &mut dyn FnMut(&str) -> Flow,
) -> Result<StreamEnd, AiError> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(StreamEnd::Stopped);
    }
    let wire = build_request(config, key, req)?;
    let response = transport.post(config, &wire).map_err(http_error)?;
    let text = parse_response(config.kind, &response)?;
    if on_delta(&text) == Flow::Stop || cancel.load(Ordering::Relaxed) {
        return Ok(StreamEnd::Stopped);
    }
    Ok(StreamEnd::Done)
}

/// Streaming counterpart of `complete_with`, with the key store and transport injected.
/// Calls `on_delta` for every text fragment as it arrives. `cancel` (an atomic flag) or
/// `Flow::Stop` closes the connection; `StreamEnd::Stopped` says the user stopped it.
/// A transport/server that does not stream falls back to the normal `post` (`complete`).
pub fn complete_stream_with(
    config: &ProviderConfig,
    store: &dyn SecretStore,
    transport: &dyn Transport,
    req: &ChatRequest,
    cancel: &AtomicBool,
    on_delta: &mut dyn FnMut(&str) -> Flow,
) -> Result<StreamEnd, AiError> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(StreamEnd::Stopped);
    }
    let key = if config.kind.needs_key() { store.get(config.kind.id()) } else { None };
    let wire = build_stream_request(config, key.as_ref(), req)?;
    let mut acc = StreamAcc::new();
    let result = transport.post_stream(config, &wire, cancel, &mut |chunk| acc.feed(chunk, config.kind, cancel, on_delta));
    let status = match result {
        Ok(status) => status,
        Err(StreamError::Unsupported) => return complete_via_post(config, key.as_ref(), transport, req, cancel, on_delta),
        Err(StreamError::Cancelled) if acc.stopped || acc.done || acc.error.is_some() || cancel.load(Ordering::Relaxed) => 200,
        Err(StreamError::Cancelled) => return Ok(StreamEnd::Stopped),
        Err(StreamError::TooBig) => return Err(AiError::TooBig),
        Err(StreamError::NotLoopback) => return Err(AiError::NotLocal),
        Err(StreamError::Network) if acc.stopped || acc.done || cancel.load(Ordering::Relaxed) => 200,
        Err(StreamError::Network) => return Err(AiError::Network),
    };
    if !(200..300).contains(&status) {
        return Err(AiError::Status(status));
    }
    if let Some(error) = acc.error {
        return Err(sse_error(error));
    }
    if acc.stopped || cancel.load(Ordering::Relaxed) {
        return Ok(StreamEnd::Stopped);
    }
    if !acc.done {
        acc.finish(config.kind, cancel, on_delta);
    }
    if let Some(error) = acc.error {
        return Err(sse_error(error));
    }
    if acc.stopped || cancel.load(Ordering::Relaxed) {
        return Ok(StreamEnd::Stopped);
    }
    if !acc.out.is_empty() {
        return Ok(StreamEnd::Done);
    }
    // Servers that ignore `stream: true` may send the plain JSON answer with a non-JSON content type.
    if let Ok(text) = parse_response(config.kind, &Response { status: 200, body: acc.raw.clone() }) {
        if !text.is_empty() {
            if on_delta(&text) == Flow::Stop || cancel.load(Ordering::Relaxed) {
                return Ok(StreamEnd::Stopped);
            }
            return Ok(StreamEnd::Done);
        }
    }
    if acc.done {
        return Err(AiError::BadResponse);
    }
    Err(AiError::BadResponse)
}

/// Streams `req` from the provider the user chose. Blocking: call from a worker thread.
pub fn complete_stream(
    config: &ProviderConfig,
    req: &ChatRequest,
    cancel: &AtomicBool,
    on_delta: &mut dyn FnMut(&str) -> Flow,
) -> Result<StreamEnd, AiError> {
    complete_stream_with(config, &CredentialManager, &WinHttp, req, cancel, on_delta)
}

/// Convenience wrapper without a cancel flag; `Flow::Stop` from `on_delta` still stops the read.
pub fn stream(config: &ProviderConfig, req: &ChatRequest, on_delta: &mut dyn FnMut(&str) -> Flow) -> Result<StreamEnd, AiError> {
    complete_stream(config, req, &AtomicBool::new(false), on_delta)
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

    fn read_request(stream: &mut std::net::TcpStream) -> Vec<u8> {
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&raw);
            if let Some(split) = text.find("\r\n\r\n") {
                let length = text
                    .lines()
                    .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                    .unwrap_or(0);
                if raw.len() >= split + 4 + length {
                    break;
                }
            }
        }
        raw
    }

    /// A local server that writes `chunks` as the SSE/NDJSON body. Returns the port and the
    /// request it received.
    fn chunk_server(chunks: Vec<Vec<u8>>, content_type: &str) -> (u16, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        let content_type = content_type.to_string();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let raw = read_request(&mut stream);
            tx.send(String::from_utf8_lossy(&raw).to_string()).unwrap();
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            for chunk in chunks {
                let _ = stream.write_all(&chunk);
                let _ = stream.flush();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        });
        (port, rx)
    }

    #[test]
    fn stream_requests_ask_for_deltas_in_each_provider_format() {
        let openai = validate("openai", "https://api.example.com", "gpt-x").unwrap();
        let wire = build_stream_request(&openai, Some(&Secret::new(KEY).unwrap()), &ask("hi")).unwrap();
        assert_eq!(wire.path, "/v1/chat/completions");
        let body: Value = serde_json::from_slice(&wire.body).unwrap();
        assert_eq!((body["stream"].as_bool(), body["model"].as_str()), (Some(true), Some("gpt-x")));
        assert!(wire.headers.contains(&("Authorization".into(), format!("Bearer {KEY}"))));

        let anthropic = validate("anthropic", "", "claude-x").unwrap();
        let wire = build_stream_request(&anthropic, Some(&Secret::new(KEY).unwrap()), &ask("hi")).unwrap();
        assert_eq!(wire.path, "/v1/messages");
        let body: Value = serde_json::from_slice(&wire.body).unwrap();
        assert_eq!((body["stream"].as_bool(), body["model"].as_str()), (Some(true), Some("claude-x")));

        let ollama = validate("ollama", "", "llama3").unwrap();
        let wire = build_stream_request(&ollama, None, &ask("hi")).unwrap();
        assert_eq!(wire.path, "/api/chat");
        let body: Value = serde_json::from_slice(&wire.body).unwrap();
        assert_eq!((body["stream"].as_bool(), body["model"].as_str()), (Some(true), Some("llama3")));

        let plain = validate("openai", "http://127.0.0.1:1234", "m").unwrap();
        assert_eq!(build_stream_request(&plain, Some(&Secret::new(KEY).unwrap()), &ask("hi")), Err(AiError::KeyNeedsHttps));
    }

    #[test]
    fn streams_openai_sse_split_in_line_and_utf8() {
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"Olá \"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"mundo\"}}]}\n\ndata: [DONE]\n\n".as_bytes().to_vec();
        let chunks: Vec<Vec<u8>> = body.chunks(17).map(|c| c.to_vec()).collect();
        let (port, seen) = chunk_server(chunks, "text/event-stream");
        let mut deltas = Vec::new();
        let end = complete_stream_with(&local("openai", port), &MemoryStore::default(), &WinHttp, &ask("hi"), &AtomicBool::new(false), &mut |d| {
            deltas.push(d.to_string());
            Flow::Continue
        })
        .unwrap();
        assert_eq!((end, deltas.concat()), (StreamEnd::Done, "Olá mundo".to_string()));
        let raw = seen.recv().unwrap();
        assert!(raw.starts_with("POST /v1/chat/completions"), "{raw}");
        assert!(raw.contains("\"stream\":true"), "{raw}");
    }

    #[test]
    fn streams_anthropic_sse() {
        let body = concat!(
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Oi\"}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        )
        .as_bytes()
        .to_vec();
        let (port, seen) = chunk_server(vec![body], "text/event-stream");
        let mut deltas = Vec::new();
        let end = complete_stream_with(&local("anthropic", port), &MemoryStore::default(), &WinHttp, &ask("hi"), &AtomicBool::new(false), &mut |d| {
            deltas.push(d.to_string());
            Flow::Continue
        })
        .unwrap();
        assert_eq!((end, deltas), (StreamEnd::Done, vec!["Oi".to_string()]));
        let raw = seen.recv().unwrap();
        assert!(raw.starts_with("POST /v1/messages"), "{raw}");
        assert!(raw.contains("\"stream\":true") && raw.contains("anthropic-version"), "{raw}");
    }

    #[test]
    fn streams_ollama_ndjson() {
        let body = concat!(
            "{\"message\":{\"content\":\"A\"},\"done\":false}\n",
            "{\"message\":{\"content\":\"B\"},\"done\":false}\n",
            "{\"done\":true}\n"
        )
        .as_bytes()
        .to_vec();
        let (port, seen) = chunk_server(vec![body], "application/x-ndjson");
        let mut deltas = Vec::new();
        let end = complete_stream_with(&local("ollama", port), &MemoryStore::default(), &WinHttp, &ask("hi"), &AtomicBool::new(false), &mut |d| {
            deltas.push(d.to_string());
            Flow::Continue
        })
        .unwrap();
        assert_eq!((end, deltas), (StreamEnd::Done, vec!["A".to_string(), "B".to_string()]));
        let raw = seen.recv().unwrap();
        assert!(raw.starts_with("POST /api/chat"), "{raw}");
        assert!(raw.contains("\"stream\":true"), "{raw}");
    }

    #[test]
    fn a_giant_stream_line_is_too_big() {
        let mut line = b"data: ".to_vec();
        line.extend(std::iter::repeat(b'x').take(70 * 1024));
        line.extend_from_slice(b"\n\n");
        let (port, _seen) = chunk_server(vec![line], "text/event-stream");
        let result = complete_stream_with(&local("lmstudio", port), &MemoryStore::default(), &WinHttp, &ask("hi"), &AtomicBool::new(false), &mut |_| Flow::Continue);
        assert_eq!(result, Err(AiError::TooBig));
    }

    #[test]
    fn cancel_flag_stops_and_closes_the_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (closed_tx, closed_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read_request(&mut stream);
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            let chunk = b"data: {\"choices\":[{\"delta\":{\"content\":\"um\"}}]}\n\n";
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(chunk);
            let _ = stream.flush();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
            let mut buf = [0u8; 8];
            let closed = matches!(stream.read(&mut buf), Ok(0) | Err(_));
            let _ = closed_tx.send(closed);
        });
        let cancel = AtomicBool::new(false);
        let mut deltas = Vec::new();
        let end = complete_stream_with(&local("openai", port), &MemoryStore::default(), &WinHttp, &ask("hi"), &cancel, &mut |d| {
            deltas.push(d.to_string());
            cancel.store(true, Ordering::SeqCst);
            Flow::Continue
        })
        .unwrap();
        assert_eq!((end, deltas), (StreamEnd::Stopped, vec!["um".to_string()]));
        assert!(closed_rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap(), "the connection is closed on cancel");
    }

    #[test]
    fn callback_stop_ends_the_stream() {
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"um\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"dois\"}}]}\n\n".as_bytes().to_vec();
        let (port, _seen) = chunk_server(vec![body], "text/event-stream");
        let mut deltas = Vec::new();
        let end = complete_stream_with(&local("openai", port), &MemoryStore::default(), &WinHttp, &ask("hi"), &AtomicBool::new(false), &mut |d| {
            deltas.push(d.to_string());
            Flow::Stop
        })
        .unwrap();
        assert_eq!((end, deltas), (StreamEnd::Stopped, vec!["um".to_string()]));
    }

    #[test]
    fn a_provider_that_does_not_stream_falls_back_to_complete() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let raw = read_request(&mut stream);
                let _ = tx.send(String::from_utf8_lossy(&raw).to_string());
                let body = r#"{"choices":[{"message":{"content":"resposta inteira"}}]}"#;
                let answer = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        let mut deltas = Vec::new();
        let end = complete_stream_with(&local("openai", port), &MemoryStore::default(), &WinHttp, &ask("hi"), &AtomicBool::new(false), &mut |d| {
            deltas.push(d.to_string());
            Flow::Continue
        })
        .unwrap();
        assert_eq!((end, deltas), (StreamEnd::Done, vec!["resposta inteira".to_string()]));
        let first = rx.recv().unwrap();
        let second = rx.recv().unwrap();
        assert!(first.contains("\"stream\":true"), "{first}");
        assert!(second.contains("\"stream\":false"), "{second}");
    }

    struct StreamFailing;

    impl Transport for StreamFailing {
        fn post(&self, _: &ProviderConfig, _: &WireRequest) -> Result<Response, HttpError> {
            Err(HttpError::Network)
        }

        fn post_stream(&self, _: &ProviderConfig, _: &WireRequest, _: &AtomicBool, on_chunk: &mut dyn FnMut(&[u8]) -> bool) -> Result<u32, StreamError> {
            let _ = on_chunk(b"data: {\"choices\":[{\"delta\":{\"content\":\"meio\"}}]}\n\n");
            Err(StreamError::Network)
        }
    }

    #[test]
    fn an_error_in_the_middle_keeps_the_deltas_already_delivered() {
        let mut deltas = Vec::new();
        let result = complete_stream_with(&local("ollama", 9), &MemoryStore::default(), &StreamFailing, &ask("hi"), &AtomicBool::new(false), &mut |d| {
            deltas.push(d.to_string());
            Flow::Continue
        });
        assert_eq!(result, Err(AiError::Network));
        assert_eq!(deltas, vec!["meio".to_string()]);
    }

    struct PlainOnly;

    impl Transport for PlainOnly {
        fn post(&self, _: &ProviderConfig, _: &WireRequest) -> Result<Response, HttpError> {
            Ok(Response { status: 200, body: r#"{"choices":[{"message":{"content":"sem stream"}}]}"#.as_bytes().to_vec() })
        }
    }

    #[test]
    fn a_transport_without_streaming_uses_post() {
        let mut deltas = Vec::new();
        let end = complete_stream_with(&local("ollama", 9), &MemoryStore::default(), &PlainOnly, &ask("hi"), &AtomicBool::new(false), &mut |d| {
            deltas.push(d.to_string());
            Flow::Continue
        })
        .unwrap();
        assert_eq!((end, deltas), (StreamEnd::Done, vec!["sem stream".to_string()]));
    }
}
