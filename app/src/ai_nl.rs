//! A small, deterministic parser for natural-language browser commands (Portuguese and
//! English). It never calls a model: the text is matched against a bounded set of local
//! commands and turned into an executable intent. Anything else is `None`.

#[derive(Clone, Debug, PartialEq)]
pub enum NlIntent {
    NewTab,
    CloseTab,
    Reload,
    Back,
    Forward,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ZoomSet(f64),
    Reader { on: Option<bool> },
    Find { text: String },
    Mute { muted: bool },
    Open { text: String },
}

impl NlIntent {
    pub fn name(&self) -> &'static str {
        match self {
            Self::NewTab => "new_tab",
            Self::CloseTab => "close_tab",
            Self::Reload => "reload",
            Self::Back => "back",
            Self::Forward => "forward",
            Self::ZoomIn => "zoom_in",
            Self::ZoomOut => "zoom_out",
            Self::ZoomReset => "zoom_reset",
            Self::ZoomSet(_) => "zoom_set",
            Self::Reader { .. } => "reader",
            Self::Find { .. } => "find",
            Self::Mute { muted: true } => "mute",
            Self::Mute { muted: false } => "unmute",
            Self::Open { .. } => "open",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::NewTab => "Nova aba.".into(),
            Self::CloseTab => "Aba fechada.".into(),
            Self::Reload => "Recarregando a página.".into(),
            Self::Back => "Voltando.".into(),
            Self::Forward => "Avançando.".into(),
            Self::ZoomIn => "Zoom aumentado.".into(),
            Self::ZoomOut => "Zoom diminuído.".into(),
            Self::ZoomReset => "Zoom padrão.".into(),
            Self::ZoomSet(level) => format!("Zoom em {}%.", (level * 100.0).round() as u32),
            Self::Reader { on: Some(true) } => "Modo leitura ligado.".into(),
            Self::Reader { on: Some(false) } => "Modo leitura desligado.".into(),
            Self::Reader { on: None } => "Modo leitura alternado.".into(),
            Self::Find { text } => format!("Localizando \"{}\" na página.", text.chars().take(60).collect::<String>()),
            Self::Mute { muted: true } => "Aba silenciada.".into(),
            Self::Mute { muted: false } => "Som da aba ativado.".into(),
            Self::Open { text } => format!("Abrindo \"{}\".", text.chars().take(60).collect::<String>()),
        }
    }
}

/// Lowercase without Portuguese accents; one character in, one out.
fn fold(text: &str) -> String {
    text.chars()
        .flat_map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => vec!['a'],
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => vec!['e'],
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => vec!['i'],
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => vec!['o'],
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => vec!['u'],
            'ç' | 'Ç' => vec!['c'],
            _ => c.to_lowercase().collect(),
        })
        .collect()
}

fn same(words: &[String], phrase: &[&str]) -> bool {
    words.len() == phrase.len() && words.iter().zip(phrase).all(|(a, b)| a == b)
}

fn any(words: &[String], phrases: &[&[&str]]) -> bool {
    phrases.iter().any(|p| same(words, p))
}

const LONGEST: usize = 300;
const MAX_ARG: usize = 200;

