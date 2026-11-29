//! The automation channel: drives a running app from outside, as its user would.
//!
//! `lunarstorm-debug` listens on the Unix socket named by `LUNARSTORM_AUTOMATION` (no
//! variable, no socket). Each request is one JSON line, each answer one JSON line:
//!
//! | request | answer |
//! |---|---|
//! | `{"op":"forms"}` | `{"ok":true,"forms":[{"name":"Main","ready":true,"title":"…"}]}` |
//! | `{"op":"click","form":"Main","control":"greet"}` | `{"ok":true}` once the element was clicked |
//! | `{"op":"text","form":"Main","control":"greeting"}` | `{"ok":true,"text":"Hello ×1"}` |
//! | `{"op":"type","form":"Main","control":"name","text":"Ada"}` | `{"ok":true}` |
//! | `{"op":"menu","owner":"Main","item":"quitItem"}` | `{"ok":true}` |
//! | `{"op":"close","form":"Main"}` | `{"ok":true}` |
//!
//! `control` names a form control (`[data-name="…"]`, as `vcl.js` renders it); a page
//! of a web-frontend app is addressed with `"selector"` (any CSS selector) instead.
//! A failure is `{"ok":false,"error":"…"}`.
//!
//! Decisions:
//! - **Input goes through the page.** `click` and `type` act on the DOM element inside the
//!   WebView, so the page's own handlers, the shell and the IPC path run exactly as for a
//!   mouse click; `text` reads what the page shows, not the host's mirror. Injecting
//!   envelopes on the host side was dropped: it would skip the page and could pass while
//!   the page is broken.
//! - **Menus and closing go through the host's own handlers** (`on_menu`,
//!   `request_close`): those are native, there is no page to act on.
//! - **Debug binary only.** The feature `automation` is part of the default features, which
//!   `lunarstorm-release` is built without (`--no-default-features`), and only
//!   `src/bin/debug.rs` starts the listener. `lunarstorm-debug --release` (what `lunar run`
//!   opens) has it too, so a built package can be driven.
//! - **Unix sockets only**; on Windows the listener reports that it is unavailable.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

/// The environment variable naming the socket.
pub const VARIABLE: &str = "LUNARSTORM_AUTOMATION";

/// How long one request may wait for the UI thread's answer.
///
/// Decision: long enough for a page that is still loading, short enough that a
/// harness waiting on a dead app fails instead of hanging.
const ANSWER_DEADLINE: Duration = Duration::from_secs(10);

/// One request, parsed.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// The open forms.
    Forms,
    /// Clicks an element of a form's page.
    Click {
        /// The form.
        form: String,
        /// CSS selector of the element.
        selector: String,
    },
    /// Reads the text an element of a form's page shows (`value` for inputs).
    Text {
        /// The form.
        form: String,
        /// CSS selector of the element.
        selector: String,
    },
    /// Types into an input of a form's page: sets its value, then fires `input` and `change`.
    Type {
        /// The form.
        form: String,
        /// CSS selector of the element.
        selector: String,
        /// The new value.
        text: String,
    },
    /// Chooses a menu item, as a click on it does.
    Menu {
        /// The owning form or `@application`.
        owner: String,
        /// The item's name.
        item: String,
    },
    /// Asks a form to close, as its close button does.
    Close {
        /// The form.
        form: String,
    },
}

