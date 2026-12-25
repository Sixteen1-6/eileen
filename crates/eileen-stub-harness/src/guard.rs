//! The claude CLI's side of the tier guard (BUILD.md sections 2.5 and 4.7): the `PreToolUse` hook
//! that a session's settings file registers, asked before a tool runs, and what the CLI writes of
//! it.
//!
//! - **What it sends** goes where the settings say, on this computer only, with their headers and
//!   for no longer than their timeout. A header gets only the variables that the hook lists.
//! - **What it writes** are the CLI's `hook_started` and `hook_response`
//!   (`docs/research/fixtures/wp3-approval/stream-events.json`), when it was started with
//!   `--include-hook-events`. The second holds the answer as it came, the guard's words for the
//!   model with it, which the CLI writes nowhere else.
//! - **No answer lets nothing run.** The hook is registered with `onFailure: "block"`, so whatever
//!   goes wrong ends the run.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};

/// The claude CLI's argument that names the session's settings file.
pub(crate) const SETTINGS_ARG: &str = "--settings";

/// The claude CLI's argument that has it write what becomes of its hooks.
pub(crate) const HOOK_EVENTS_ARG: &str = "--include-hook-events";

/// The longest settings file and the longest answer read. Eileen's are a few kilobytes.
const MAX_BYTES: u64 = 1024 * 1024;

/// The hook that a session's calls go through before they run. It holds the session's token, so
/// nothing prints it.
pub(crate) struct Guard {
    address: SocketAddr,
    path: String,
    /// Its lines, with their variables filled in.
    headers: String,
    /// How long it may take to connect, and each read and write.
    within: Duration,
    /// Whether the CLI writes what becomes of its hooks.
    pub(crate) seen: bool,
}

/// A call before it runs.
#[derive(Debug)]
pub(crate) struct Call<'a> {
    /// Its line in the script, which its ids come from.
    pub(crate) line: usize,
    /// The CLI's own session.
    pub(crate) session: Option<&'a str>,
    /// The permission mode that this is in.
    pub(crate) mode: &'a str,
    /// The tool.
    pub(crate) tool: &'a str,
    /// Its input.
    pub(crate) input: &'a Value,
}

/// What the guard said.
#[derive(Debug)]
pub(crate) struct Answer {
    status: u16,
    body: String,
    /// Its decision, unless it leaves the call to the CLI's own rules.
    pub(crate) decision: Option<String>,
}

impl Guard {
    /// The one of a session that the claude CLI's arguments start, if its settings name one.
    pub(crate) fn of_session(args: impl IntoIterator<Item = OsString>) -> Option<Self> {
        let args: Vec<OsString> = args.into_iter().collect();
        let settings = args.iter().skip_while(|arg| *arg != SETTINGS_ARG).nth(1)?;
        let mut text = String::new();
        File::open(settings).ok()?.take(MAX_BYTES).read_to_string(&mut text).ok()?;
        let seen = args.iter().any(|arg| arg == HOOK_EVENTS_ARG);
        Self::of(&serde_json::from_str(&text).ok()?, |name| std::env::var(name).ok(), seen)
    }

    /// The one that `settings` name, if they name any on this computer. `var` gives a variable of
    /// the session.
    fn of(settings: &Value, var: impl Fn(&str) -> Option<String>, seen: bool) -> Option<Self> {
        let hook = settings.pointer("/hooks/PreToolUse/0/hooks/0")?;
        let (address, path) =
            hook.get("url")?.as_str()?.strip_prefix("http://")?.split_once('/')?;
        let address: SocketAddr = address.parse().ok()?;
        let listed = hook.get("allowedEnvVars")?.as_array()?;
        // The CLI leaves one empty that the hook does not list.
        let var = |name: &str| {
            let is_listed = listed.iter().any(|one| one.as_str() == Some(name));
            is_listed.then(|| var(name)).flatten().unwrap_or_default()
        };
        let header = |(name, text): (&String, &Value)| {
            Some(format!("{name}: {}\r\n", expanded(text.as_str()?, var)))
        };
        let guard = Self {
            address,
            path: path.to_owned(),
            headers: hook.get("headers")?.as_object()?.iter().map(header).collect::<Option<_>>()?,
            within: Duration::from_secs(hook.get("timeout")?.as_u64()?),
            seen,
        };
        address.ip().is_loopback().then_some(guard)
    }

    /// What it says about `call`.
    pub(crate) fn asks(&self, call: &Call<'_>) -> io::Result<Answer> {
        let body = json!({
            "session_id": call.session,
            "cwd": std::env::current_dir()?.to_string_lossy(),
            "permission_mode": call.mode,
            "hook_event_name": "PreToolUse",
            "tool_name": call.tool,
            "tool_input": call.input,
            "tool_use_id": format!("toolu_stub_{}", call.line),
        })
        .to_string();
        let request = format!(
            "POST /{} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n{}\r\n{body}",
            self.path,
            self.address,
            body.len(),
            self.headers
        );
        let mut conn = TcpStream::connect_timeout(&self.address, self.within)?;
        conn.set_read_timeout(Some(self.within))?;
        conn.set_write_timeout(Some(self.within))?;
        conn.write_all(request.as_bytes())?;
        let mut answer = String::new();
        conn.take(MAX_BYTES).read_to_string(&mut answer)?;
        Answer::read(&answer).ok_or_else(|| io::ErrorKind::InvalidData.into())
    }
}

