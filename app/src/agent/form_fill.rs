//! Assisted form filling from the local profile (`profile.json` in the Godri
//! profile folder). Only field names ever travel to a model provider, never the
//! values; password, card and document fields are always ignored. Pure matching
//! and filtering: the page side is in `script::form_fields`/`form_fill`.
//!
//! The profile is plain local JSON and refuses identity documents, passwords and
//! payment card data when loaded, saved or sanitized.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::rules::{self, ElementFacts, Sensitive};

/// File inside the Godri profile folder (`%APPDATA%\Godri` by default).
pub const PROFILE_FILE: &str = "profile.json";
/// Longest personal value kept from the profile.
pub const MAX_FIELD_VALUE: usize = 300;
/// Longest profile key kept.
pub const MAX_FIELD_NAME: usize = 60;
/// Most page fields considered in one proposal.
pub const MAX_PAGE_FIELDS: usize = 60;

/// One field found on the page by `script::form_fields`. It carries no value:
/// the page never reports field contents, only names/labels and metadata.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct PageField {
    #[serde(rename = "m")]
    pub marker: String,
    pub tag: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub autocomplete: String,
    pub name: String,
    pub id: String,
    #[serde(rename = "ariaLabel")]
    pub aria_label: String,
    pub placeholder: String,
    pub label: String,
}

/// Local profile: key -> value. Sanitized on load and save; never logged,
/// never serialized into a prompt. No `Debug` for the same reason.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Profile {
    fields: BTreeMap<String, String>,
}

impl Profile {
    /// Parses a profile from JSON and drops sensitive, blank and overlong data.
    pub fn from_json(raw: &str) -> Option<Self> {
        serde_json::from_str::<Self>(raw).ok().map(|p| p.sanitized())
    }

    /// Reads `profile.json` from the active Godri profile folder.
    pub fn load() -> Self {
        crate::store::load::<Self>(PROFILE_FILE).map(|p| p.sanitized()).unwrap_or_default()
    }

    /// Writes the sanitized profile atomically to `profile.json`.
    pub fn save(&self) {
        crate::store::save(PROFILE_FILE, &self.sanitized());
    }

    /// Copy without sensitive keys, blank values, control characters or
    /// overlong entries. Keys are trimmed and lowercased.
    pub fn sanitized(&self) -> Self {
        let mut fields = BTreeMap::new();
        for (key, value) in &self.fields {
            let key = clean_key(key);
            let value = clean_value(value);
            if key.is_empty() || value.is_empty() || key_is_sensitive(&key) {
                continue;
            }
            fields.entry(key).or_insert(value);
        }
        Self { fields }
    }

    /// Value for a stored key (after `sanitized`).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(String::as_str)
    }
}

/// One field proposal shown in the review board: field -> value.
#[derive(Clone, Serialize)]
pub struct ProposalField {
    pub marker: String,
    pub field: String,
    pub value: String,
}

/// What `script::form_fill` writes into one marked field. No `Debug`.
#[derive(Clone)]
pub struct FillValue {
    pub marker: String,
    pub value: String,
}

/// Is this page field a password, card or document field? Decided from its
/// type, `autocomplete` and name/id/label/placeholder through the same rules
/// `type` uses, including a native-realm-independent `ElementFacts` shape.
pub fn sensitive(field: &PageField) -> Option<Sensitive> {
    let facts = ElementFacts {
        found: true,
        tag: field.tag.clone(),
        kind: field.kind.clone(),
        autocomplete: field.autocomplete.clone(),
        name: field.name.clone(),
        id: field.id.clone(),
        aria_label: if field.aria_label.is_empty() { field.label.clone() } else { field.aria_label.clone() },
        placeholder: field.placeholder.clone(),
        editable: true,
        ..Default::default()
    };
    rules::sensitive_kind(&facts)
}

