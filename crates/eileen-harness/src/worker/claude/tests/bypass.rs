//! The CLI's own bypass, as the driver enters and leaves it for the user's bypass mode (BUILD.md
//! section 2.20): no caller hears that a session is out of it unless the CLI said so.

use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::harness::{WorkerCmd, WorkerEvent, WorkerRefusal};
use eileen_contracts::ids::WorkerSessionId;
use eileen_trace::test_support::capture;
use eileen_trace::{Redactor, names};
use serde_json::{Value, json};
use tokio::time::{self, Instant, timeout};

use super::{
    ACCOUNT_EMAIL, HANG, START, control_error, control_reply, driving, eileen_at, init,
    quiet_process, ready_against, ready_under, runtime, session_of, worker_with,
};
use crate::stream::control::MAX_OPEN_REQUESTS;
use crate::stream::{Init, Line, parse};
use crate::worker::claude::control::{MODE_DEADLINE, Modes};
use crate::worker::claude::{Asked, ClaudeSession, Output, start_failed};
use crate::{ClaudeWorker, DriverError, WorkerDriver as _};

/// The CLI's own bypass and `dontAsk`, as a reply and a `system/init` name them.
const BYPASS: &str = "bypassPermissions";
const DONT_ASK: &str = "dontAsk";

/// A running session that started under the mode, and so is in the CLI's bypass.
fn in_bypass() -> ClaudeSession {
    let mut cli = driving(quiet_process());
    cli.session.as_mut().unwrap().modes = Modes::ready(true);
    cli
}

/// What the CLI answers the request for a mode numbered `n` with.
fn names(n: u32, mode: &str) -> String {
    control_reply(&format!("eileen_{n}"), &json!({ "mode": mode }))
}

/// The CLI's refusal of the request numbered `n`, in words that quote the account.
fn refuses(n: u32) -> String {
    control_error(&format!("eileen_{n}"), &format!("not for {ACCOUNT_EMAIL}"))
}

/// What the driver tells of the CLI's `line`: whether the session is in the bypass, or nothing.
async fn told(cli: &mut ClaudeSession, line: &str) -> Option<bool> {
    match cli.on_line(parse(line.as_bytes(), &Redactor::new())).await {
        None => None,
        Some(Output::Bypass(on)) => Some(on),
        Some(Output::Line(line)) => panic!("passed on: {line:?}"),
        Some(Output::Service(news)) => panic!("told of a call: {news:?}"),
        Some(Output::Plan(usage)) => panic!("told of the plan: {usage:?}"),
        Some(Output::Refused(_) | Output::Exited { .. }) => panic!("not of a line"),
    }
}

/// Moves the clock on by `time`. It runs again after, for the processes' own waits.
async fn later(time: Duration) {
    time::pause();
    time::advance(time).await;
    time::resume();
}

/// Checks that the session ended because its mode is not known, with `fault`, and that nothing
/// else is told of it.
async fn assert_ended(cli: &mut ClaudeSession, fault: DriverError, what: &str) {
    let redactor = Redactor::new();
    let refused = timeout(HANG, cli.next(&redactor, None)).await.unwrap();
    let Some(Output::Refused(reason)) = refused else { panic!("{what}: a refusal first") };
    assert_eq!(reason, WorkerRefusal::PermissionMode, "{what}");
    let exited = timeout(HANG, cli.next(&redactor, None)).await.unwrap();
    let Some(Output::Exited { fault: why, .. }) = exited else { panic!("{what}: then its exit") };
    assert_eq!(why, Some(fault), "{what}");
    assert!(timeout(HANG, cli.next(&redactor, None)).await.unwrap().is_none(), "{what}: no more");
}

/// A `system/init` that names `mode`, or none.
fn init_in(mode: Option<&str>) -> Init {
    Init { permission_mode: mode.map(str::to_owned), ..init("connected", None) }
}

/// What a session that starts under the mode is asked before its job, in order.
const ASKED: [&str; 3] = ["initialize", "mcp_status", "set_permission_mode bypassPermissions"];

/// The CLI's answers to all of [`ASKED`] but the last.
fn connected() -> [String; 2] {
    [
        control_reply("eileen_ready_1", &json!({})),
        control_reply("eileen_ready_2", &eileen_at("connected")),
    ]
}

