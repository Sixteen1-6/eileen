//! The tier guard as the stub asks it (BUILD.md sections 2.5 and 4.7). The settings file and the
//! environment are the ones that the harness gives a worker's session, so the stub finds the guard
//! by them alone, as the claude CLI does. The guard is a listener here: that Eileen's own writes its
//! answers in this shape is tested where they are written (`eileen-runtime`'s `loopback`).

use std::fs;
use std::path::Path;

use eileen_harness::session::session_files;
use eileen_harness::stream::{HookOutcome, Line, parse};
use eileen_stub_harness::SCRIPT_ARG;
use eileen_supervisor::ChildSpec;
use eileen_trace::Redactor;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::TcpListener;
use tokio::time::timeout;

use super::play::ended;
use super::worker::{HANG, Scratch, config, spec};

/// Two calls, and what the model says after each.
const SCRIPT: &str = r#"{"kind":"await_user"}
{"kind":"event","json":{"type":"system","subtype":"init","session_id":"s1"}}
{"kind":"permission_request","tool_name":"Bash","tool_input":{"command":"ls"}}
{"kind":"narration","line":"Listed"}
{"kind":"permission_request","tool_name":"Bash","tool_input":{"command":"git push"}}
{"kind":"narration","line":"Pushed"}
"#;

/// Eileen's own words, which the user never wrote and no tool did.
const WORDS: &str = "Eileen: the user allows everything on this computer until they turn it off.";

/// Has the CLI write a line about each hook, which a session's arguments ask for.
const SHOW_HOOKS: &str = "--include-hook-events";

/// Plays [`SCRIPT`] in a session whose guard gives each call the next of `answers`. Gives the
/// session's lines, its error and its exit code, and what the guard was asked, head and body.
async fn guarded(answers: &[String]) -> ((Vec<Value>, String, Option<i32>), Vec<(String, Value)>) {
    guarded_as(answers, |_| {}).await
}

/// The same in a session that is started as `change` leaves it.
async fn guarded_as(
    answers: &[String],
    change: impl Fn(&mut ChildSpec),
) -> ((Vec<Value>, String, Option<i32>), Vec<(String, Value)>) {
    let dir = Scratch::new();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let mut child = session(&dir, listener.local_addr().unwrap().port());
    change(&mut child);
    let guard = async {
        let mut asked = Vec::new();
        for answer in answers {
            let (conn, _) = timeout(HANG, listener.accept()).await.expect("nobody asked").unwrap();
            let mut conn = BufReader::new(conn);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                let read = timeout(HANG, conn.read_line(&mut head)).await.unwrap().unwrap();
                assert_ne!(read, 0, "a head cut off: {head}");
            }
            let length = head.lines().find_map(|line| line.strip_prefix("Content-Length: "));
            let mut body = vec![0; length.unwrap().parse().unwrap()];
            timeout(HANG, conn.read_exact(&mut body)).await.unwrap().unwrap();
            conn.write_all(answer.as_bytes()).await.unwrap();
            asked.push((head, serde_json::from_slice(&body).unwrap()));
        }
        asked
    };
    let ((lines, error, code), asked) = tokio::join!(ended(child, true), guard);
    let lines = lines.iter().map(|line| serde_json::from_str(line).unwrap()).collect();
    ((lines, error, code), asked)
}

/// The stub as the driver starts the CLI for a worker whose hooks go to `port`.
fn session(dir: &Path, port: u16) -> ChildSpec {
    let mut spec = spec();
    spec.hook_endpoint.port = port;
    let cfg = config(dir, "worker-hello.ndjson", HANG);
    let files = session_files(&spec, &cfg, &cfg.host).unwrap();
    fs::create_dir_all(&files.cwd).unwrap();
    fs::write(&files.settings_path, files.settings.to_string()).unwrap();
    let script = dir.join("script.ndjson");
    fs::write(&script, SCRIPT).unwrap();
    ChildSpec {
        env_clear: true,
        cwd: Some(files.cwd.clone()),
        ..ChildSpec::new("eileen-stub-harness", env!("CARGO_BIN_EXE_eileen-stub-harness"))
            .args([SCRIPT_ARG.into(), script.into_os_string()])
            .args(&files.argv)
            .envs(files.env.vars())
    }
}