/// The intent of `text`, or `None` when it is not one of the local commands.
pub fn parse(text: &str) -> Option<NlIntent> {
    let raw = text.trim();
    if raw.is_empty() || raw.chars().count() > LONGEST {
        return None;
    }
    let words: Vec<&str> = raw.split_whitespace().collect();
    let f: Vec<String> = words
        .iter()
        .map(|w| fold(w).trim_matches(|c: char| matches!(c, ',' | '.' | '!' | '?' | ';' | ':' | '"' | '\'')).trim_matches(' ').to_string())
        .filter(|w| !w.is_empty())
        .collect();
    if f.is_empty() {
        return None;
    }
    // Argument text uses the original words; prefixes ignore trailing punctuation only.
    let rest_after = |skip: usize| -> Option<String> {
        let tail = words.get(skip..)?.join(" ");
        let tail = tail.trim().trim_matches(|c: char| matches!(c, '"' | '\'' | '.' | '!' | '?')).trim().to_string();
        (!tail.is_empty() && tail.chars().count() <= MAX_ARG).then_some(tail)
    };

    if any(&f, &[
        &["nova", "aba"], &["abrir", "nova", "aba"], &["abrir", "uma", "nova", "aba"], &["abrir", "aba"],
        &["new", "tab"], &["open", "new", "tab"], &["open", "a", "new", "tab"], &["create", "new", "tab"],
    ]) {
        return Some(NlIntent::NewTab);
    }
    if any(&f, &[
        &["fechar", "aba"], &["fechar", "esta", "aba"], &["fechar", "a", "aba"], &["fechar", "aba", "atual"],
        &["close", "tab"], &["close", "this", "tab"], &["close", "the", "tab"], &["close", "current", "tab"],
    ]) {
        return Some(NlIntent::CloseTab);
    }
    if any(&f, &[
        &["recarregar"], &["recarregar", "pagina"], &["atualizar"], &["atualizar", "pagina"],
        &["reload"], &["reload", "page"], &["refresh"], &["refresh", "page"],
    ]) {
        return Some(NlIntent::Reload);
    }
    if any(&f, &[
        &["voltar"], &["voltar", "pagina"], &["pagina", "anterior"], &["ir", "para", "tras"],
        &["go", "back"], &["back"], &["back", "page"], &["previous", "page"],
    ]) {
        return Some(NlIntent::Back);
    }
    if any(&f, &[
        &["avancar"], &["avancar", "pagina"], &["pagina", "seguinte"], &["proxima", "pagina"], &["ir", "para", "frente"],
        &["go", "forward"], &["forward"], &["forward", "page"], &["next", "page"],
    ]) {
        return Some(NlIntent::Forward);
    }

    // Zoom: reset, in/out, or an explicit percentage.
    if any(&f, &[
        &["zoom", "normal"], &["zoom", "padrao"], &["redefinir", "zoom"], &["restaurar", "zoom"],
        &["reset", "zoom"], &["zoom", "reset"],
    ]) {
        return Some(NlIntent::ZoomReset);
    }
    if any(&f, &[
        &["aumentar", "zoom"], &["zoom", "in"], &["zoom", "mais"], &["mais", "zoom"], &["zoom", "+"],
    ]) {
        return Some(NlIntent::ZoomIn);
    }
    if any(&f, &[
        &["diminuir", "zoom"], &["reduzir", "zoom"], &["zoom", "out"], &["zoom", "menos"], &["menos", "zoom"], &["zoom", "-"],
    ]) {
        return Some(NlIntent::ZoomOut);
    }
    if f.first().is_some_and(|w| w == "zoom") {
        let mut i = 1;
        if f.get(i).is_some_and(|w| matches!(w.as_str(), "para" | "em" | "to" | "a" | "=")) {
            i += 1;
        }
        let token = f.get(i)?;
        let number = token.strip_suffix('%').unwrap_or(token);
        if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        i += 1;
        if token == number && f.get(i).is_some_and(|w| w == "%") {
            i += 1;
        } else if token != number && f.get(i).is_some_and(|w| w == "%") {
            i += 1;
        }
        if i != f.len() {
            return None;
        }
        let percent: u32 = number.parse().ok()?;
        if !(25..=500).contains(&percent) {
            return None;
        }
        return Some(NlIntent::ZoomSet(percent as f64 / 100.0));
    }

    // Reader view: explicit on/off when said, otherwise toggle.
    if any(&f, &[
        &["desativar", "modo", "leitura"], &["fechar", "modo", "leitura"], &["sair", "do", "modo", "leitura"],
        &["sair", "modo", "leitura"], &["close", "reader"], &["exit", "reader"], &["reader", "off"], &["disable", "reader"],
    ]) {
        return Some(NlIntent::Reader { on: Some(false) });
    }
    if any(&f, &[
        &["ativar", "modo", "leitura"], &["abrir", "modo", "leitura"], &["entrar", "modo", "leitura"],
        &["open", "reader"], &["open", "reader", "mode"], &["reader", "on"], &["enable", "reader"], &["enter", "reader"],
    ]) {
        return Some(NlIntent::Reader { on: Some(true) });
    }
    if any(&f, &[
        &["modo", "leitura"], &["modo", "de", "leitura"], &["leitura"], &["reader"], &["reader", "mode"],
        &["toggle", "reader"], &["reader", "view"],
    ]) {
        return Some(NlIntent::Reader { on: None });
    }

    // Find in page.
    for (prefix, skip) in [
        (&["localizar", "na", "pagina"][..], 3usize),
        (&["localizar"][..], 1),
        (&["procurar", "na", "pagina"][..], 3),
        (&["procurar"][..], 1),
        (&["buscar", "na", "pagina"][..], 3),
        (&["find", "in", "page"][..], 3),
        (&["find"][..], 1),
    ] {
        if f.len() >= prefix.len() && f.iter().zip(prefix).all(|(a, b)| a == b) && (prefix.len() == 1 || f.len() > prefix.len()) {
            let text = rest_after(skip)?;
            return Some(NlIntent::Find { text });
        }
    }

    // Open or search for text.
    for (prefix, skip) in [
        (&["abrir"][..], 1usize),
        (&["open"][..], 1),
        (&["navegar", "para"][..], 2),
        (&["navegar"][..], 1),
        (&["ir", "para"][..], 2),
        (&["visitar"][..], 1),
        (&["pesquisar"][..], 1),
        (&["search"][..], 1),
        (&["buscar"][..], 1),
    ] {
        if f.len() > prefix.len() && f.iter().zip(prefix).all(|(a, b)| a == b) {
            let text = rest_after(skip)?;
            return Some(NlIntent::Open { text });
        }
    }

    // Mute last, so "silenciar" with extra words is refused rather than half-read.
    if any(&f, &[
        &["desmutar"], &["desmutar", "aba"], &["tirar", "do", "mudo"], &["tirar", "mudo"], &["ativar", "som"],
        &["ativar", "o", "som"], &["voltar", "o", "som"], &["unmute"], &["unmute", "tab"], &["unmute", "this", "tab"],
        &["sound", "on"],
    ]) {
        return Some(NlIntent::Mute { muted: false });
    }
    if any(&f, &[
        &["silenciar"], &["silenciar", "aba"], &["silenciar", "esta", "aba"], &["silenciar", "a", "aba"],
        &["ativar", "mudo"], &["mute"], &["mute", "tab"], &["mute", "this", "tab"], &["mute", "the", "tab"], &["mute", "audio"],
    ]) {
        return Some(NlIntent::Mute { muted: true });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_each_local_command_in_portuguese_and_english() {
        let cases: &[(&str, NlIntent)] = &[
            ("nova aba", NlIntent::NewTab),
            ("Abrir nova aba!", NlIntent::NewTab),
            ("new tab", NlIntent::NewTab),
            ("open a new tab", NlIntent::NewTab),
            ("fechar aba", NlIntent::CloseTab),
            ("Fechar esta aba.", NlIntent::CloseTab),
            ("close tab", NlIntent::CloseTab),
            ("recarregar", NlIntent::Reload),
            ("Atualizar página", NlIntent::Reload),
            ("reload page", NlIntent::Reload),
            ("voltar", NlIntent::Back),
            ("página anterior", NlIntent::Back),
            ("go back", NlIntent::Back),
            ("avançar", NlIntent::Forward),
            ("página seguinte", NlIntent::Forward),
            ("go forward", NlIntent::Forward),
            ("aumentar zoom", NlIntent::ZoomIn),
            ("zoom in", NlIntent::ZoomIn),
            ("diminuir zoom", NlIntent::ZoomOut),
            ("zoom out", NlIntent::ZoomOut),
            ("zoom normal", NlIntent::ZoomReset),
            ("reset zoom", NlIntent::ZoomReset),
            ("zoom 125%", NlIntent::ZoomSet(1.25)),
            ("zoom para 80%", NlIntent::ZoomSet(0.8)),
            ("zoom to 150", NlIntent::ZoomSet(1.5)),
            ("modo leitura", NlIntent::Reader { on: None }),
            ("reader mode", NlIntent::Reader { on: None }),
            ("ativar modo leitura", NlIntent::Reader { on: Some(true) }),
            ("sair do modo leitura", NlIntent::Reader { on: Some(false) }),
            ("localizar texto", NlIntent::Find { text: "texto".into() }),
            ("localizar na página Agulha", NlIntent::Find { text: "Agulha".into() }),
            ("find in page needle", NlIntent::Find { text: "needle".into() }),
            ("silenciar aba", NlIntent::Mute { muted: true }),
            ("mute tab", NlIntent::Mute { muted: true }),
            ("desmutar", NlIntent::Mute { muted: false }),
            ("unmute tab", NlIntent::Mute { muted: false }),
            ("abrir https://example.com/a", NlIntent::Open { text: "https://example.com/a".into() }),
            ("pesquisar gatos fofos", NlIntent::Open { text: "gatos fofos".into() }),
            ("search rust book", NlIntent::Open { text: "rust book".into() }),
        ];
        for (text, want) in cases {
            assert_eq!(parse(text).as_ref(), Some(want), "{text}");
        }
    }

    #[test]
    fn unknown_or_malformed_text_is_refused() {
        for text in [
            "", "   ", "qual é a capital da França?", "zoom", "zoom xyz%", "zoom 10%", "zoom 900%",
            "aumentar zoom 200%", "fechar", "localizar", "abrir", "silenciar tudo agora",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn intents_have_stable_names_and_messages() {
        assert_eq!(parse("nova aba").unwrap().name(), "new_tab");
        assert_eq!(parse("zoom 125%").unwrap().name(), "zoom_set");
        assert_eq!(parse("desmutar").unwrap().name(), "unmute");
        assert!(parse("zoom 125%").unwrap().message().contains("125%"));
        assert!(parse("localizar agulha").unwrap().message().contains("agulha"));
    }
}