#[test]
fn a_session_under_the_mode_is_ready_only_once_the_cli_says_it_is_in_its_bypass() {
    let before = connected();
    let answered = |answer: String| [before.as_slice(), &[answer]].concat();
    let says = |response: &Value| answered(control_reply("eileen_ready_3", response));

    let exchange = ready_under(true, &says(&json!({ "mode": BYPASS })));
    assert!(matches!(exchange.ready, Ok(())), "ready: {exchange:?}");
    assert_eq!(exchange.asked, ASKED, "asked for last, when Eileen is connected");

    // One that names another mode, or none as an old CLI does, may be anywhere.
    for response in [json!({ "mode": DONT_ASK }), json!({ "mode": "plan" }), json!({}), Value::Null]
    {
        let exchange = ready_under(true, &says(&response));
        let Err(Asked::Failed(refused)) = exchange.ready else { panic!("{exchange:?}") };
        assert_eq!(refused, DriverError::PermissionMode, "{response}");
        assert_eq!(exchange.asked, ASKED, "{response}: never asked again");
    }
    let refusal = format!("not for {ACCOUNT_EMAIL}");
    let exchange = ready_under(true, &answered(control_error("eileen_ready_3", &refusal)));
    let Err(Asked::Failed(refused)) = &exchange.ready else { panic!("{exchange:?}") };
    assert_eq!(*refused, DriverError::ControlRefused { request: "set_permission_mode" });
    assert!(!refused.to_string().contains(ACCOUNT_EMAIL), "in none of the CLI's words");
    assert!(!exchange.leaked, "nor in a log");

    let exchange = ready_against(&before);
    assert!(matches!(exchange.ready, Ok(())), "ready: {exchange:?}");
    assert_eq!(exchange.asked, ["initialize", "mcp_status"], "outside the mode it is not asked");
}

/// It would otherwise hold its start for ever.
#[test]
fn a_cli_that_says_nothing_to_the_bypass_misses_the_deadline_of_its_start() {
    let exchange = ready_under(true, &connected());
    let Err(Asked::Failed(missed)) = &exchange.ready else { panic!("{exchange:?}") };
    assert_eq!(*missed, DriverError::ReadyDeadline { secs: START.as_secs() });
    assert_eq!(exchange.asked, ASKED, "that was the only answer missing");
    assert_eq!(exchange.waited, START, "the one deadline for all of them");
}

/// Like a session that is refused while it runs.
#[test]
fn a_start_whose_cli_is_not_in_its_bypass_is_logged_as_refused() {
    for (error, refused) in [
        (DriverError::PermissionMode, true),
        (DriverError::ControlRefused { request: "set_permission_mode" }, true),
        (DriverError::ControlRefused { request: "initialize" }, false),
        (DriverError::ReadyDeadline { secs: 120 }, false),
    ] {
        let id = WorkerSessionId::from_parts(1_700_000_000_000, 21);
        let (given, logs) = capture(|| start_failed(id, error));
        assert_eq!(given, error, "it goes back to the caller");
        let counts =
            [names::WORKER_REFUSED, names::WORKER_FAULT].map(|name| logs.events_named(name).len());
        assert_eq!(counts, if refused { [1, 0] } else { [0, 1] }, "{error}");
    }
}

#[test]
fn a_running_session_leaves_the_bypass_and_enters_it_again_as_the_cli_says() {
    let another = "a request for a permission mode was not answered with that mode";
    let ((), captured) = capture(|| {
        runtime().block_on(async {
            let mut cli = in_bypass();
            assert_eq!(cli.may_bypass(), Ok(true), "it was started so that it may");
            cli.set_bypass(false).await.unwrap();
            assert_eq!(told(&mut cli, &names(1, DONT_ASK)).await, Some(false), "it is back");
            cli.set_bypass(true).await.unwrap();
            assert_eq!(told(&mut cli, &names(2, BYPASS)).await, Some(true), "it is in it again");
            cli.kill().await;
        });
    });
    assert!(!format!("{captured:?}").contains(another), "it was asked for the mode it took");

    let ((), captured) = capture(|| {
        runtime().block_on(async {
            let mut cli = in_bypass();
            // What the CLI names counts, not what it was asked for: a policy can forbid it.
            cli.set_bypass(true).await.unwrap();
            assert_eq!(told(&mut cli, &names(1, DONT_ASK)).await, Some(false), "not in it");
            assert_eq!(told(&mut cli, &names(1, BYPASS)).await, None, "no request is open");
            assert!(cli.running(), "and goes on");
            cli.kill().await;
        });
    });
    assert!(format!("{captured:?}").contains(another), "the log says why");
}

