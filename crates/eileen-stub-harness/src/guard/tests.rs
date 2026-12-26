//! Whom the stand-in asks, how long it waits, and what it takes for an answer.

use std::collections::BTreeSet;
use std::io::{BufRead as _, BufReader, ErrorKind};
use std::net::TcpListener;
use std::sync::mpsc::sync_channel;
use std::thread::JoinHandle;

use eileen_contracts::ids::WallTime;
use eileen_stdx::clock::{ManualClock, system};
use eileen_stdx::thread::spawn_named;

use super::*;
use crate::play::{self, Input, Request};
use crate::{Ending, RunError, load};

/// The lines that the CLI wrote in WP3's approval contract test.
const RECORDED: &str =
    include_str!("../../../../docs/research/fixtures/wp3-approval/stream-events.json");

/// Longer than any test takes, so that only its clock can end it.
const LONG: Duration = Duration::from_secs(60);

fn settings() -> Value {
    json!({ "hooks": { "PreToolUse": [{ "hooks": [{
        "type": "http",
        "url": "http://127.0.0.1:47001/v1/hooks/claude/ws_1/pre-tool-use",
        "timeout": 10,
        "headers": {
            "Authorization": "Bearer $TOKEN",
            "X-Eileen-Session": "${SESSION}.",
            "X-Other": "a$OTHER b",
        },
        "allowedEnvVars": ["TOKEN", "SESSION", "GONE"],
        "onFailure": "block",
    }] }] } })
}

fn guard(settings: &Value) -> Result<Guard, &'static str> {
    Guard::of(settings, |name| Some(name.to_lowercase()))
}

/// A guard that has `within` for an answer, and where it is asked.
fn listening(within: Duration) -> (Guard, TcpListener) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    (Guard { address, within, ..guard(&settings()).unwrap() }, listener)
}

/// Reads one question at `listener`, answers it with `body` and gives what was asked.
fn answering(listener: TcpListener, body: String) -> JoinHandle<Value> {
    let answers = move || {
        let mut conn = BufReader::new(listener.accept().unwrap().0);
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            assert_ne!(conn.read_line(&mut head).unwrap(), 0, "a head cut off: {head}");
        }
        let length = head.lines().find_map(|line| line.strip_prefix("Content-Length: "));
        let mut asked = vec![0; length.unwrap().parse().unwrap()];
        let read = conn.read_exact(&mut asked);
        // The other side can have left at any time.
        let _sent =
            read.and_then(|()| conn.get_mut().write_all(response("200 OK", &body).as_bytes()));
        serde_json::from_slice(&asked).unwrap_or_default()
    };
    spawn_named("guard", answers).unwrap()
}

fn response(status: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n{body}", body.len())
}

const fn call(input: &Value) -> Call<'_> {
    Call { line: 3, session: Some("s1"), mode: DONT_ASK, tool: "Bash", input }
}

#[test]
fn the_settings_say_whom_to_ask_and_with_what() {
    let named = guard(&settings()).unwrap();
    assert_eq!(named.address, "127.0.0.1:47001".parse().unwrap());
    assert_eq!(named.path, "v1/hooks/claude/ws_1/pre-tool-use");
    assert_eq!(named.within, Duration::from_secs(10));
    // One that the hook does not list stays empty.
    let headers = "Authorization: Bearer token\r\nX-Eileen-Session: session.\r\nX-Other: a b\r\n";
    assert_eq!(named.headers, headers);

    let nobody = guard(&json!({})).err();
    assert_eq!(nobody, Some("no settings file names a guard to ask"), "a session without one");
    let mut elsewhere = settings();
    elsewhere["hooks"]["PreToolUse"][0]["hooks"][0]["url"] = "http://192.0.2.7:80/v1".into();
    let elsewhere = guard(&elsewhere).err();
    assert_eq!(elsewhere, Some("the session's settings name a guard that the stub cannot ask"));
}

