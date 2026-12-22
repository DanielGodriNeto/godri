//! Versioned UI state kept in the profile's `settings.json` (issue #29).
//!
//! The UI's old `localStorage` content is migrated once into `uiState` inside
//! `settings.json`; afterwards every change arrives through `ui_state_set` IPC
//! and the UI reads it back from the state snapshot.

use serde_json::{json, Map, Value};

pub const UI_STATE_KEY: &str = "uiState";
pub const UI_STATE_VERSION: u64 = 1;

const DEFAULT_PANEL_W: f64 = 300.0;
const DEFAULT_READER_SIZE: i64 = 3;
const MAX_TYPED: usize = 200;
const MAX_COLLAPSED: usize = 64;
const MAX_THEMES: usize = 100;
const MAX_PALETTE_RECENT: usize = 20;
const MAX_MODS: usize = 100;
const MAX_START_BG_LEN: usize = 4_000_000;
const MAX_CSS_LEN: usize = 32_000;
const MAX_TEXT_LEN: usize = 200;
const MAX_NAME_LEN: usize = 60;
const MAX_THEME_NAME: usize = 40;

const MOD_SETTINGS: &[&str] = &["tabPosition", "stackStyle", "density", "showStatusBar", "panelSide", "theme", "themeStyle", "accent", "autoHideUi"];
const BAD_JSON_KEYS: &[&str] = &["__proto__", "constructor", "prototype"];

/// Every key accepted by `ui_state_set`.
pub const UI_KEYS: &[&str] = &[
    "panel",
    "panelW",
    "collapsed",
    "typed",
    "suggestDismissed",
    "startBg",
    "themes",
    "activeTheme",
    "reader",
    "paletteRecent",
    "mods",
];

/// Old localStorage key -> new UI state key. `true` means the old value was JSON.
const LEGACY_MAP: &[(&str, &str, bool)] = &[
    ("tandem.panel", "panel", true),
    ("tandem.panelW", "panelW", true),
    ("tandem.collapsed", "collapsed", true),
    ("tandem.typed", "typed", true),
    ("tandem.suggestDismissed", "suggestDismissed", true),
    ("godri.startBg", "startBg", false),
    ("godri.themes", "themes", true),
    ("godri.themes.active", "activeTheme", false),
    ("godri.reader", "reader", true),
    ("godri.paletteRecent", "paletteRecent", true),
    ("tandem.mods.v1", "mods", true),
];

/// The empty UI state, already at the current schema version.
pub fn default_ui_state() -> Value {
    json!({
        "version": UI_STATE_VERSION,
        "panel": null,
        "panelW": DEFAULT_PANEL_W,
        "collapsed": [],
        "typed": {},
        "suggestDismissed": false,
        "startBg": null,
        "themes": [],
        "activeTheme": null,
        "reader": { "size": DEFAULT_READER_SIZE, "serif": true },
        "paletteRecent": [],
        "mods": { "enabled": [], "custom": [] },
    })
}

fn text(v: Option<&Value>, max: usize) -> Option<String> {
    let s = v?.as_str()?;
    Some(s.chars().take(max).collect())
}

fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn sanitize_theme(v: &Value) -> Option<Value> {
    let o = v.as_object()?;
    let name: String = o.get("name")?.as_str()?.chars().take(MAX_THEME_NAME).collect();
    let tokens = o.get("tokens")?.as_object()?;
    let defaults = [
        ("background", "#1a1612"),
        ("foreground", "#ece4d8"),
        ("accent", "#e8743b"),
        ("highlight", "#362e24"),
        ("tabBar", "#120f0c"),
        ("panel", "#221d17"),
    ];
    let mut out = Map::new();
    for (key, fallback) in defaults {
        let value = match tokens.get(key) {
            Some(v) => {
                let s = v.as_str()?;
                if !is_hex(s) {
                    return None;
                }
                s.to_ascii_lowercase()
            }
            None => fallback.to_string(),
        };
        out.insert(key.into(), Value::String(value));
    }
    let radius = match tokens.get("radius") {
        Some(v) => {
            let n = v.as_f64()?;
            if !n.is_finite() {
                return None;
            }
            n.round().clamp(0.0, 24.0) as i64
        }
        None => 8,
    };
    out.insert("radius".into(), json!(radius));
    Some(json!({ "name": name, "tokens": out }))
}

