//! `Godri.exe agent <cmd> [args]`: sends one request to the running browser
//! over the pipe and prints the JSON reply. Exit code 0 when `ok`, else 1.

use std::os::windows::fs::OpenOptionsExt;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::{pipe, token, winsec};

const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_PIPE_BUSY: i32 = 231;
const CONNECT_BUDGET: Duration = Duration::from_secs(5);
const USAGE: &str = "usage: Godri.exe agent <open <url> | tabs | goto <id> <url> | read <id> | click <id> <selector> | \
type <id> <selector> <text> | eval <id> <js> | screenshot <id> <file.png> [--force] | wait <id> <load|selector> [timeout_ms] | \
close <id> | handoff <id> [reason] | status [id]>";

/// Runs the subcommand; returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let (name, rest) = match args.split_first() {
        Some((name, rest)) => (name.as_str(), rest),
        None => return fail("usage", USAGE),
    };
    let request = match build_args(name, rest) {
        Ok(args) => args,
        Err(message) => return fail("usage", message),
    };
    // Without a token file the request still goes out: a Godri with agent mode off answers `disabled`.
    let token = read_token().unwrap_or_default();
    let line = json!({ "token": token, "cmd": name, "args": request }).to_string();
    let reply = match exchange(&line) {
        Ok(reply) => reply,
        Err(code) => return fail(code, "could not reach Godri"),
    };
    println!("{reply}");
    let ok = serde_json::from_str::<Value>(&reply).ok().and_then(|v| v["ok"].as_bool()).unwrap_or(false);
    i32::from(!ok)
}

fn fail(code: &str, detail: &str) -> i32 {
    println!("{}", json!({ "ok": false, "error": code, "detail": detail }));
    1
}

fn read_token() -> Option<String> {
    let text = std::fs::read_to_string(token::path().ok()?).ok()?;
    let text = text.trim().to_string();
    token::is_well_formed(&text).then_some(text)
}

/// Maps command-line words to the `args` object of the protocol.
pub fn build_args(name: &str, rest: &[String]) -> Result<Value, &'static str> {
    let word = |i: usize| rest.get(i).map(String::as_str).ok_or(USAGE);
    let id = |i: usize| word(i)?.parse::<u32>().map_err(|_| "tab id must be a number");
    let args = match name {
        "open" => json!({ "url": word(0)? }),
        "tabs" => json!({}),
        "goto" => json!({ "id": id(0)?, "url": word(1)? }),
        "read" | "close" => json!({ "id": id(0)? }),
        "click" => json!({ "id": id(0)?, "selector": word(1)? }),
        "type" => json!({ "id": id(0)?, "selector": word(1)?, "text": word(2)? }),
        "eval" => json!({ "id": id(0)?, "js": word(1)? }),
        "screenshot" => {
            let file = rest.iter().skip(1).find(|w| w.as_str() != "--force");
            json!({ "id": id(0)?, "file": file, "force": rest.iter().any(|w| w == "--force") })
        }
        "wait" => json!({ "id": id(0)?, "target": word(1)?, "timeout_ms": optional_number(rest.get(2))? }),
        "handoff" => json!({ "id": id(0)?, "reason": (rest.len() > 1).then(|| rest[1..].join(" ")) }),
        "status" => json!({ "id": optional_number(rest.first())? }),
        _ => return Err(USAGE),
    };
    Ok(args)
}

fn optional_number(word: Option<&String>) -> Result<Option<u64>, &'static str> {
    word.map(|w| w.parse::<u64>().map_err(|_| "expected a number")).transpose()
}

const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;

fn connect() -> Result<File, &'static str> {
    let name = pipe::name();
    let started = Instant::now();
    loop {
        // Identification only: whoever serves the pipe cannot act as us.
        match OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(&name) {
            // The token goes out only to a server run by this same user.
            Ok(file) if winsec::server_is_current_user(&file) => return Ok(file),
            Ok(_) => return Err("untrusted_server"),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && started.elapsed() < CONNECT_BUDGET => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND) => return Err("godri_not_running"),
            Err(_) => return Err("pipe_unavailable"),
        }
    }
}

fn exchange(line: &str) -> Result<String, &'static str> {
    let mut file = connect()?;
    let framed = format!("{line}\n");
    file.write_all(framed.as_bytes()).map_err(|_| "pipe_write_failed")?;
    let mut reply = String::new();
    BufReader::new(&file).read_line(&mut reply).map_err(|_| "pipe_read_failed")?;
    if reply.trim().is_empty() {
        return Err("no_reply");
    }
    Ok(reply.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn maps_commands_to_protocol_args() {
        assert_eq!(build_args("open", &words(&["https://a.com"])).unwrap(), json!({ "url": "https://a.com" }));
        assert_eq!(build_args("click", &words(&["3", "#go"])).unwrap(), json!({ "id": 3, "selector": "#go" }));
        assert_eq!(
            build_args("type", &words(&["3", "input", "hi"])).unwrap(),
            json!({ "id": 3, "selector": "input", "text": "hi" })
        );
        assert_eq!(build_args("status", &[]).unwrap(), json!({ "id": null }));
        assert_eq!(build_args("wait", &words(&["2", "load", "500"])).unwrap()["timeout_ms"], 500);
        assert_eq!(build_args("handoff", &words(&["2", "need", "login"])).unwrap()["reason"], "need login");
    }

    #[test]
    fn rejects_missing_or_malformed_arguments() {
        assert!(build_args("read", &[]).is_err());
        assert!(build_args("read", &words(&["abc"])).is_err());
        assert!(build_args("click", &words(&["1"])).is_err());
        assert!(build_args("wait", &words(&["1", "load", "soon"])).is_err());
        assert!(build_args("format", &[]).is_err());
    }
}