#[test]
fn a_refusal_to_enter_the_bypass_leaves_the_session_as_it_was_and_says_so() {
    let ((), captured) = capture(|| {
        runtime().block_on(async {
            let mut cli = in_bypass();
            cli.set_bypass(false).await.unwrap();
            assert_eq!(told(&mut cli, &names(1, DONT_ASK)).await, Some(false), "out of it");
            cli.set_bypass(true).await.unwrap();
            assert_eq!(told(&mut cli, &refuses(2)).await, Some(false), "it stays out of it");
            let line = Line::Init(Box::new(init_in(Some(DONT_ASK))));
            assert!(cli.on_line(line).await.is_some(), "and works on, where it is to be");
            assert!(cli.running(), "not ended");
            cli.kill().await;
        });
    });
    let logged = format!("{captured:?}");
    assert!(logged.contains("a request for a permission mode was answered with an error"));
    assert!(!logged.contains(ACCOUNT_EMAIL), "in none of the CLI's words");
}

#[test]
fn a_session_that_is_not_known_to_be_back_is_ended_and_never_said_to_be() {
    runtime().block_on(async {
        let unnamed = control_reply("eileen_1", &json!({}));
        for (on, reply, what) in [
            (false, refuses(1), "refused"),
            (false, names(1, BYPASS), "still in it"),
            (false, names(1, "plan"), "in another mode"),
            (false, unnamed.clone(), "no mode named"),
            // Told to enter, it may be anywhere too.
            (true, names(1, "plan"), "another mode in place of the bypass"),
            (true, unnamed, "no mode named in place of the bypass"),
        ] {
            let mut cli = in_bypass();
            cli.set_bypass(on).await.unwrap();
            assert_eq!(told(&mut cli, &reply).await, None, "{what}: nothing is said of it");
            assert_ended(&mut cli, DriverError::PermissionMode, what).await;
        }
    });
}

/// It has 30 s (section 3.3.8).
#[test]
fn a_cli_that_does_not_answer_for_its_mode_in_time_is_ended() {
    runtime().block_on(async {
        let has = Duration::from_secs(30);
        let due = |cli: &ClaudeSession| cli.session.as_ref().unwrap().requests.mode_by();
        for on in [false, true] {
            let mut cli = in_bypass();
            let before = Instant::now();
            cli.set_bypass(on).await.unwrap();
            let by = due(&cli).unwrap();
            assert!((before + has..=Instant::now() + has).contains(&by), "no more and no less");
            later(has / 2).await;
            cli.set_bypass(on).await.unwrap();
            assert_eq!(due(&cli), Some(by), "a second request does not put that off");
            later(has / 2 + Duration::from_secs(1)).await;
            let silent = DriverError::ControlDeadline { request: "set_permission_mode" };
            assert_ended(&mut cli, silent, "no answer").await;
        }
    });
}

#[test]
fn the_first_of_two_deadlines_ends_the_session() {
    runtime().block_on(async {
        let redactor = Redactor::new();
        for (turn, reason) in [
            (MODE_DEADLINE / 2, WorkerRefusal::TimedOut),
            (MODE_DEADLINE * 2, WorkerRefusal::PermissionMode),
        ] {
            let mut cli = in_bypass();
            cli.set_bypass(false).await.unwrap();
            let until = Instant::now() + turn;
            later(MODE_DEADLINE * 3).await;
            let first = timeout(HANG, cli.next(&redactor, Some(until))).await.unwrap();
            let Some(Output::Refused(refused)) = first else { panic!("refused") };
            assert_eq!(refused, reason, "the turn had {turn:?}");
            cli.kill().await;
        }
    });
}