#[test]
fn a_guard_that_is_not_registered_as_eileens_is_not_asked() {
    const HOOK: &str = "/hooks/PreToolUse/0/hooks/0";
    let refused = Some("the session's settings do not register the guard as Eileen's do");
    let changes = [
        // The CLI runs a call whose hook failed.
        (HOOK, "onFailure", None),
        (HOOK, "onFailure", Some("continue".into())),
        // It does not ask about every call, or asks nobody.
        ("/hooks/PreToolUse/0", "matcher", Some("Write".into())),
        (HOOK, "if", Some("Bash(git *)".into())),
        (HOOK, "type", Some("command".into())),
        ("", "disableAllHooks", Some(true.into())),
        ("", "allowedHttpHookUrls", Some(json!([]))),
        // It leaves the token out.
        ("", "httpHookAllowedEnvVars", Some(json!([]))),
    ];
    for (at, name, value) in changes {
        let mut other = settings();
        let object = other.pointer_mut(at).unwrap().as_object_mut().unwrap();
        let before = object.remove(name);
        object.extend(value.clone().map(|value| (name.to_owned(), value)));
        assert_ne!(before, value, "{name}: a change");
        assert_eq!(guard(&other).err(), refused, "{name}: {value:?}");
    }
    for at in ["/hooks/PreToolUse", "/hooks/PreToolUse/0/hooks"] {
        let mut more = settings();
        let list = more.pointer_mut(at).unwrap().as_array_mut().unwrap();
        list.push(list[0].clone());
        assert_eq!(guard(&more).err(), refused, "two at {at}");
    }
}

#[test]
fn a_session_is_played_only_as_eileen_starts_it() {
    let why = |args: &[&str]| Guard::of_session(args.iter().map(OsString::from)).err();
    let nobody = Some("no settings file names a guard to ask");
    assert_eq!(why(&["--permission-mode", "dontAsk"]), nobody);
    let other_mode = Some("the stub plays only sessions that start in the permission mode dontAsk");
    assert_eq!(why(&["--settings", "none.json"]), other_mode, "the CLI's own is another");
    assert_eq!(why(&["--settings", "none.json", "--permission-mode", "auto"]), other_mode);
    let unread = Some("the session's settings file cannot be read");
    assert_eq!(why(&["--settings", "none.json", "--permission-mode", "dontAsk"]), unread);
}

#[test]
fn a_tool_is_listed_by_its_name_or_by_that_of_its_server() {
    // The CLI skips the last four, since they would list more than anybody named.
    let allowed = "Bash,mcp__eileen__*,Edit(*.rs),Task,W*,mcp__*,mcp____*,*".to_owned();
    let removed = "Task,Agent".to_owned();
    let guard = Guard { allowed, removed, ..guard(&settings()).unwrap() };
    for tool in ["Bash", "mcp__eileen__ask_user"] {
        assert!(guard.leaves(tool, false) && guard.leaves(tool, true), "{tool}");
    }
    for tool in ["BashOutput", "Bas", "mcp__other__ask_user", "mcp____ask_user", "Edit", "Write"] {
        assert!(!guard.leaves(tool, false) && guard.leaves(tool, true), "{tool}");
    }
    for tool in ["Task", "Agent"] {
        assert!(!guard.leaves(tool, false) && !guard.leaves(tool, true), "{tool}");
    }
}