/// Parses one request line.
///
/// # Arguments
/// * `line` - the JSON text.
///
/// # Returns
/// The request.
///
/// # Errors
/// The line is not JSON, has an unknown `op`, or misses a field the op needs.
pub fn parse(line: &str) -> Result<Request, String> {
    let value: Value = serde_json::from_str(line).map_err(|e| format!("not JSON: {e}"))?;
    let field = |name: &str| value.get(name).and_then(Value::as_str).map(str::to_owned).ok_or(format!("missing \"{name}\""));
    // `control` is a form control's name; `selector` any CSS selector.
    let selector = || match (value.get("control").and_then(Value::as_str), value.get("selector").and_then(Value::as_str)) {
        (Some(control), _) => Ok(format!("[data-name=\"{}\"]", control.replace('\\', "\\\\").replace('"', "\\\""))),
        (None, Some(selector)) => Ok(selector.to_owned()),
        (None, None) => Err(String::from("missing \"control\" or \"selector\"")),
    };
    match value.get("op").and_then(Value::as_str) {
        Some("forms") => Ok(Request::Forms),
        Some("click") => Ok(Request::Click { form: field("form")?, selector: selector()? }),
        Some("text") => Ok(Request::Text { form: field("form")?, selector: selector()? }),
        Some("type") => Ok(Request::Type { form: field("form")?, selector: selector()?, text: field("text")? }),
        Some("menu") => Ok(Request::Menu { owner: field("owner")?, item: field("item")? }),
        Some("close") => Ok(Request::Close { form: field("form")? }),
        Some(other) => Err(format!("unknown op \"{other}\"")),
        None => Err(String::from("missing \"op\"")),
    }
}

/// The script that performs a page request inside the form's WebView.
///
/// # Arguments
/// * `request` - a `Click`, `Text` or `Type` request.
///
/// # Returns
/// A script whose value is the answer as JSON text; `None` for requests the host handles.
pub fn script(request: &Request) -> Option<String> {
    let (selector, action) = match request {
        Request::Click { selector, .. } => (selector, String::from("element.click(); return { ok: true };")),
        Request::Text { selector, .. } => (
            selector,
            String::from("const text = ['INPUT', 'TEXTAREA', 'SELECT'].includes(element.tagName) ? element.value : element.textContent; return { ok: true, text };"),
        ),
        Request::Type { selector, text, .. } => (
            selector,
            format!(
                "element.value = {}; element.dispatchEvent(new Event('input', {{ bubbles: true }})); element.dispatchEvent(new Event('change', {{ bubbles: true }})); return {{ ok: true }};",
                Value::String(text.clone())
            ),
        ),
        _ => return None,
    };
    let quoted = Value::String(selector.clone());
    Some(format!(
        "JSON.stringify((() => {{ const element = document.querySelector({quoted}); if (!element) return {{ ok: false, error: 'no element ' + {quoted} }}; {action} }})())"
    ))
}

/// Turns what a page script returned into the answer.
///
/// # Arguments
/// * `result` - the WebView's result: the script's value as JSON, which is the answer's
///   JSON text as a JSON string (WebViews differ on whether they encode it once or twice).
///
/// # Returns
/// The answer.
pub fn answer_from_script(result: &str) -> Value {
    match serde_json::from_str::<Value>(result) {
        Ok(Value::String(inner)) => serde_json::from_str(&inner).unwrap_or_else(|_| json!({ "ok": false, "error": format!("page answered {inner}") })),
        Ok(value @ Value::Object(_)) => value,
        _ => json!({ "ok": false, "error": format!("page answered {result}") }),
    }
}

