//! Weather widget data: Open-Meteo geocoding and current forecast over the core's pinned HTTP
//! client (`http_get::get_no_redirect` → `pinned_get`), with a 30 minute in-memory cache.
//! Nothing is requested while the widget is off or without a city; no system location is used,
//! no cookies are sent, and the provider sees the computer's IP.

use std::collections::HashMap;

use serde_json::Value;

use crate::http_get::HttpError;
use crate::settings::Settings;

const GEOCODING_HOST: &str = "geocoding-api.open-meteo.com";
const FORECAST_HOST: &str = "api.open-meteo.com";
const MAX_BODY: usize = 64 * 1024;
const MAX_CITY_CHARS: usize = 80;
const MAX_PLACE_CHARS: usize = 80;
const MAX_COUNTRY_CHARS: usize = 60;
const MAX_CACHE_ENTRIES: usize = 8;
pub const CACHE_TTL_SECS: u64 = 30 * 60;

/// One forecast answer's `current` block.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Current {
    pub temperature_2m: f64,
    pub apparent_temperature: f64,
    pub precipitation: f64,
    pub wind_speed_10m: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Weather {
    pub place: String,
    pub current: Current,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherError {
    CityNotFound,
    Unavailable,
    BadAnswer,
}

impl WeatherError {
    pub fn message(self) -> &'static str {
        match self {
            Self::CityNotFound => "Cidade não encontrada.",
            Self::Unavailable => "Não foi possível consultar o clima agora.",
            Self::BadAnswer => "Resposta inválida do provedor de clima.",
        }
    }
}

/// The provider connection. Tests replace it with recorded answers and a call counter.
pub trait Transport {
    fn get(&self, host: &str, path: &str, max: usize) -> Result<Vec<u8>, HttpError>;
}

/// The real transport: `pinned_get` checks the resolved address and never sends cookies.
pub struct PinnedTransport;

impl Transport for PinnedTransport {
    fn get(&self, host: &str, path: &str, max: usize) -> Result<Vec<u8>, HttpError> {
        crate::http_get::get_no_redirect(host, path, max)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    pub country: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
}

fn clean_text(raw: &str, max_chars: usize) -> String {
    let clean: String = raw.chars().filter(|c| !c.is_control()).collect();
    clean.trim().chars().take(max_chars).collect::<String>().trim().to_string()
}

pub fn parse_geocoding(body: &str) -> Result<Place, WeatherError> {
    let value: Value = serde_json::from_str(body).map_err(|_| WeatherError::BadAnswer)?;
    let results = match value.get("results") {
        None | Some(Value::Null) => return Err(WeatherError::CityNotFound),
        Some(results) => results.as_array().ok_or(WeatherError::BadAnswer)?,
    };
    let first = results.first().ok_or(WeatherError::CityNotFound)?;
    let name = clean_text(first.get("name").and_then(Value::as_str).ok_or(WeatherError::BadAnswer)?, MAX_PLACE_CHARS);
    if name.is_empty() {
        return Err(WeatherError::BadAnswer);
    }
    let latitude = first
        .get("latitude")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && (-90.0..=90.0).contains(v))
        .ok_or(WeatherError::BadAnswer)?;
    let longitude = first
        .get("longitude")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && (-180.0..=180.0).contains(v))
        .ok_or(WeatherError::BadAnswer)?;
    let country = first
        .get("country")
        .and_then(Value::as_str)
        .map(|c| clean_text(c, MAX_COUNTRY_CHARS))
        .filter(|c| !c.is_empty());
    Ok(Place { name, country, latitude, longitude })
}

pub fn parse_forecast(body: &str) -> Result<Current, WeatherError> {
    let value: Value = serde_json::from_str(body).map_err(|_| WeatherError::BadAnswer)?;
    let current = value.get("current").and_then(Value::as_object).ok_or(WeatherError::BadAnswer)?;
    let number = |key: &str| {
        current
            .get(key)
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
            .ok_or(WeatherError::BadAnswer)
    };
    Ok(Current {
        temperature_2m: number("temperature_2m")?,
        apparent_temperature: number("apparent_temperature")?,
        precipitation: number("precipitation")?,
        wind_speed_10m: number("wind_speed_10m")?,
    })
}

fn encode_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for &byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn geocoding_path(city: &str) -> String {
    format!("/v1/search?name={}&count=1", encode_component(city.trim()))
}