/// Can the assistant fill this element? Text inputs and textareas only; never
/// submit/button/reset/image/file/hidden controls or choice controls.
pub fn fillable(field: &PageField) -> bool {
    let tag = field.tag.to_ascii_lowercase();
    if !(tag.is_empty() || tag == "input" || tag == "textarea") {
        return false;
    }
    if tag != "textarea" {
        let kind = field.kind.to_ascii_lowercase();
        if matches!(
            kind.as_str(),
            "submit" | "button" | "reset" | "image" | "file" | "hidden" | "password" | "checkbox" | "radio" | "range" | "color"
        ) {
            return false;
        }
    }
    let marker = field.marker.trim();
    !marker.is_empty()
        && marker.len() <= 16
        && marker.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Field names/labels only: what may be sent to a model provider so it can
/// suggest which fields to fill. Never includes values or sensitive fields.
pub fn field_names_for_provider(fields: &[PageField]) -> Vec<String> {
    let mut names = Vec::new();
    for field in fields.iter().take(MAX_PAGE_FIELDS) {
        if sensitive(field).is_some() || !fillable(field) {
            continue;
        }
        let name = display_name(field);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// Matches page fields to local profile values, field by field. Sensitive
/// fields, submit/button controls and duplicates are skipped; a field with no
/// matching profile entry is left out (the user can still type it by hand).
pub fn propose(profile: &Profile, fields: &[PageField]) -> Vec<ProposalField> {
    let clean = profile.sanitized();
    let mut by_key: BTreeMap<String, String> = BTreeMap::new();
    for (key, value) in &clean.fields {
        by_key.entry(canonical_of(key)).or_insert_with(|| value.clone());
    }
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for field in fields.iter().take(MAX_PAGE_FIELDS) {
        if sensitive(field).is_some() || !fillable(field) || !seen.insert(field.marker.clone()) {
            continue;
        }
        let Some(value) = candidates(field).iter().find_map(|c| by_key.get(c).cloned()) else { continue };
        out.push(ProposalField { marker: field.marker.clone(), field: display_name(field), value });
    }
    out
}

/// Values to actually write: only the chosen markers, re-derived from the
/// sanitized profile, re-checked against sensitive/submit fields.
pub fn apply_selection(profile: &Profile, fields: &[PageField], chosen: &[String]) -> Vec<FillValue> {
    let wanted: BTreeSet<&str> = chosen.iter().map(String::as_str).collect();
    propose(profile, fields)
        .into_iter()
        .filter(|p| wanted.contains(p.marker.as_str()))
        .map(|p| FillValue { marker: p.marker, value: p.value })
        .collect()
}

fn clean_key(raw: &str) -> String {
    let key: String = raw.chars().filter(|c| !c.is_control()).collect();
    let key = key.trim().to_lowercase();
    key.chars().take(MAX_FIELD_NAME).collect()
}

fn clean_value(raw: &str) -> String {
    let value: String = raw.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let value = value.trim();
    value.chars().take(MAX_FIELD_VALUE).collect()
}

fn key_is_sensitive(key: &str) -> bool {
    let facts = ElementFacts {
        found: true,
        tag: "input".into(),
        kind: "text".into(),
        autocomplete: key.to_string(),
        name: key.to_string(),
        id: key.to_string(),
        editable: true,
        ..Default::default()
    };
    rules::sensitive_kind(&facts).is_some()
}

/// Canonical form of a profile key or page field name: accents/case/separators
/// folded, and common Portuguese/English aliases matched to one key.
fn canonical_of(raw: &str) -> String {
    let folded = rules::fold(raw);
    match folded.as_str() {
        "nome" | "name" | "fullname" | "nomecompleto" | "givenname" | "firstname" | "primeironome" | "seunome"
        | "yourname" | "nomecivil" => "nome".into(),
        "email" | "mail" | "emailaddress" | "correioeletronico" | "seuemail" => "email".into(),
        "telefone" | "phone" | "celular" | "fone" | "tel" | "mobile" | "telefonecelular" | "phonenumber" | "whatsapp" => {
            "telefone".into()
        }
        "endereco" | "address" | "rua" | "street" | "logradouro" | "streetaddress" => "endereco".into(),
        "cidade" | "city" | "municipio" | "localidade" => "cidade".into(),
        "estado" | "state" | "uf" | "provincia" => "estado".into(),
        "cep" | "postalcode" | "zip" | "zipcode" | "codigopostal" => "cep".into(),
        "sobrenome" | "lastname" | "surname" | "familyname" | "apelido" => "sobrenome".into(),
        "empresa" | "company" | "organizacao" | "organization" => "empresa".into(),
        _ => folded,
    }
}

fn candidates(field: &PageField) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |raw: &str| {
        let c = canonical_of(raw);
        if !c.is_empty() && !out.contains(&c) {
            out.push(c);
        }
    };
    push(&field.name);
    push(&field.id);
    push(&field.autocomplete);
    push(&field.label);
    push(&field.aria_label);
    push(&field.placeholder);
    for token in field.autocomplete.split_whitespace() {
        push(token);
    }
    out
}

fn display_name(field: &PageField) -> String {
    let raw = first_non_empty(&[&field.label, &field.aria_label, &field.placeholder, &field.name, &field.id]);
    let clean: String = raw.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let shown: String = clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
    if shown.is_empty() {
        "campo".into()
    } else {
        shown
    }
}

fn first_non_empty(candidates: &[&String]) -> String {
    for raw in candidates {
        let text = raw.trim();
        if !text.is_empty() {
            return text.to_string();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(marker: &str, name: &str, kind: &str, autocomplete: &str) -> PageField {
        PageField {
            marker: marker.into(),
            tag: "input".into(),
            kind: kind.into(),
            autocomplete: autocomplete.into(),
            name: name.into(),
            ..Default::default()
        }
    }

    fn profile(raw: &str) -> Profile {
        Profile::from_json(raw).expect("valid profile JSON")
    }

    fn markers(fields: &[ProposalField]) -> Vec<&str> {
        fields.iter().map(|f| f.marker.as_str()).collect()
    }

    #[test]
    fn profile_keeps_personal_fields_and_drops_sensitive_or_blank_entries() {
        let p = profile(
            r#"{" nome ":" Ana ","email":"ana@exemplo.test","telefone":"+55 81 90000-0000","cidade":"Recife",
                "cpf":"123.456.789-00","cnpj":"00.000.000/0001-00","senha":"hunter2","password":"x",
                "cartao":"4111 1111 1111 1111","card_number":"4111","cc-number":"4111","documento":"RG 1",
                "passaporte":"AB123","rg":"1234567","cargo":"Dev","vazio":"  ","observacao":"ok"}"#,
        );
        assert_eq!(p.get("nome"), Some("Ana"));
        assert_eq!(p.get("email"), Some("ana@exemplo.test"));
        assert_eq!(p.get("telefone"), Some("+55 81 90000-0000"));
        assert_eq!(p.get("cargo"), Some("Dev"));
        for gone in [
            "cpf", "cnpj", "senha", "password", "cartao", "card_number", "cc-number", "documento",
            "passaporte", "rg", "vazio",
        ] {
            assert_eq!(p.get(gone), None, "sensitive/blank key kept: {gone}");
        }
        assert_eq!(p.get("observacao"), Some("ok"));
        let saved = serde_json::to_string(&p).unwrap();
        for secret in ["123.456.789-00", "hunter2", "4111", "AB123", "RG 1"] {
            assert!(!saved.contains(secret), "secret survived sanitize: {secret}");
        }
    }

    #[test]
    fn overlong_or_control_values_are_trimmed() {
        let raw = format!(r#"{{"nome":"{}","email":"a\nb@c.test"}}"#, "x".repeat(500));
        let p = profile(&raw);
        assert_eq!(p.get("nome").unwrap().chars().count(), MAX_FIELD_VALUE);
        assert_eq!(p.get("email"), Some("a b@c.test"));
    }

    #[test]
    fn proposes_values_per_field_and_never_for_sensitive_or_submit_controls() {
        let p = profile(
            r#"{"nome":"Ana","email":"ana@exemplo.test","cidade":"Recife","cpf":"123.456.789-00",
                "cartao":"4111 1111 1111 1111","senha":"hunter2"}"#,
        );
        let fields = vec![
            field("0", "email", "email", "email"),
            field("1", "name", "text", "given-name"),
            field("2", "senha", "password", "current-password"),
            field("3", "cpf", "text", ""),
            field("4", "card", "text", "cc-number"),
            PageField { marker: "5".into(), tag: "input".into(), kind: "submit".into(), name: "email".into(), label: "Enviar".into(), ..Default::default() },
            field("6", "cidade", "text", ""),
            PageField { marker: "7".into(), tag: "button".into(), kind: "button".into(), label: "Enviar".into(), ..Default::default() },
            PageField { marker: "8".into(), tag: "input".into(), kind: "text".into(), autocomplete: "billing cc-csc".into(), name: "codigo".into(), ..Default::default() },
        ];
        let out = propose(&p, &fields);
        assert_eq!(markers(&out), vec!["0", "1", "6"]);
        let json = serde_json::to_string(&out).unwrap();
        for good in ["ana@exemplo.test", "Ana", "Recife"] {
            assert!(json.contains(good), "proposal missing {good}: {json}");
        }
        for secret in ["hunter2", "123.456.789-00", "4111", "Enviar"] {
            assert!(!json.contains(secret), "sensitive/submit leaked: {secret}");
        }
    }

    #[test]
    fn sensitive_field_never_receives_a_value_even_if_chosen() {
        let p = profile(r#"{"email":"ana@exemplo.test","senha":"hunter2","cpf":"123.456.789-00","cartao":"4111 1111 1111 1111"}"#);
        let fields = vec![
            field("0", "senha", "password", "current-password"),
            field("1", "cpf", "text", ""),
            field("2", "cartao", "text", "cc-number"),
            PageField { marker: "3".into(), tag: "input".into(), kind: "text".into(), name: "passaporte".into(), label: "Passaporte".into(), ..Default::default() },
            field("4", "email", "email", "email"),
        ];
        let chosen: Vec<String> = ["0", "1", "2", "3"].iter().map(|s| s.to_string()).collect();
        assert!(apply_selection(&p, &fields, &chosen).is_empty(), "no sensitive field is filled");
        let chosen = vec!["0".to_string(), "4".to_string()];
        let values = apply_selection(&p, &fields, &chosen);
        let got: Vec<&str> = values.iter().map(|v| v.marker.as_str()).collect();
        assert_eq!(got, vec!["4"]);
        assert_eq!(values[0].value, "ana@exemplo.test");
        // Submit controls and unknown markers are never applied either.
        let submit = PageField { marker: "9".into(), tag: "input".into(), kind: "submit".into(), name: "email".into(), ..Default::default() };
        let fields2 = vec![submit, field("10", "email", "email", "email")];
        let selected = vec!["9".to_string(), "10".to_string(), "bogus".to_string()];
        let values = apply_selection(&p, &fields2, &selected);
        let got: Vec<&str> = values.iter().map(|v| v.marker.as_str()).collect();
        assert_eq!(got, vec!["10"], "submit marker never receives a value");
    }

    #[test]
    fn applying_only_writes_the_chosen_fields() {
        let p = profile(r#"{"nome":"Ana","email":"ana@exemplo.test","cidade":"Recife"}"#);
        let fields = vec![
            field("0", "nome", "text", "name"),
            field("1", "email", "email", "email"),
            field("2", "cidade", "text", ""),
        ];
        let chosen = vec!["1".to_string()];
        let values = apply_selection(&p, &fields, &chosen);
        assert_eq!(values.len(), 1);
        assert_eq!(values[0].marker, "1");
        assert_eq!(values[0].value, "ana@exemplo.test");
    }

    #[test]
    fn provider_receives_field_names_only_never_profile_values() {
        let p = profile(r#"{"nome":"Ana","email":"ana@exemplo.test","telefone":"+55 81 90000-0000"}"#);
        let mut email = field("0", "email", "email", "email");
        email.label = "E-mail".into();
        let fields = vec![
            email,
            field("1", "nome", "text", "name"),
            field("2", "senha", "password", "current-password"),
            field("3", "cpf", "text", ""),
            PageField { marker: "4".into(), tag: "input".into(), kind: "submit".into(), label: "Enviar".into(), ..Default::default() },
        ];
        let names = field_names_for_provider(&fields);
        assert_eq!(names, vec!["E-mail", "nome"]);
        let payload = serde_json::to_string(&names).unwrap();
        for value in ["Ana", "ana@exemplo.test", "90000"] {
            assert!(!payload.contains(value), "profile value sent to provider: {value}");
        }
        assert!(!payload.contains("senha") && !payload.contains("cpf") && !payload.contains("Enviar"));
        let _ = p; // profile is not an input to the provider payload at all
    }

    #[test]
    fn duplicate_markers_are_only_proposed_once() {
        let p = profile(r#"{"nome":"Ana","cidade":"Recife"}"#);
        let fields = vec![field("0", "nome", "text", ""), field("0", "cidade", "text", "")];
        let out = propose(&p, &fields);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].field, "nome");
    }

    #[test]
    fn profile_load_path_is_the_godri_profile_file() {
        assert_eq!(PROFILE_FILE, "profile.json");
    }
}