#[test]
fn an_answer_is_what_the_cli_takes_for_one() {
    let read = |status: &str, body: &str| Answer::read(&response(status, body));
    let output = |fields: &str| {
        format!(r#"{{"hookSpecificOutput":{{"hookEventName":"PreToolUse"{fields}}}}}"#)
    };
    let undecided = [
        ("204 No Content", String::new()),
        ("200 OK", String::new()),
        ("200 OK", "{}".to_owned()),
        ("202 Accepted", output("")),
        ("200 OK", output(r#","additionalContext":"words""#)),
        // Not where the CLI looks for one.
        ("200 OK", r#"{"permissionDecision":"deny"}"#.to_owned()),
    ];
    for (status, body) in undecided {
        let answer = read(status, &body).unwrap_or_else(|| panic!("{status} {body}: failed"));
        assert_eq!((answer.decision, answer.body), (None, body), "{status}");
    }
    let decided = [
        (output(r#","permissionDecision":"ask","permissionDecisionReason":"why""#), r#""ask""#),
        (output(r#","permissionDecision":"deny""#), r#""deny""#),
        (output(r#","updatedInput":{}"#), "{}"),
        (r#"{"decision":"block"}"#.to_owned(), r#""block""#),
        (r#"{"continue":false}"#.to_owned(), "false"),
    ];
    for (body, decision) in decided {
        assert_eq!(read("200 OK", &body).unwrap().decision.as_deref(), Some(decision), "{body}");
    }
    let failed = [
        output(r#","permissionDecision":"maybe""#),
        output(r#","permissionDecision":null"#),
        output(r#","permissionDecisionReason":5"#),
        output(r#","additionalContext":5"#),
    ];
    let failed = failed.iter().map(String::as_str).chain([
        r#"{"hookSpecificOutput":{"additionalContext":"words"}}"#,
        r#"{"hookSpecificOutput":{"hookEventName":"PostToolUse"}}"#,
        r#"{"hookSpecificOutput":[]}"#,
        r#"{"hookSpecificOutput":null}"#,
        "[]",
        "null",
        "yes",
    ]);
    for body in failed {
        assert!(read("200 OK", body).is_none(), "{body}");
    }
    for status in ["302 Found", "404 Not Found", "500 Oops", "503 Service Unavailable"] {
        assert!(read(status, "{}").is_none(), "{status}");
    }
    assert!(Answer::read("SIP/2.0 200 OK\r\n\r\n{}").is_none(), "not HTTP");
    assert!(Answer::read("HTTP/1.1 200 OK\r\n\r\n{}").is_some(), "HTTP without a length");
    // A shorter one than it says is not an empty one.
    let mut whole = response("200 OK", "{}");
    for _ in 0..3 {
        whole.pop();
        assert!(Answer::read(&whole).is_none(), "cut off: {whole:?}");
    }
}

/// A clock that goes on by a step at each look, so that a test needs no time.
struct Steps(ManualClock, Duration);

impl Clock for Steps {
    fn mono(&self) -> MonoTime {
        let now = self.0.mono();
        self.0.advance(self.1);
        now
    }

    fn wall(&self) -> WallTime {
        self.0.wall()
    }
}

#[test]
fn the_time_is_for_the_whole_exchange_and_not_for_each_part() {
    let late = Err(ErrorKind::TimedOut);
    // Each part of the last two is well in time, and all of them together are not: the parts of the
    // answer, and those of a long question.
    for (length, step, expected) in
        [(0, LONG / 60, Ok(200)), (0, LONG * 3 / 10, late), (20 * PART, LONG / 20, late)]
    {
        let (guard, listener) = listening(LONG);
        let answering = answering(listener, "{}".to_owned());
        let input = json!({ "content": "x".repeat(length) });
        let answer = guard.asks(&call(&input), &Steps(ManualClock::default(), step));
        answering.join().unwrap();
        let answer = answer.map(|it| it.status).map_err(|error| error.kind());
        assert_eq!(answer, expected, "{length} bytes, {step:?} each");
    }
    let (guard, listener) = listening(LONG);
    let input = json!({});
    let late = guard.asks(&call(&input), &Steps(ManualClock::default(), LONG));
    assert_eq!(late.unwrap_err().kind(), ErrorKind::TimedOut);
    listener.set_nonblocking(true).unwrap();
    let nobody = listener.accept().map(drop).map_err(|error| error.kind());
    assert_eq!(nobody, Err(ErrorKind::WouldBlock), "with no time left nobody is asked");
}

/// The system takes the connection there, and nobody reads it. The longer question is more than
/// most systems keep for such a one, so the stand-in cannot even write it.
#[test]
fn a_guard_that_hangs_is_given_up() {
    for length in [0, 16 * 1024 * 1024] {
        let (guard, _listener) = listening(Duration::from_millis(20));
        let input = json!({ "content": "x".repeat(length) });
        let late = guard.asks(&call(&input), system());
        assert_eq!(late.unwrap_err().kind(), ErrorKind::TimedOut, "{length}");
    }
}

/// Plays one call of a tool that the session does not list, after it was put into `mode`.
fn called_in(mode: &'static str, guard: &Guard) -> Result<Ending, RunError> {
    let script = r#"{"kind":"permission_request","tool_name":"Bash","tool_input":{}}"#;
    let (queue, input) = sync_channel(1);
    let request = Request::SetMode(Some(mode));
    queue.send(Input::Control { request_id: "m1".to_owned(), request }).unwrap();
    drop(queue);
    play::play(&load(script).unwrap(), true, &input, Ok(guard), &mut io::sink())
}

#[test]
fn what_the_guard_leaves_to_the_cli_runs_unlisted_only_in_its_bypass() {
    let asked_in = |mode| {
        let (guard, listener) = listening(LONG);
        let answering = answering(listener, "{}".to_owned());
        let ending = called_in(mode, &guard);
        (ending, answering.join().unwrap()["permission_mode"].take())
    };
    let (ending, mode) = asked_in("bypassPermissions");
    assert!(matches!(ending, Ok(Ending::Played)), "{ending:?}");
    assert_eq!(mode, "bypassPermissions", "the guard hears of it");
    let (ending, mode) = asked_in(DONT_ASK);
    assert!(matches!(ending, Err(RunError::NotListed { line: 1, .. })), "{ending:?}");
    assert_eq!(mode, DONT_ASK);
    // Eileen puts no session into another one, so nobody is asked there.
    let ending = called_in("plan", &guard(&settings()).unwrap());
    assert!(matches!(ending, Err(RunError::NoGuard { line: 1, .. })), "{ending:?}");
}

#[test]
fn an_answer_that_is_too_long_is_none() {
    let most = usize::try_from(MAX_BYTES).unwrap();
    for (length, expected) in [(most - 1024, Ok(200)), (most, Err(ErrorKind::InvalidData))] {
        let (guard, listener) = listening(LONG);
        let answering = answering(listener, json!({ "more": "x".repeat(length) }).to_string());
        let answer = guard.asks(&call(&json!({})), system());
        answering.join().unwrap();
        assert_eq!(answer.map(|it| it.status).map_err(|error| error.kind()), expected, "{length}");
    }
}

/// Their ids are named in the order in which they come, since each run has its own.
#[test]
fn the_lines_about_a_hook_are_the_ones_that_the_cli_wrote() {
    const IDS: [&str; 3] = ["hook_id", "uuid", "session_id"];
    let recorded: Value = serde_json::from_str(RECORDED).unwrap();
    let recorded = ["hook_started", "hook_response"].map(|name| recorded[name].clone());
    let answer = Answer::read(&response("200 OK", recorded[1]["output"].as_str().unwrap()));
    let (answer, input) = (answer.unwrap(), json!({ "command": "touch tier2-asked.txt" }));
    let written = |line| {
        let call = Call { line, session: Some("s1"), mode: DONT_ASK, tool: "Bash", input: &input };
        [call.started(), call.response(&answer)]
    };
    let named = |mut lines: [Value; 2]| {
        let mut seen: Vec<Value> = Vec::new();
        for line in &mut lines {
            for id in IDS {
                let id = &mut line[id];
                let at = seen.iter().position(|one| one == id).unwrap_or(seen.len());
                if at == seen.len() {
                    seen.push(id.clone());
                }
                *id = at.into();
            }
        }
        lines
    };
    assert_eq!(named(written(3)), named(recorded));

    let two = [written(3), written(5)].concat();
    let ids: BTreeSet<&str> = two
        .iter()
        .flat_map(|line| [&line["hook_id"], &line["uuid"]])
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(ids.len(), 6, "one of its own for each hook and for each line: {ids:?}");
    assert!(two.iter().all(|line| line["session_id"] == "s1"), "the CLI's own session: {two:?}");
}