pub fn forecast_path(latitude: f64, longitude: f64) -> String {
    format!(
        "/v1/forecast?latitude={latitude}&longitude={longitude}&current=temperature_2m,apparent_temperature,precipitation,wind_speed_10m"
    )
}

/// Blocking: call it from a worker thread.
pub fn fetch(transport: &dyn Transport, city: &str) -> Result<Weather, WeatherError> {
    let body = transport
        .get(GEOCODING_HOST, &geocoding_path(city), MAX_BODY)
        .map_err(|_| WeatherError::Unavailable)?;
    let text = std::str::from_utf8(&body).map_err(|_| WeatherError::BadAnswer)?;
    let place = parse_geocoding(text)?;
    let label = match &place.country {
        Some(country) => format!("{}, {country}", place.name),
        None => place.name.clone(),
    };

    let body = transport
        .get(FORECAST_HOST, &forecast_path(place.latitude, place.longitude), MAX_BODY)
        .map_err(|_| WeatherError::Unavailable)?;
    let text = std::str::from_utf8(&body).map_err(|_| WeatherError::BadAnswer)?;
    let current = parse_forecast(text)?;
    Ok(Weather { place: label, current })
}

/// The city to look up, or `None` when the widget is off, empty or not a plain city name.
pub(crate) fn configured_city(settings: &Settings) -> Option<String> {
    let page = settings.value().get("startPage")?;
    if !page.get("showWeather").and_then(Value::as_bool).unwrap_or(true) {
        return None;
    }
    let city = page.get("city").and_then(Value::as_str)?.trim();
    if city.is_empty() || city.chars().count() > MAX_CITY_CHARS || city.chars().any(char::is_control) {
        return None;
    }
    Some(city.to_string())
}

fn cache_key(city: &str) -> String {
    city.trim().to_lowercase()
}

/// In-memory answer cache and in-flight city list, kept by the browser host.
#[derive(Default)]
pub struct Core {
    cache: HashMap<String, (u64, Weather)>,
    pending: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Start {
    Off,
    Cached(Weather),
    Fetch(String),
    Wait,
}

impl Core {
    /// Decides what `weather_get` should do now. `Off` touches nothing.
    pub fn begin(&mut self, settings: &Settings, now: u64) -> Start {
        let Some(city) = configured_city(settings) else { return Start::Off };
        let key = cache_key(&city);
        if let Some((at, weather)) = self.cache.get(&key) {
            if now.saturating_sub(*at) < CACHE_TTL_SECS {
                return Start::Cached(weather.clone());
            }
        }
        if self.pending.iter().any(|p| *p == key) {
            return Start::Wait;
        }
        self.pending.push(key);
        Start::Fetch(city)
    }

