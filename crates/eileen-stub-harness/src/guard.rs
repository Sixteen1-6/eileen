//! The claude CLI's side of the tier guard (BUILD.md sections 2.5 and 4.7): the `PreToolUse` hook
//! that a session's settings file registers, asked before a tool runs, and what the CLI writes of
//! it. But for what is named below it is neither kinder nor stricter than the CLI, by
//! [its page](https://code.claude.com/docs/en/hooks#http-response-handling) and the recorded runs
//! (`docs/research/2026-10-wp3-approval-contract.md`), so that a test sees where Eileen's side is
//! wrong.
//!
//! - **Whom it asks.** The settings must register the hook as `eileen_harness::session` does: for
//!   every tool, with `onFailure: "block"` and nothing more. For any other settings nobody is asked
//!   and the run ends, since the CLI could then let a call run that a test takes for stopped.
//! - **What it sends** goes where the settings say, on this computer only, with their headers. A
//!   header gets only the variables that the hook lists.
//! - **How long.** The hook's timeout is for the whole exchange, however it is spread.
//! - **What is an answer.** A status of 2xx, with the output of such a hook or with nothing, which
//!   decides nothing. All else is a failed hook, and `onFailure` has that let nothing run.
//! - **No decision** is no yes. In the mode `dontAsk` the CLI runs only what `--allowedTools` lists
//!   and denies the rest (recorded as `pr-unlisted-dontAsk`). In its own bypass it runs what that
//!   does not list too ([its page](https://code.claude.com/docs/en/permission-modes)). It has no
//!   tool that `--disallowedTools` names.
//! - **What it writes** are the CLI's `hook_started` and `hook_response`
//!   (`docs/research/fixtures/wp3-approval/stream-events.json`), when it was started with
//!   `--include-hook-events`. The second holds the answer as it came, the guard's words for the
//!   model with it, which the CLI writes nowhere else.
//!
//! # Where it still differs
//!
//! - A call that does not run ends the run. The CLI's model reads why, and its turn goes on. Of a
//!   failed hook the CLI also writes a `hook_response`.
//! - Without being listed, the CLI runs what never needs a permission: a read in the working
//!   folders and a shell command that only reads. Here a tool is listed or denied, and a rule for
//!   some of its calls, as `Bash(git *)`, lists none.
//! - What the CLI keeps back by itself whatever is listed runs here: a write to a path that it
//!   protects, as `.git` or `.claude`, and an `rm` of a home folder or a disk, about which its
//!   bypass asks `--permission-prompt-tool`. So a run that goes on says that the guard stopped
//!   nothing, and never that the CLI would not have.
//! - What else an answer can bring, a changed input or the end of the turn, ends the run.
//! - An answer is read until the guard closes the connection, as it is asked to, and one that comes
//!   in chunks is not read.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use eileen_contracts::ids::MonoTime;
use eileen_stdx::clock::Clock;
use serde_json::{Value, json};

/// The claude CLI's argument that names the session's settings file.
const SETTINGS_ARG: &str = "--settings";

/// The one that has it write what becomes of its hooks.
const HOOK_EVENTS_ARG: &str = "--include-hook-events";

/// The one that says what becomes of a call that no hook decides.
const MODE_ARG: &str = "--permission-mode";

/// The mode that Eileen starts every session in. But for the CLI's own bypass, which a session can
/// enter later, it is the only one whose calls this plays.
pub(crate) const DONT_ASK: &str = "dontAsk";

/// The one that lists the tools that need no permission.
const ALLOWED_ARG: &str = "--allowedTools";

/// The one that names the tools that the session does not have.
const REMOVED_ARG: &str = "--disallowedTools";

/// The longest settings file and the longest answer read. Eileen's are a few kilobytes.
const MAX_BYTES: u64 = 1024 * 1024;

/// The most bytes written at once.
const PART: usize = 16 * 1024;

/// The settings with which the CLI asks fewer hooks, or tells them less. Eileen writes none.
const LIMITS: [&str; 3] = ["disableAllHooks", "allowedHttpHookUrls", "httpHookAllowedEnvVars"];

