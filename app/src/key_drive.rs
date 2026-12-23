//! Debug-only key driver for live tests. Compiled only in debug builds.
//!
//! When `GODRI_KEY_DRIVE` names a file, a thread reads new lines from it and
//! sends each one to the event loop. A `key <combo>` line runs the same entry
//! point as a Chromium shortcut (`page_key`). A `text <string>` line runs the
//! same entry point as a typed letter (`on_winit_key`). No shortcut logic lives
//! here: the lines only pick the key and the event loop does the rest.

use std::path::PathBuf;
use std::time::Duration;

use winit::event_loop::EventLoopProxy;
use winit::keyboard::{Key, ModifiersState, NativeKeyCode, PhysicalKey};

use crate::shortcut_keys::KeyPress;
use crate::{Browser, UserEvent};

/// One command read from the drive file.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Key(KeyPress),
    Text(String),
}

/// Starts the poller when the env var is set. Does nothing otherwise.
pub fn start(proxy: EventLoopProxy<UserEvent>) {
    let Some(path) = std::env::var_os("GODRI_KEY_DRIVE").map(PathBuf::from) else {
        return;
    };
    let trace = path.with_extension("trace");
    std::thread::spawn(move || {
        let mut done = 0usize;
        loop {
            std::thread::sleep(Duration::from_millis(50));
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if text.len() < done {
                done = 0;
            }
            let rest = &text[done..];
            let Some(end) = rest.rfind('\n') else {
                continue;
            };
            let fresh = &rest[..=end];
            done += end + 1;
            for line in fresh.lines() {
                trace_line(&trace, &format!("lido: {line}"));
                match parse_line(line) {
                    Some(cmd) => {
                        if proxy.send_event(UserEvent::DebugCommand(cmd)).is_err() {
                            return;
                        }
                    }
                    None if !line.trim().is_empty() => eprintln!("key_drive: linha ignorada: {line}"),
                    None => {}
                }
            }
        }
    });
}

/// Appends one line to the trace file next to the key file (debug builds only).
fn trace_line(trace: &std::path::Path, msg: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(trace) {
        let _ = writeln!(f, "{msg}");
    }
}

/// Parses `key <combo>` or `text <string>`. Anything else is `None`.
pub fn parse_line(line: &str) -> Option<Command> {
    let (verb, rest) = line.trim_end_matches('\r').split_once(' ')?;
    match verb {
        "key" => parse_combo(rest.trim()).map(Command::Key),
        "text" => Some(Command::Text(rest.to_string())),
        _ => None,
    }
}

/// Parses `ctrl+shift+n`, `F2`, `Escape` and so on into a `KeyPress`.
pub fn parse_combo(combo: &str) -> Option<KeyPress> {
    let mut parts: Vec<&str> = combo.split('+').map(str::trim).collect();
    let name = parts.pop()?;
    let mut press = KeyPress { key: static_key(name)?, ctrl: false, shift: false, alt: false };
    for modifier in parts {
        match modifier.to_ascii_lowercase().as_str() {
            "ctrl" => press.ctrl = true,
            "shift" => press.shift = true,
            "alt" => press.alt = true,
            _ => return None,
        }
    }
    Some(press)
}

/// Maps a key name to the DOM `KeyboardEvent.key` value, which must be `'static`.
fn static_key(name: &str) -> Option<&'static str> {
    const NAMED: &[&str] = &[
        "Enter", "Escape", "Tab", "Backspace", "Delete", "Home", "End", "PageUp", "PageDown", "ArrowUp",
        "ArrowDown", "ArrowLeft", "ArrowRight", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10",
        "F11", "F12",
    ];
    if let Some(key) = NAMED.iter().find(|key| key.eq_ignore_ascii_case(name)) {
        return Some(*key);
    }
    const CHARS: &str = "abcdefghijklmnopqrstuvwxyz0123456789";
    let lower = name.to_ascii_lowercase();
    if lower.chars().count() != 1 {
        return None;
    }
    let at = CHARS.find(lower.as_str())?;
    Some(&CHARS[at..at + 1])
}

impl Browser {
    /// Runs one driver command on the event loop thread.
    pub(crate) fn debug_command(&mut self, cmd: Command) {
        let trace = std::env::var_os("GODRI_KEY_DRIVE").map(|p| PathBuf::from(p).with_extension("trace"));
        if let Some(t) = &trace {
            trace_line(t, &format!("aplica: {cmd:?} palette={} findbar={}", self.native.as_ref().is_some_and(|n| n.state.parts.palette.own.open), self.native.as_ref().is_some_and(|n| n.state.parts.findbar.own.open)));
        }
        match cmd {
            Command::Key(press) => self.page_key(&press),
            Command::Text(text) => {
                let Some(native) = self.native.as_mut() else {
                    return;
                };
                let logical = Key::Character(text.as_str().into());
                let act = native.state.on_winit_key(
                    &logical,
                    PhysicalKey::Unidentified(NativeKeyCode::Unidentified),
                    Some(&text),
                    ModifiersState::empty(),
                );
                let _ = self.handle_native_action(act);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modifiers_and_letter() {
        assert_eq!(
            parse_line("key ctrl+shift+N"),
            Some(Command::Key(KeyPress { key: "n", ctrl: true, shift: true, alt: false }))
        );
    }

    #[test]
    fn parses_function_key_without_modifiers() {
        assert_eq!(
            parse_line("key F2"),
            Some(Command::Key(KeyPress { key: "F2", ctrl: false, shift: false, alt: false }))
        );
    }

    #[test]
    fn keeps_text_with_spaces_and_accents() {
        assert_eq!(parse_line("text ação é ã"), Some(Command::Text("ação é ã".to_string())));
    }

    #[test]
    fn rejects_unknown_key_and_modifier() {
        assert_eq!(parse_combo("ctrl+bogus"), None);
        assert_eq!(parse_combo("hyper+t"), None);
        assert_eq!(parse_line("click 1 2"), None);
        assert_eq!(parse_line("text"), None);
    }
}
