//! The tier guard as the stub asks it (BUILD.md sections 2.5 and 4.7). The settings file and the
//! environment are the ones that the harness gives a worker's session, so the stub finds the guard
//! by them alone, as the claude CLI does. The guard is a listener here. That Eileen's own writes
//! its answers in this shape is tested where they are written (`eileen-runtime`'s `loopback`).

use std::ffi::OsString;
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

/// The value of `name` among the arguments of `child`.
fn after<'a>(child: &'a mut ChildSpec, name: &str) -> &'a mut OsString {
    child.args.iter_mut().skip_while(|arg| *arg != name).nth(1).unwrap()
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

    // The first call runs, since the guard decided nothing. The second waits for the user, which
    // the stub does not play yet, so it does not run either.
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
        assert!(
            head.starts_with("POST /hooks/pre-tool-use HTTP/1.1\r\nHost: 127.0.0.1:"),
            "{head}"
        );
        assert!(head.contains("\r\nContent-Type: application/json\r\n"), "{head}");
        assert!(head.contains("\r\nAuthorization: Bearer hook-token-for-the-stub\r\n"), "{head}");
        assert!(head.contains(&format!("\r\nX-Eileen-Session: {session}\r\n")), "{head}");
        assert_eq!(body["hook_event_name"], "PreToolUse");
        assert_eq!(body["session_id"], "s1", "the CLI's own session");
        assert_eq!(body["permission_mode"], "dontAsk");
        let cwd = Path::new(body["cwd"].as_str().unwrap());
        assert!(cwd.ends_with(Path::new("run").join(session.to_string()).join("cwd")), "{cwd:?}");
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

/// The CLI takes nothing for no decision, so a guard that says nothing by mistake stops nothing.
#[tokio::test]
async fn an_answer_with_nothing_in_it_lets_a_listed_tool_run() {
    let nothing = ["200 OK\r\nContent-Length: 0", "204 No Content"];
    let nothing = nothing.map(|head| format!("HTTP/1.1 {head}\r\nConnection: close\r\n\r\n"));
    let ((lines, error, code), _) = guarded(&nothing).await;
    let call = ["hook_started", "hook_response"];
    let expected = [&["init"][..], &call, &["> Listed"], &call, &["> Pushed"]].concat();
    assert_eq!(kinds(&lines), expected);
    assert_eq!((error.as_str(), code), ("", Some(0)));
}

/// WP3's approval contract test recorded it as `pr-unlisted-dontAsk`.
#[tokio::test]
async fn a_tool_that_the_session_does_not_list_needs_more_than_no_decision() {
    let other = |child: &mut ChildSpec| *after(child, "--allowedTools") = "Read,Write".into();
    let ((lines, error, code), asked) = guarded_as(&[answer(&json!({}))], other).await;
    assert_eq!(kinds(&lines), ["init", "hook_started", "hook_response"]);
    assert_eq!((code, asked.len()), (Some(1), 1), "asked, and not run");
    assert!(error.contains("line 3") && error.contains("does not list it"), "{error}");
}

#[tokio::test]
async fn a_guard_that_the_cli_could_pass_over_is_not_asked_at_all() {
    type Change = fn(&mut Value);
    let open: Change = |settings| {
        let hook = settings.pointer_mut("/hooks/PreToolUse/0/hooks/0").unwrap();
        hook.as_object_mut().unwrap().remove("onFailure").unwrap();
    };
    let long: Change = |settings| settings["more"] = "x".repeat(1024 * 1024).into();
    let changes = [(open, "do not register the guard"), (long, "settings file cannot be read")];
    for (change, why) in changes {
        let rewrite = |child: &mut ChildSpec| {
            let path = after(child, "--settings");
            let mut settings = serde_json::from_slice(&fs::read(&*path).unwrap()).unwrap();
            change(&mut settings);
            fs::write(path, settings.to_string()).unwrap();
        };
        let ((lines, error, code), _) = guarded_as(&[], rewrite).await;
        assert_eq!((kinds(&lines), code), (vec!["init"], Some(1)), "{why}");
        assert!(error.contains("line 3") && error.contains(why), "{why}: {error}");
    }
}

#[tokio::test]
async fn a_guard_that_gives_no_answer_lets_nothing_run() {
    let busy = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 2\r\n\r\n{}";
    let cut = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n";
    for bad in ["", busy, cut, &format!("{cut}ok")] {
        let ((lines, error, code), _) = guarded(&[bad.to_owned()]).await;
        assert_eq!(kinds(&lines), ["init", "hook_started"], "{bad}");
        assert!(error.contains("line 3") && error.contains("gave no answer"), "{bad}: {error}");
        assert_eq!(code, Some(1), "{bad}");
    }
}