/// What in an answer can change what becomes of a call or its turn. Eileen's guard writes the first
/// alone.
const DECIDING: [&str; 4] = [
    "/hookSpecificOutput/permissionDecision",
    "/hookSpecificOutput/updatedInput",
    "/decision",
    "/continue",
];

/// The hook that a session's calls go through before they run. It holds the session's token, so
/// nothing prints it.
pub(crate) struct Guard {
    address: SocketAddr,
    path: String,
    /// Its lines, with their variables filled in.
    headers: String,
    /// How long it has for an answer, from the first look for it to the last byte.
    within: Duration,
    /// The tools that need no permission, comma-separated.
    allowed: String,
    /// The tools that the session does not have, in the same way.
    removed: String,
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
    /// The permission mode that it is in.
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

/// Whether `rule`, one of those that `--allowedTools` lists, is for each call of `tool`. The CLI
/// takes a `*` only behind the name of an MCP server
/// ([its page](https://code.claude.com/docs/en/permissions)).
fn is_for(rule: &str, tool: &str) -> bool {
    let Some(start) = rule.strip_suffix('*') else { return rule == tool };
    let server = start.strip_prefix("mcp__").and_then(|rest| rest.split_once("__"));
    server.is_some_and(|(server, _)| !server.is_empty()) && tool.starts_with(start)
}

impl Guard {
    /// The one of a session that the claude CLI's arguments start, or why there is none to ask.
    pub(crate) fn of_session(
        args: impl IntoIterator<Item = OsString>,
    ) -> Result<Self, &'static str> {
        let args: Vec<OsString> = args.into_iter().collect();
        let after = |name: &str| args.iter().skip_while(|arg| *arg != name).nth(1);
        let settings = after(SETTINGS_ARG).ok_or("no settings file names a guard to ask")?;
        if after(MODE_ARG).is_none_or(|mode| mode != DONT_ASK) {
            return Err("the stub plays only sessions that start in the permission mode dontAsk");
        }
        let mut text = String::new();
        let read = File::open(settings)
            .and_then(|file| file.take(MAX_BYTES).read_to_string(&mut text))
            .is_ok();
        let settings = serde_json::from_str(&text).ok().filter(|_| read);
        let settings = settings.ok_or("the session's settings file cannot be read")?;
        let tools = |name: &str| {
            after(name).map(|tools| tools.to_string_lossy().into_owned()).unwrap_or_default()
        };
        let (allowed, removed) = (tools(ALLOWED_ARG), tools(REMOVED_ARG));
        let seen = args.iter().any(|arg| arg == HOOK_EVENTS_ARG);
        let guard = Self::of(&settings, |name| std::env::var(name).ok())?;
        Ok(Self { allowed, removed, seen, ..guard })
    }

    /// The one that `settings` name. `var` gives a variable of the session.
    fn of(settings: &Value, var: impl Fn(&str) -> Option<String>) -> Result<Self, &'static str> {
        let hook = settings.pointer("/hooks/PreToolUse/0/hooks/0");
        let hook = hook.ok_or("no settings file names a guard to ask")?;
        let as_eileen_does = json!([{ "hooks": [{
            "type": "http",
            "url": hook.get("url"),
            "timeout": hook.get("timeout"),
            "headers": hook.get("headers"),
            "allowedEnvVars": hook.get("allowedEnvVars"),
            "onFailure": "block",
        }] }]);
        if settings.pointer("/hooks/PreToolUse") != Some(&as_eileen_does)
            || LIMITS.iter().any(|limit| settings.get(limit).is_some())
        {
            return Err("the session's settings do not register the guard as Eileen's do");
        }
        Self::at(hook, var).ok_or("the session's settings name a guard that the stub cannot ask")
    }

    /// The one that `hook` names, if that is on this computer.
    fn at(hook: &Value, var: impl Fn(&str) -> Option<String>) -> Option<Self> {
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
            allowed: String::new(),
            removed: String::new(),
            seen: false,
        };
        address.ip().is_loopback().then_some(guard)
    }

    /// Whether the CLI runs `tool` when this decides nothing, in its bypass or in the mode
    /// [`DONT_ASK`].
    pub(crate) fn leaves(&self, tool: &str, bypass: bool) -> bool {
        let is_removed = self.removed.split(',').any(|one| one == tool);
        !is_removed && (bypass || self.allowed.split(',').any(|one| is_for(one, tool)))
    }

    /// What it says about `call`, in the time that it has by `clock`.
    pub(crate) fn asks(&self, call: &Call<'_>, clock: &dyn Clock) -> io::Result<Answer> {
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
        let time = Time { clock, start: clock.mono(), within: self.within };
        let answer = time.exchange(self.address, &request).map_err(|error| {
            // What a read or a write that took too long is called differs between systems.
            let is_late = error.kind() == io::ErrorKind::WouldBlock;
            if is_late { io::ErrorKind::TimedOut.into() } else { error }
        })?;
        let failed = || io::Error::new(io::ErrorKind::InvalidData, "no output of a hook");
        Answer::read(&answer).ok_or_else(failed)
    }
}