fn sanitize_mod(v: &Value) -> Option<Value> {
    let o = v.as_object()?;
    let name = o.get("name")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    let id = o.get("id")?.as_str()?.trim();
    if id.is_empty() || id.len() > 48 || BAD_JSON_KEYS.contains(&id) {
        return None;
    }
    let category = match o.get("category").and_then(Value::as_str) {
        Some(c) if ["Taskbar", "Abas", "Layout", "Tema"].contains(&c) => c,
        _ => "Layout",
    };
    let author = o
        .get("author")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(40).collect::<String>())
        .unwrap_or_else(|| "Comunidade".into());
    let desc: String = o.get("desc").and_then(Value::as_str).unwrap_or("").trim().chars().take(MAX_TEXT_LEN).collect();
    let css: String = o.get("css").and_then(Value::as_str).unwrap_or("").chars().take(MAX_CSS_LEN).collect();
    let mut settings = Map::new();
    if let Some(raw) = o.get("settings").and_then(Value::as_object) {
        for key in MOD_SETTINGS {
            if let Some(value) = raw.get(*key) {
                if value.is_string() || value.is_boolean() || value.is_number() {
                    settings.insert((*key).into(), value.clone());
                }
            }
        }
    }
    Some(json!({
        "id": id.chars().take(48).collect::<String>(),
        "name": name.chars().take(MAX_NAME_LEN).collect::<String>(),
        "category": category,
        "author": author,
        "desc": desc,
        "settings": settings,
        "css": css,
    }))
}

fn sanitize_typed(v: Option<&Value>) -> Value {
    let mut out = Map::new();
    if let Some(map) = v.and_then(Value::as_object) {
        for (key, value) in map {
            if out.len() >= MAX_TYPED {
                break;
            }
            if key.is_empty() || key.len() > 253 {
                continue;
            }
            if let Some(count) = value.as_u64().filter(|n| *n > 0) {
                out.insert(key.clone(), json!(count));
            }
        }
    }
    Value::Object(out)
}

fn sanitize_string_list(v: Option<&Value>, max_items: usize, max_len: usize) -> Value {
    let mut out: Vec<Value> = Vec::new();
    if let Some(items) = v.and_then(Value::as_array) {
        for item in items {
            if out.len() >= max_items {
                break;
            }
            if let Some(s) = item.as_str() {
                let s: String = s.chars().take(max_len).collect();
                if !s.is_empty() && !out.iter().any(|x| x.as_str() == Some(s.as_str())) {
                    out.push(Value::String(s));
                }
            }
        }
    }
    Value::Array(out)
}