/// The socket path from the environment.
///
/// # Returns
/// The path, or `None` when `LUNARSTORM_AUTOMATION` is unset or empty.
pub fn from_env() -> Option<PathBuf> {
    std::env::var_os(VARIABLE).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Listens on `path` and hands each request to `post` on a thread of its own.
///
/// # Arguments
/// * `path` - the socket file; a stale one is replaced.
/// * `post` - hands a request and its reply channel to the UI thread; `false` when the
///   app is gone.
///
/// # Errors
/// The socket cannot be bound (unavailable on this OS, or the path is not writable).
#[cfg(unix)]
pub fn listen(path: &Path, post: impl Fn(Request, Sender<Value>) -> bool + Send + 'static) -> Result<(), String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::thread::Builder::new()
        .name("lunarstorm-automation".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let Ok(reader) = stream.try_clone() else { continue };
                let mut writer = stream;
                for line in BufReader::new(reader).lines() {
                    let Ok(line) = line else { break };
                    let answer = match parse(&line) {
                        Ok(request) => {
                            let (reply, answer) = std::sync::mpsc::channel();
                            if !post(request, reply) {
                                json!({ "ok": false, "error": "the app has quit" })
                            } else {
                                answer.recv_timeout(ANSWER_DEADLINE).unwrap_or_else(|_| json!({ "ok": false, "error": "no answer from the app" }))
                            }
                        }
                        Err(error) => json!({ "ok": false, "error": error }),
                    };
                    if writeln!(writer, "{answer}").is_err() {
                        break;
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Listens on `path` and hands each request to `post`.
///
/// # Errors
/// Always: Unix sockets are not available on this OS.
#[cfg(not(unix))]
pub fn listen(path: &Path, _post: impl Fn(Request, Sender<Value>) -> bool + Send + 'static) -> Result<(), String> {
    Err(format!("{}: the automation channel needs Unix sockets", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_parse_and_a_control_becomes_its_data_name_selector() {
        assert_eq!(parse(r#"{"op":"forms"}"#), Ok(Request::Forms));
        assert_eq!(
            parse(r#"{"op":"click","form":"Main","control":"greet"}"#),
            Ok(Request::Click { form: "Main".into(), selector: "[data-name=\"greet\"]".into() })
        );
        assert_eq!(parse(r##"{"op":"text","form":"Main","selector":"#out"}"##), Ok(Request::Text { form: "Main".into(), selector: "#out".into() }));
        assert_eq!(parse(r#"{"op":"menu","owner":"Main","item":"quit"}"#), Ok(Request::Menu { owner: "Main".into(), item: "quit".into() }));
        assert_eq!(parse(r#"{"op":"close","form":"Main"}"#), Ok(Request::Close { form: "Main".into() }));
    }

    #[test]
    fn bad_requests_are_refused_with_the_reason() {
        assert_eq!(parse("click"), Err(String::from("not JSON: expected value at line 1 column 1")));
        assert_eq!(parse(r#"{"op":"drag"}"#), Err(String::from("unknown op \"drag\"")));
        assert_eq!(parse(r#"{"op":"click","form":"Main"}"#), Err(String::from("missing \"control\" or \"selector\"")));
        assert_eq!(parse(r#"{"op":"type","form":"Main","control":"x"}"#), Err(String::from("missing \"text\"")));
    }

    #[test]
    fn page_scripts_quote_what_they_embed() {
        let typed = script(&Request::Type { form: "Main".into(), selector: "[data-name=\"a\"]".into(), text: "'); alert(1); ('".into() }).unwrap();
        assert!(typed.contains(r#"element.value = "'); alert(1); ('";"#), "{typed}");
        assert!(typed.contains(r#"document.querySelector("[data-name=\"a\"]")"#), "{typed}");
        assert_eq!(script(&Request::Forms), None);
    }

    #[test]
    fn script_results_are_read_whether_encoded_once_or_twice() {
        assert_eq!(answer_from_script(r#""{\"ok\":true,\"text\":\"Hello\"}""#), json!({ "ok": true, "text": "Hello" }));
        assert_eq!(answer_from_script(r#"{"ok":true}"#), json!({ "ok": true }));
        assert_eq!(answer_from_script("null")["ok"], json!(false));
    }

    #[cfg(unix)]
    #[test]
    fn the_socket_answers_each_line_through_the_ui_thread() {
        use std::io::{BufRead, BufReader, Write};
        // Scratch in the repo's .scratch/ (git-ignored); CARGO_TARGET_TMPDIR exists only
        // for integration tests, and a socket path must stay under ~104 bytes.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.scratch/automation");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.canonicalize().unwrap().join("t.sock");
        listen(&path, |request, reply| reply.send(json!({ "ok": true, "seen": format!("{request:?}") })).is_ok()).unwrap();
        let stream = std::os::unix::net::UnixStream::connect(&path).unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut lines = BufReader::new(stream).lines();
        writeln!(writer, r#"{{"op":"forms"}}"#).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap(), json!({ "ok": true, "seen": "Forms" }));
        writeln!(writer, r#"{{"op":"fly"}}"#).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap(), json!({ "ok": false, "error": "unknown op \"fly\"" }));
    }
}