/// The time that a question to the guard has, from when it began.
struct Time<'a> {
    clock: &'a dyn Clock,
    start: MonoTime,
    within: Duration,
}

impl Time<'_> {
    /// Sends `request` and gives what comes back until the other side closes, as it is asked to.
    fn exchange(self, address: SocketAddr, request: &str) -> io::Result<String> {
        let conn = TcpStream::connect_timeout(&address, self.left()?)?;
        let mut conn = Timed { conn, time: self };
        conn.write_all(request.as_bytes())?;
        let mut answer = String::new();
        conn.take(MAX_BYTES).read_to_string(&mut answer)?;
        Ok(answer)
    }

    fn left(&self) -> io::Result<Duration> {
        let gone = Duration::from_nanos(self.clock.mono().0.saturating_sub(self.start.0));
        let left = self.within.checked_sub(gone).filter(|left| !left.is_zero());
        left.ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}

/// A connection of which each read and write has what is left of the time, and no more.
struct Timed<'a> {
    conn: TcpStream,
    time: Time<'a>,
}

impl io::Read for Timed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.conn.set_read_timeout(Some(self.time.left()?))?;
        self.conn.read(buf)
    }
}

impl io::Write for Timed<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.conn.set_write_timeout(Some(self.time.left()?))?;
        // A system can give the time anew to each wait within a long write.
        self.conn.write(buf.get(..PART).unwrap_or(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.conn.flush()
    }
}

impl Answer {
    /// The one in this HTTP response, if the CLI takes it for one.
    fn read(response: &str) -> Option<Self> {
        let (head, body) = response.split_once("\r\n\r\n")?;
        let status = head.strip_prefix("HTTP/1.")?.split(' ').nth(1)?.parse().ok()?;
        let length = head.lines().find_map(|line| {
            let (name, length) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length").then(|| length.trim().parse().ok())
        });
        // One that was cut off is no empty one.
        let is_whole = length.is_none_or(|length| length == Some(body.len()));
        if !is_whole || !(200..300).contains(&status) {
            return None;
        }
        let answer = if body.is_empty() { json!({}) } else { serde_json::from_str(body).ok()? };
        let output = answer.as_object()?.get("hookSpecificOutput");
        if !output.is_none_or(is_output) {
            return None;
        }
        let decision = DECIDING.iter().find_map(|field| answer.pointer(field));
        let decision = decision.map(ToString::to_string);
        Some(Self { status, body: body.to_owned(), decision })
    }
}

/// Whether the CLI takes `output` for that of a `PreToolUse` hook. It passes over a field that it
/// does not know, a decision in the wrong place too.
fn is_output(output: &Value) -> bool {
    let is_text = |name| output.get(name).is_none_or(Value::is_string);
    let decision = output.get("permissionDecision");
    output.get("hookEventName").is_some_and(|event| event == "PreToolUse")
        && decision.is_none_or(|one| ["allow", "deny", "ask", "defer"].iter().any(|it| one == it))
        && is_text("permissionDecisionReason")
        && is_text("additionalContext")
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
mod tests;