/// Normalizes any value into the versioned UI state schema. Unknown fields are
/// dropped and every known field gets a safe fallback.
pub fn sanitize_ui_state(raw: &Value) -> Value {
    let Some(o) = raw.as_object() else { return default_ui_state() };

    let panel = match o.get("panel") {
        Some(Value::String(s)) if !s.is_empty() => Some(Value::String(s.chars().take(64).collect())),
        _ => None,
    };
    let panel_w = o
        .get("panelW")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map(|n| n.clamp(120.0, 1200.0))
        .unwrap_or(DEFAULT_PANEL_W);
    let collapsed = sanitize_string_list(o.get("collapsed"), MAX_COLLAPSED, 64);

    let start_bg = match o.get("startBg").and_then(Value::as_str) {
        Some(s) if s.starts_with("data:image/") && s.len() <= MAX_START_BG_LEN => Some(Value::String(s.to_string())),
        _ => None,
    };
    let themes: Vec<Value> = o
        .get("themes")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(sanitize_theme).take(MAX_THEMES).collect())
        .unwrap_or_default();
    let active_theme = match o.get("activeTheme").and_then(Value::as_str) {
        Some(s) if !s.is_empty() => Some(Value::String(s.chars().take(MAX_THEME_NAME).collect())),
        _ => None,
    };

    let reader_raw = o.get("reader").and_then(Value::as_object);
    let reader_size = reader_raw
        .and_then(|r| r.get("size"))
        .and_then(Value::as_i64)
        .map(|n| n.clamp(0, 4))
        .unwrap_or(DEFAULT_READER_SIZE);
    let reader_serif = reader_raw.and_then(|r| r.get("serif")).and_then(Value::as_bool).unwrap_or(true);

    let palette_recent = sanitize_string_list(o.get("paletteRecent"), MAX_PALETTE_RECENT, 200);

    let mods_raw = o.get("mods").and_then(Value::as_object);
    let mods_enabled = sanitize_string_list(mods_raw.and_then(|m| m.get("enabled")), MAX_MODS, 48);
    let mods_custom: Vec<Value> = mods_raw
        .and_then(|m| m.get("custom"))
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(sanitize_mod).take(MAX_MODS).collect())
        .unwrap_or_default();

    json!({
        "version": UI_STATE_VERSION,
        "panel": panel,
        "panelW": panel_w,
        "collapsed": collapsed,
        "typed": sanitize_typed(o.get("typed")),
        "suggestDismissed": o.get("suggestDismissed").and_then(Value::as_bool).unwrap_or(false),
        "startBg": start_bg,
        "themes": themes,
        "activeTheme": active_theme,
        "reader": { "size": reader_size, "serif": reader_serif },
        "paletteRecent": palette_recent,
        "mods": { "enabled": mods_enabled, "custom": mods_custom },
    })
}

fn is_default_field(state: &Value, key: &str) -> bool {
    let default = default_ui_state();
    state.get(key) == default.get(key)
}

/// Applies a one-time migration of the old localStorage map (`key -> raw
/// string`). Fields the core already has (not at their default) are never
/// overwritten, so a retry after a crash is safe.
pub fn import_legacy(current: &Value, legacy: &Value) -> Value {
    let mut next = sanitize_ui_state(current);
    let Some(legacy) = legacy.as_object() else { return next };
    for (old_key, new_key, is_json) in LEGACY_MAP {
        let Some(raw) = legacy.get(*old_key).and_then(Value::as_str) else { continue };
        if !is_default_field(&next, new_key) {
            continue;
        }
        let decoded = if *is_json {
            match serde_json::from_str::<Value>(raw) {
                Ok(v) => Some(v),
                Err(_) => None,
            }
        } else {
            Some(Value::String(raw.to_string()))
        };
        let Some(decoded) = decoded else { continue };
        if let Some(obj) = next.as_object_mut() {
            obj.insert((*new_key).into(), decoded);
        }
    }
    sanitize_ui_state(&next)
}