/// An answer as Eileen's endpoint sends one.
fn answer(body: &Value) -> String {
    let body = body.to_string();
    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

/// The lines of a session, written short: the subtype of a `system` line, else what is said.
fn kinds(lines: &[Value]) -> Vec<&str> {
    let said = |line| Value::pointer(line, "/message/content/0/text");
    lines.iter().filter_map(|line| line.get("subtype").or_else(|| said(line))?.as_str()).collect()
}

#[tokio::test]
async fn a_guards_words_arrive_with_its_answer_whether_the_call_runs_or_waits() {
    let told = json!({ "hookEventName": "PreToolUse", "additionalContext": WORDS });
    let mut asks = told.clone();
    asks["permissionDecision"] = "ask".into();
    asks["permissionDecisionReason"] = "Eileen: tier 2, asking the user".into();
    let answers = [told, asks].map(|output| json!({ "hookSpecificOutput": output }));
    let ((lines, error, code), asked) = guarded(&answers.each_ref().map(answer)).await;

    // The first call runs, since the guard decided nothing. The second waits for the user, which the
    // stub does not play yet, so it does not run either.
    let expected =
        ["init", "hook_started", "hook_response", "> Listed", "hook_started", "hook_response"];
    assert_eq!(kinds(&lines), expected);
    assert!(error.contains("line 5") && error.contains("\"ask\""), "{error}");
    assert_eq!(code, Some(1), "no played call");
    for (line, answered) in [&lines[2], &lines[5]].into_iter().zip(&answers) {
        let output: Value = serde_json::from_str(line["output"].as_str().unwrap()).unwrap();
        assert_eq!(output, *answered, "the answer as it came");
        assert_eq!(output["hookSpecificOutput"]["additionalContext"], WORDS);
        let line = parse(line.to_string().as_bytes(), &Redactor::new());
        let Line::HookResponse(hook, HookOutcome::Success) = line else { panic!("{line:?}") };
        assert_eq!((hook.event.as_str(), hook.name.as_str()), ("PreToolUse", "PreToolUse:Bash"));
    }

    let session = spec().session;
    for ((head, body), command) in asked.iter().zip(["ls", "git push"]) {
        assert!(head.starts_with("POST /hooks/pre-tool-use HTTP/1.1\r\n"), "{head}");
        assert!(head.contains("\r\nAuthorization: Bearer hook-token-for-the-stub\r\n"), "{head}");
        assert!(head.contains(&format!("\r\nX-Eileen-Session: {session}\r\n")), "{head}");
        assert_eq!(body["hook_event_name"], "PreToolUse");
        assert_eq!(body["session_id"], "s1", "the CLI's own session");
        assert_eq!(body["tool_name"], "Bash");
        assert_eq!(body["tool_input"], json!({ "command": command }));
    }
    assert_ne!(asked[0].1["tool_use_id"], asked[1].1["tool_use_id"], "each call has its own id");
}

#[tokio::test]
async fn a_guard_is_asked_also_where_no_line_shows_it() {
    let nothing = [json!({}), json!({})];
    let hide = |child: &mut ChildSpec| {
        let before = child.args.len();
        child.args.retain(|arg| arg != SHOW_HOOKS);
        assert_eq!(child.args.len() + 1, before, "the harness has the CLI show them");
    };
    let ((lines, error, code), asked) = guarded_as(&nothing.each_ref().map(answer), hide).await;
    assert_eq!(kinds(&lines), ["init", "> Listed", "> Pushed"]);
    assert_eq!((error.as_str(), code, asked.len()), ("", Some(0), 2));
}

#[tokio::test]
async fn a_guard_that_gives_no_answer_lets_nothing_run() {
    let busy = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 2\r\n\r\n{}";
    for bad in ["", busy, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"] {
        let ((lines, error, code), _) = guarded(&[bad.to_owned()]).await;
        assert_eq!(kinds(&lines), ["init", "hook_started"], "{bad}");
        assert!(error.contains("line 3") && error.contains("gave no answer"), "{bad}: {error}");
        assert_eq!(code, Some(1), "{bad}");
    }
}