#[test]
fn the_last_request_that_the_cli_carried_out_says_where_the_session_is() {
    runtime().block_on(async {
        // What a session in the bypass is asked, and each answer with what is told of it.
        for (asked, answers) in [
            (vec![false, true], vec![(names(1, DONT_ASK), None), (names(2, BYPASS), Some(true))]),
            (
                vec![false, true, false],
                vec![
                    (names(1, DONT_ASK), None),
                    (names(2, BYPASS), None),
                    (names(3, DONT_ASK), Some(false)),
                ],
            ),
            // A refusal changes nothing, before one that is carried out, after it, or alone.
            (vec![false, false], vec![(refuses(1), None), (names(2, DONT_ASK), Some(false))]),
            (vec![false, true], vec![(names(1, DONT_ASK), None), (refuses(2), Some(false))]),
            (vec![false, true], vec![(refuses(1), None), (refuses(2), Some(true))]),
            // An answer to the first that comes after the second's says where the session was.
            (vec![true, false], vec![(names(2, DONT_ASK), Some(false)), (names(1, BYPASS), None)]),
            (vec![false, true], vec![(names(2, BYPASS), Some(true)), (names(1, DONT_ASK), None)]),
        ] {
            let mut cli = in_bypass();
            for on in &asked {
                cli.set_bypass(*on).await.unwrap();
            }
            for (answer, says) in answers {
                assert_eq!(told(&mut cli, &answer).await, says, "{asked:?}: {answer}");
            }
            assert!(cli.running(), "{asked:?}: it goes on");
            cli.kill().await;
        }
    });
}

/// Nobody knows what its CLI lets through until it answers the later request.
#[test]
fn an_answer_that_names_neither_mode_ends_the_session_whatever_was_asked_since() {
    runtime().block_on(async {
        for on in [false, true] {
            for answer in [names(1, "plan"), control_reply("eileen_1", &json!({}))] {
                let mut cli = in_bypass();
                cli.set_bypass(!on).await.unwrap();
                cli.set_bypass(on).await.unwrap();
                assert_eq!(told(&mut cli, &answer).await, None, "nothing is said of {answer}");
                assert_ended(&mut cli, DriverError::PermissionMode, &answer).await;
            }
        }
    });
}

#[test]
fn a_cli_with_every_request_for_a_mode_unanswered_is_ended() {
    runtime().block_on(async {
        let mut cli = in_bypass();
        for n in 0..MAX_OPEN_REQUESTS {
            cli.set_bypass(n % 2 == 0).await.unwrap();
        }
        assert_eq!(cli.set_bypass(false).await, Err(DriverError::PermissionMode), "one more");
        assert_ended(&mut cli, DriverError::PermissionMode, "too many").await;
    });
}

#[test]
fn an_init_in_another_mode_than_the_session_is_to_be_in_ends_it() {
    // Whether it started under the mode, what it was asked since and has not answered, the mode
    // its first init names, the one its second names, and which of the two ends it.
    let cases = [
        (false, None, Some(DONT_ASK), Some(DONT_ASK), None),
        (false, None, None, None, None),
        (false, None, Some(BYPASS), None, Some(1)),
        (false, None, Some("default"), None, Some(1)),
        (false, None, Some(DONT_ASK), Some("plan"), Some(2)),
        (true, None, Some(BYPASS), Some(BYPASS), None),
        (true, None, Some(DONT_ASK), None, Some(1)),
        (true, None, None, None, Some(1)),
        // The agent went into plan mode by itself, which lets less through than the bypass.
        (true, None, Some(BYPASS), Some("plan"), None),
        (true, None, Some(BYPASS), None, None),
        // Both lines may have been written before the CLI took the request.
        (true, Some(false), Some(BYPASS), Some(DONT_ASK), None),
    ];
    runtime().block_on(async {
        for (bypass, asked, first, second, ends) in cases {
            let what = format!("{bypass} {asked:?} {first:?} {second:?}");
            let mut cli = driving(quiet_process());
            cli.session.as_mut().unwrap().modes = Modes::ready(bypass);
            if let Some(on) = asked {
                cli.set_bypass(on).await.unwrap();
            }
            for (n, mode) in [(1, first), (2, second)] {
                let given = cli.on_line(Line::Init(Box::new(init_in(mode)))).await;
                assert_eq!(given.is_none(), ends == Some(n), "{what}: init {n}");
                if ends == Some(n) {
                    assert_ended(&mut cli, DriverError::PermissionMode, &what).await;
                    break;
                }
            }
            cli.kill().await;
        }
    });
}