/// Sets one key of the UI state from `ui_state_set`. `None` for an unknown key.
pub fn set_key(current: &Value, key: &str, value: Value) -> Option<Value> {
    if !UI_KEYS.contains(&key) {
        return None;
    }
    let mut next = sanitize_ui_state(current);
    if let Some(obj) = next.as_object_mut() {
        obj.insert(key.into(), value);
    }
    Some(sanitize_ui_state(&next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Real-looking values in the exact shape the old UI wrote to localStorage, with anonymized data.
    fn legacy_sample() -> Value {
        let themes = json!([
            {
                "name": "Meu Tema",
                "tokens": {
                    "background": "#101418", "foreground": "#e8e6e0", "accent": "#ff8844",
                    "highlight": "#2a3038", "tabBar": "#0a0d10", "panel": "#181d22", "radius": 10
                }
            }
        ]);
        let mods = json!({
            "enabled": ["taskbar-floating", "meu-mod"],
            "custom": [{
                "id": "meu-mod", "name": "Meu Mod", "category": "Taskbar", "author": "Comunidade",
                "desc": "Teste", "settings": {"density": "compact", "bogus": 1},
                "css": "#toolbar{opacity:.9;}"
            }]
        });
        let bg = "data:image/jpeg;base64,/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAA==";
        json!({
            "tandem.panel": "\"bookmarks\"",
            "tandem.panelW": "340",
            "tandem.collapsed": "[\"history\",\"notes\"]",
            "tandem.typed": "{\"example.com\":3,\"news.example\":1}",
            "tandem.suggestDismissed": "true",
            "godri.startBg": bg,
            "godri.themes": serde_json::to_string(&themes).unwrap(),
            "godri.themes.active": "Meu Tema",
            "godri.reader": "{\"size\":4,\"serif\":false}",
            "godri.paletteRecent": "[\"Ações|Recarregar\",\"Configurações|Aparência\"]",
            "tandem.mods.v1": serde_json::to_string(&mods).unwrap(),
        })
    }

    #[test]
    fn migrates_anonymized_legacy_samples_into_versioned_settings() {
        let legacy = legacy_sample();
        let migrated = import_legacy(&default_ui_state(), &legacy);
        assert_eq!(migrated["version"], 1);
        assert_eq!(migrated["panel"], "bookmarks");
        assert_eq!(migrated["panelW"], 340.0);
        assert_eq!(migrated["collapsed"], json!(["history", "notes"]));
        assert_eq!(migrated["typed"], json!({"example.com": 3, "news.example": 1}));
        assert_eq!(migrated["suggestDismissed"], true);
        assert_eq!(migrated["activeTheme"], "Meu Tema");
        assert_eq!(migrated["reader"], json!({"size": 4, "serif": false}));
        assert_eq!(migrated["paletteRecent"], json!(["Ações|Recarregar", "Configurações|Aparência"]));
        assert_eq!(migrated["themes"][0]["name"], "Meu Tema");
        assert_eq!(migrated["themes"][0]["tokens"]["radius"], 10);
        assert_eq!(migrated["mods"]["enabled"], json!(["taskbar-floating", "meu-mod"]));
        assert_eq!(migrated["mods"]["custom"][0]["settings"], json!({"density": "compact"}));
        assert!(migrated["startBg"].as_str().unwrap().starts_with("data:image/jpeg;base64,"));

        // Writing to settings.json succeeds before the old keys are dropped: the
        // data is still there after the legacy map is gone.
        let dir = std::env::temp_dir().join(format!("godri-settings-io-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut settings = crate::settings::Settings::from_value(json!({"theme": "dark"})).unwrap();
        settings.set_ui_state(&migrated);
        assert!(crate::settings::save_to_checked(&dir, &settings));
        drop(legacy);
        let loaded: Value = crate::store::load_from(&dir, "settings.json").unwrap();
        assert_eq!(loaded["theme"], "dark");
        assert_eq!(loaded["uiState"]["version"], 1);
        assert_eq!(loaded["uiState"]["themes"][0]["name"], "Meu Tema");
        assert_eq!(loaded["uiState"]["panel"], "bookmarks");
        assert!(settings_from_file(&dir).ui_state()["collapsed"].as_array().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn settings_from_file(dir: &Path) -> crate::settings::Settings {
        let value: Value = crate::store::load_from(dir, "settings.json").unwrap();
        crate::settings::Settings::from_value(value).unwrap()
    }

    #[test]
    fn legacy_import_is_idempotent_and_keeps_newer_core_state() {
        let legacy = legacy_sample();
        let first = import_legacy(&default_ui_state(), &legacy);
        let updated = set_key(&first, "panel", json!("notes")).unwrap();
        assert_eq!(updated["panel"], "notes");
        let again = import_legacy(&updated, &legacy);
        assert_eq!(again["panel"], "notes", "newer core value wins");
        assert_eq!(again["themes"][0]["name"], "Meu Tema", "missing defaults are kept");
        assert_eq!(import_legacy(&first, &legacy), first, "second import changes nothing");
    }

    #[test]
    fn legacy_import_ignores_malformed_keys_and_bad_values() {
        let legacy = json!({
            "tandem.panel": "not json",
            "tandem.collapsed": "{\"broken\":true}",
            "tandem.typed": "{\"bad\":-1,\"str\":\"7\"}",
            "godri.startBg": "https://evil.example/x.jpg",
            "godri.themes": "[{\"name\":\"x\",\"tokens\":{\"accent\":\"red\"}}]",
            "tandem.mods.v1": "[]",
            "tandem.unknown": "1",
        });
        let migrated = import_legacy(&default_ui_state(), &legacy);
        assert_eq!(migrated, default_ui_state());
        let typed = import_legacy(&default_ui_state(), &json!({"tandem.typed": "{\"ok\":2,\"bad\":-1,\"str\":\"7\"}"}));
        assert_eq!(typed["typed"], json!({"ok": 2}));
    }

    #[test]
    fn schema_is_versioned_and_clamps_or_drops_bad_fields() {
        let raw = json!({
            "version": 99,
            "panel": "x".repeat(200),
            "panelW": 99999,
            "collapsed": ["a", "a", 4, "b"],
            "typed": {"a.test": 2, "b.test": 0, "__proto__": 3},
            "suggestDismissed": "yes",
            "startBg": "data:image/png;base64,AAAA",
            "themes": [{"name": "ok", "tokens": {"accent": "#ABCDEF", "radius": 99}}],
            "activeTheme": "ok",
            "reader": {"size": 99, "serif": "no"},
            "paletteRecent": ["x", 7],
            "mods": {"enabled": ["a", "a", 3], "custom": [{"id": "m", "name": "M", "css": "x"}]},
            "unknown": true,
        });
        let s = sanitize_ui_state(&raw);
        assert_eq!(s["version"], 1);
        assert_eq!(s["panel"].as_str().unwrap().len(), 64);
        assert_eq!(s["panelW"], 1200.0);
        assert_eq!(s["collapsed"], json!(["a", "b"]));
        assert_eq!(s["typed"], json!({"a.test": 2, "__proto__": 3}));
        assert_eq!(s["suggestDismissed"], false);
        assert_eq!(s["themes"][0]["tokens"]["accent"], "#abcdef");
        assert_eq!(s["themes"][0]["tokens"]["radius"], 24);
        assert_eq!(s["reader"], json!({"size": 4, "serif": true}));
        assert_eq!(s["paletteRecent"], json!(["x"]));
        assert_eq!(s["mods"]["enabled"], json!(["a"]));
        assert!(s.get("unknown").is_none());
        assert_eq!(sanitize_ui_state(&json!("bad")), default_ui_state());
    }

    #[test]
    fn set_key_updates_only_known_keys() {
        let base = default_ui_state();
        let next = set_key(&base, "panelW", json!(420)).unwrap();
        assert_eq!(next["panelW"], 420.0);
        assert_eq!(next["version"], 1);
        assert!(set_key(&base, "evil", json!(1)).is_none());
        let bad = set_key(&base, "startBg", json!("https://evil.example/x.jpg")).unwrap();
        assert!(bad["startBg"].is_null());
    }

    #[test]
    fn ui_configuration_never_uses_localstorage() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui").join("js");
        let mut offenders = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("js") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            if text.contains("localStorage") || text.contains("sessionStorage") {
                let name = path.file_name().unwrap().to_string_lossy().to_string();
                offenders.push(name);
            }
        }
        offenders.sort();
        assert_eq!(offenders, vec!["legacy.js"], "localStorage only in the one-time legacy migration");
        let legacy = std::fs::read_to_string(dir.join("legacy.js")).unwrap();
        assert!(!legacy.contains("setItem"), "migration never writes to localStorage");
    }

}
