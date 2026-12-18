//! User-defined prompt snippets ("skills") for the assistant panel. A skill is just a
//! named text the UI can append to the question; the core only validates and reads them
//! from the settings. Nothing here calls a model.

use serde_json::Value;

pub const MAX_SKILLS: usize = 20;
pub const MAX_NAME_CHARS: usize = 40;
pub const MAX_PROMPT_CHARS: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub prompt: String,
}

/// Trims and checks one skill. The name is a single line, at most 40 characters; the prompt
/// keeps line breaks and tabs, at most 2000 characters.
pub fn clean(name: &str, prompt: &str) -> Result<Skill, &'static str> {
    let name = name.chars().filter(|c| !c.is_control()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err("Dê um nome à skill.");
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err("O nome da skill é longo demais (máx. 40).");
    }
    let prompt: String = prompt
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect();
    let prompt = prompt.trim().to_string();
    if prompt.is_empty() {
        return Err("Escreva o texto da skill.");
    }
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err("O texto da skill é longo demais (máx. 2000).");
    }
    Ok(Skill { name, prompt })
}

/// The valid skills of the `aiSkills` setting, in order, at most `MAX_SKILLS`. Invalid
/// entries are dropped.
pub fn from_settings(settings: &Value) -> Vec<Skill> {
    let Some(list) = settings.get("aiSkills").and_then(Value::as_array) else { return Vec::new() };
    let mut out = Vec::new();
    for item in list {
        if out.len() >= MAX_SKILLS {
            break;
        }
        let (Some(name), Some(prompt)) = (item.get("name").and_then(Value::as_str), item.get("prompt").and_then(Value::as_str)) else { continue };
        if let Ok(skill) = clean(name, prompt) {
            out.push(skill);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_skill_is_trimmed_and_keeps_line_breaks() {
        let s = clean("  Resumir\n  tudo  ", "  Primeira linha\n\tSegunda  \r\nTerceira ").unwrap();
        assert_eq!(s.name, "Resumir tudo");
        assert_eq!(s.prompt, "Primeira linha\n\tSegunda  \nTerceira");
    }

    #[test]
    fn empty_or_too_long_skills_are_refused() {
        assert!(clean("   ", "texto").is_err());
        assert!(clean("nome", " \n\t ").is_err());
        assert!(clean(&"a".repeat(MAX_NAME_CHARS), "texto").is_ok());
        assert!(clean(&"a".repeat(MAX_NAME_CHARS + 1), "texto").is_err());
        assert!(clean("nome", &"b".repeat(MAX_PROMPT_CHARS)).is_ok());
        assert!(clean("nome", &"b".repeat(MAX_PROMPT_CHARS + 1)).is_err());
    }

    #[test]
    fn control_characters_are_removed() {
        let s = clean("no\u{0007}me", "a\u{0001}b\u{0000}c").unwrap();
        assert_eq!(s.name, "nome");
        assert_eq!(s.prompt, "abc");
    }

    #[test]
    fn settings_drop_invalid_entries_and_cap_the_list() {
        assert!(from_settings(&json!({})).is_empty());
        assert!(from_settings(&json!({"aiSkills": "x"})).is_empty());
        let many: Vec<Value> = (0..MAX_SKILLS + 5).map(|i| json!({"name": format!("s{i}"), "prompt": "p"})).collect();
        assert_eq!(from_settings(&json!({"aiSkills": many})).len(), MAX_SKILLS);
        let mixed = json!({"aiSkills": [
            5,
            {"name": "ok", "prompt": "texto"},
            {"name": "", "prompt": "x"},
            {"name": "sem prompt"},
            {"name": " b ", "prompt": "  y  "}
        ]});
        assert_eq!(from_settings(&mixed), vec![
            Skill { name: "ok".into(), prompt: "texto".into() },
            Skill { name: "b".into(), prompt: "y".into() },
        ]);
    }
}