    /// Stores a good answer and clears the in-flight mark; errors are not cached.
    pub fn finish(&mut self, city: &str, result: &Result<Weather, WeatherError>, now: u64) {
        let key = cache_key(city);
        self.pending.retain(|p| *p != key);
        if let Ok(weather) = result {
            if !self.cache.contains_key(&key) && self.cache.len() >= MAX_CACHE_ENTRIES {
                self.cache.clear();
            }
            self.cache.insert(key, (now, weather.clone()));
        }
    }
}

/// Synchronous helper over the same decision path as the browser host.
pub fn resolve(
    settings: &Settings,
    core: &mut Core,
    now: u64,
    transport: &dyn Transport,
) -> Option<Result<Weather, WeatherError>> {
    match core.begin(settings, now) {
        Start::Off | Start::Wait => None,
        Start::Cached(weather) => Some(Ok(weather)),
        Start::Fetch(city) => {
            let result = fetch(transport, &city);
            core.finish(&city, &result, now);
            Some(result)
        }
    }
}

pub fn ok_json(city: &str, weather: &Weather) -> String {
    serde_json::json!({
        "status": "ok",
        "city": city,
        "place": &weather.place,
        "data": &weather.current,
    })
    .to_string()
}

pub fn error_json(city: &str, error: WeatherError) -> String {
    serde_json::json!({
        "status": "error",
        "city": city,
        "message": error.message(),
    })
    .to_string()
}

pub fn off_json() -> String {
    r#"{"status":"off"}"#.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const GEO: &str = include_str!("../tests/fixtures/weather_geocoding_salvador.json");
    const FORECAST: &str = include_str!("../tests/fixtures/weather_forecast_salvador.json");
    const GEO_EMPTY: &str = include_str!("../tests/fixtures/weather_geocoding_empty.json");

    fn settings(value: serde_json::Value) -> Settings {
        Settings::from_value(value).unwrap()
    }

    fn on(city: &str) -> Settings {
        settings(serde_json::json!({"startPage": {"showWeather": true, "city": city}}))
    }

    #[derive(Default)]
    struct Counting {
        calls: RefCell<Vec<(String, String)>>,
        bodies: Vec<Result<Vec<u8>, HttpError>>,
    }

    impl Counting {
        fn with(bodies: Vec<Result<&str, HttpError>>) -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                bodies: bodies.into_iter().map(|b| b.map(|s| s.as_bytes().to_vec())).collect(),
            }
        }
        fn count(&self) -> usize {
            self.calls.borrow().len()
        }
    }

    impl Transport for Counting {
        fn get(&self, host: &str, path: &str, _max: usize) -> Result<Vec<u8>, HttpError> {
            let mut calls = self.calls.borrow_mut();
            let index = calls.len();
            calls.push((host.to_string(), path.to_string()));
            self.bodies.get(index).cloned().unwrap_or(Err(HttpError::Network))
        }
    }

    #[test]
    fn parses_a_recorded_geocoding_answer() {
        let place = parse_geocoding(GEO).unwrap();
        assert_eq!(place.name, "Salvador");
        assert_eq!(place.country.as_deref(), Some("Brazil"));
        assert!((place.latitude - -12.9711).abs() < 1e-9);
        assert!((place.longitude - -38.5108).abs() < 1e-9);
    }

    #[test]
    fn parses_a_recorded_forecast_answer() {
        let current = parse_forecast(FORECAST).unwrap();
        assert_eq!(
            current,
            Current { temperature_2m: 28.4, apparent_temperature: 31.2, precipitation: 0.2, wind_speed_10m: 14.8 }
        );
    }

    #[test]
    fn an_empty_geocoding_answer_is_city_not_found() {
        assert_eq!(parse_geocoding(GEO_EMPTY), Err(WeatherError::CityNotFound));
        assert_eq!(parse_geocoding(r#"{"results":[]}"#), Err(WeatherError::CityNotFound));
    }

    #[test]
    fn malformed_provider_answers_are_rejected() {
        assert_eq!(parse_geocoding("not json"), Err(WeatherError::BadAnswer));
        assert_eq!(parse_geocoding(r#"{"results":[{"name":"","latitude":0,"longitude":0}]}"#), Err(WeatherError::BadAnswer));
        assert_eq!(parse_geocoding(r#"{"results":[{"name":"X","latitude":91,"longitude":0}]}"#), Err(WeatherError::BadAnswer));
        assert_eq!(parse_geocoding(r#"{"results":[{"name":"X","latitude":0,"longitude":-181}]}"#), Err(WeatherError::BadAnswer));
        assert_eq!(parse_geocoding(r#"{"results":[{"name":"X","latitude":"0","longitude":0}]}"#), Err(WeatherError::BadAnswer));
        assert_eq!(parse_forecast("{}"), Err(WeatherError::BadAnswer));
        assert_eq!(parse_forecast(r#"{"current":{}}"#), Err(WeatherError::BadAnswer));
        assert_eq!(parse_forecast(r#"{"current":{"temperature_2m":1}}"#), Err(WeatherError::BadAnswer));
    }

    #[test]
    fn provider_text_is_sanitised_and_bounded() {
        let body = r#"{"results":[{"name":"  A\u0000B  ","country":"C\u0007","latitude":1,"longitude":2}]}"#;
        let place = parse_geocoding(body).unwrap();
        assert_eq!(place.name, "AB");
        assert_eq!(place.country.as_deref(), Some("C"));
        let long = "x".repeat(500);
        let body = format!(r#"{{"results":[{{"name":"{long}","latitude":1,"longitude":2}}]}}"#);
        assert!(parse_geocoding(&body).unwrap().name.chars().count() <= 80);
    }

    #[test]
    fn paths_encode_the_city_and_use_only_the_current_fields() {
        assert_eq!(geocoding_path("São Paulo"), "/v1/search?name=S%C3%A3o%20Paulo&count=1");
        assert_eq!(
            forecast_path(-12.9711, -38.5108),
            "/v1/forecast?latitude=-12.9711&longitude=-38.5108&current=temperature_2m,apparent_temperature,precipitation,wind_speed_10m"
        );
    }