impl Answer {
    /// The one in this HTTP response. Eileen's has status 200 and an object for its body.
    fn read(response: &str) -> Option<Self> {
        let (head, body) = response.split_once("\r\n\r\n")?;
        let status = head.split(' ').nth(1)?.parse().ok().filter(|status| *status == 200)?;
        let answer: Value = serde_json::from_str(body).ok().filter(Value::is_object)?;
        let decision = answer.pointer("/hookSpecificOutput/permissionDecision");
        let decision = decision.map(ToString::to_string);
        Some(Self { status, body: body.to_owned(), decision })
    }
}

impl Call<'_> {
    /// What the CLI writes before it asks.
    pub(crate) fn started(&self) -> Value {
        self.event("hook_started", 1)
    }

    /// What it writes of the answer.
    pub(crate) fn response(&self, answer: &Answer) -> Value {
        let mut event = self.event("hook_response", 2);
        let more = json!({
            "output": answer.body,
            "stdout": answer.body,
            "stderr": "",
            "exit_code": answer.status,
            "outcome": "success",
        });
        if let (Value::Object(event), Value::Object(more)) = (&mut event, more) {
            event.extend(more);
        }
        event
    }

    fn event(&self, subtype: &str, number: u8) -> Value {
        let id = |of: u8| format!("00000000-0000-4000-800{of}-{:012}", self.line);
        json!({
            "type": "system",
            "subtype": subtype,
            "hook_id": id(0),
            "hook_name": format!("PreToolUse:{}", self.tool),
            "hook_event": "PreToolUse",
            "uuid": id(number),
            "session_id": self.session,
        })
    }
}

/// `text` with each `$NAME` and `${NAME}` in it filled in.
fn expanded(text: &str, var: impl Fn(&str) -> String) -> String {
    let mut parts = text.split('$');
    let mut filled = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let braced = part.strip_prefix('{').and_then(|part| part.split_once('}'));
        let (name, rest) = braced.unwrap_or_else(|| {
            let is_end = |c: char| !c.is_ascii_alphanumeric() && c != '_';
            part.split_at(part.find(is_end).unwrap_or(part.len()))
        });
        filled.push_str(&var(name));
        filled.push_str(rest);
    }
    filled
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(hook: &Value) -> Value {
        json!({ "hooks": { "PreToolUse": [{ "hooks": [hook] }] } })
    }

    fn hook() -> Value {
        json!({
            "type": "http",
            "url": "http://127.0.0.1:47001/v1/hooks/claude/ws_1/pre-tool-use",
            "timeout": 10,
            "headers": {
                "Authorization": "Bearer $TOKEN",
                "X-Eileen-Session": "${SESSION}.",
                "X-Other": "a$OTHER b",
            },
            "allowedEnvVars": ["TOKEN", "SESSION", "GONE"],
        })
    }

    #[test]
    fn the_settings_say_whom_to_ask_and_with_what() {
        let var = |name: &str| Some(name.to_lowercase());
        let guard = Guard::of(&settings(&hook()), var, true).unwrap();
        assert_eq!(guard.address, "127.0.0.1:47001".parse().unwrap());
        assert_eq!(guard.path, "v1/hooks/claude/ws_1/pre-tool-use");
        assert_eq!(guard.within, Duration::from_secs(10));
        // One that the hook does not list stays empty.
        let headers =
            "Authorization: Bearer token\r\nX-Eileen-Session: session.\r\nX-Other: a b\r\n";
        assert_eq!(guard.headers, headers);

        assert!(Guard::of(&json!({}), var, true).is_none(), "a session without a guard");
        let mut elsewhere = hook();
        elsewhere["url"] = "http://192.0.2.7:80/v1".into();
        assert!(
            Guard::of(&settings(&elsewhere), var, true).is_none(),
            "no other computer is asked"
        );
    }

    #[test]
    fn only_an_object_with_status_200_is_an_answer() {
        let read =
            |status: &str, body: &str| Answer::read(&format!("HTTP/1.1 {status}\r\n\r\n{body}"));
        assert_eq!(read("200 OK", "{}").unwrap().decision, None);
        let asks = r#"{"hookSpecificOutput":{"permissionDecision":"ask"}}"#;
        assert_eq!(read("200 OK", asks).unwrap().decision.as_deref(), Some("\"ask\""));
        // A decision that is none of the CLI's is still one, so nothing runs.
        let odd = r#"{"hookSpecificOutput":{"permissionDecision":null}}"#;
        assert_eq!(read("200 OK", odd).unwrap().decision.as_deref(), Some("null"));
        for (status, body) in
            [("500 Oops", "{}"), ("200 OK", ""), ("200 OK", "[]"), ("200 OK", "yes")]
        {
            assert!(read(status, body).is_none(), "{status} {body}");
        }
        assert!(Answer::read("HTTP/1.1 200 OK\r\n").is_none(), "cut off");
    }
}