/// Its agent can go into plan mode by itself, and nobody asked for that.
#[test]
fn a_later_turn_outside_the_bypass_goes_on_and_is_logged() {
    let ((), captured) = capture(|| {
        runtime().block_on(async {
            let mut cli = in_bypass();
            for mode in [BYPASS, "plan"] {
                let line = Line::Init(Box::new(init_in(Some(mode))));
                assert!(cli.on_line(line).await.is_some(), "{mode}: the session goes on");
            }
            cli.kill().await;
        });
    });
    let logged = format!("{captured:?}");
    let said = "a turn began outside the CLI's bypass, which the session was to be in";
    assert_eq!(logged.matches(said).count(), 1, "the second turn alone: {logged}");
}

#[test]
fn a_session_that_went_back_is_ended_by_an_init_that_does_not_say_so() {
    runtime().block_on(async {
        for mode in [Some(BYPASS), Some("plan"), None] {
            let mut cli = in_bypass();
            assert!(cli.on_line(Line::Init(Box::new(init_in(Some(BYPASS))))).await.is_some());
            cli.set_bypass(false).await.unwrap();
            assert_eq!(told(&mut cli, &names(1, DONT_ASK)).await, Some(false), "it is back");
            assert!(cli.on_line(Line::Init(Box::new(init_in(mode)))).await.is_none());
            assert_ended(&mut cli, DriverError::PermissionMode, &format!("{mode:?}")).await;
        }
    });
}

/// Such a session has every tool of the CLI, so one that a later CLI brings is in it at once.
#[test]
fn tools_that_nobody_has_sorted_are_logged_once_by_their_number() {
    let ((), captured) = capture(|| {
        runtime().block_on(async {
            let mut cli = in_bypass();
            let tools = ["Bash", "MoveSession", "mcp__eileen__approve", "StartHelper", "Skill"];
            let init = Init { tools: tools.map(str::to_owned).into(), ..init_in(Some(BYPASS)) };
            for turn in 1..=2 {
                let given = cli.on_line(Line::Init(Box::new(init.clone()))).await;
                assert!(given.is_some(), "turn {turn}: the session goes on");
            }
            cli.kill().await;
        });
    });
    let logged = format!("{captured:?}");
    let said = "the CLI gave the session 2 tools that Eileen does not know";
    assert_eq!(logged.matches(said).count(), 1, "at its first init: {logged}");
    assert!(!logged.contains("MoveSession"), "in none of the CLI's words");
}

#[test]
fn a_session_started_outside_the_mode_is_told_at_once_that_it_cannot_enter_the_bypass() {
    runtime().block_on(async {
        let mut worker = worker_with(session_of(quiet_process(), Vec::new()), Arc::default());
        for _ in 0..2 {
            let enter = worker.send(WorkerCmd::SetBypass { on: true }).await;
            assert_eq!(enter, Err(DriverError::BypassNotAllowed), "not started for it");
        }
        assert_eq!(worker.pending.len(), 1, "one answer waits, however often it was asked");
        let open = |worker: &ClaudeWorker| {
            worker.cli.session.as_ref().map(|session| session.requests.open())
        };
        assert_eq!(open(&worker), Some(0), "nothing was written");
        let out = Some(WorkerEvent::Bypass { on: false });
        assert_eq!(timeout(HANG, worker.next_event()).await.unwrap(), out, "it is not in it");
        assert_eq!(worker.send(WorkerCmd::SetBypass { on: false }).await, Ok(()), "nor to leave");
        assert_eq!(open(&worker), Some(0), "nothing was written");
        assert_eq!(timeout(HANG, worker.next_event()).await.unwrap(), out, "it is not in it");
        worker.cli.kill().await;
        let gone = worker.send(WorkerCmd::SetBypass { on: false }).await;
        assert_eq!(gone, Err(DriverError::NoSession), "a session that ended is in no mode");
    });
}

#[test]
fn a_worker_gives_the_core_what_came_of_its_command() {
    runtime().block_on(async {
        let mut worker = worker_with(session_of(quiet_process(), Vec::new()), Arc::default());
        worker.cli.session.as_mut().unwrap().modes = Modes::ready(true);
        worker.send(WorkerCmd::SetBypass { on: false }).await.unwrap();
        assert_eq!(told(&mut worker.cli, &refuses(1)).await, None);
        let refused = WorkerEvent::Refused { reason: WorkerRefusal::PermissionMode };
        assert_eq!(timeout(HANG, worker.next_event()).await.unwrap(), Some(refused));
        let exited = timeout(HANG, worker.next_event()).await.unwrap();
        assert!(matches!(exited, Some(WorkerEvent::Exited { .. })), "then its exit: {exited:?}");
    });
}
