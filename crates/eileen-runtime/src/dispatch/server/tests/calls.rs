//! Calls and replies: what reaches the core, what is refused before it, and who gets each
//! answer.

use std::sync::Arc;

use eileen_contracts::core_io::{Caller, Content, Input, ShimRole};
use eileen_contracts::ids::{CallId, JobId, TurnId, Untrusted};
use eileen_contracts::jobs::{CallOrigin, TurnAuthority};
use eileen_contracts::tools::{
    DISPATCH_MAX_LINE_BYTES, DispatcherLine, ResultBudget, ResultLine, ShimLine,
};
use eileen_mcp::dispatch::{encode, parse};
use eileen_supervisor::ipc::JobKey;
use serde_json::json;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::time::{sleep, timeout};

use super::super::{AMBIENT, BUSY, IDLE, Limits, NOT_SERVED, TOO_LARGE, is_traceparent};
use super::{LATE, Options, PATIENCE, SETTLE, call, facts, job, nz, refused, rig, text, turn, ws};
use crate::sessions::{RandomFailed, TOKEN_BYTES, TokenSource};

#[tokio::test(start_paused = true)]
async fn each_role_is_served_its_own_tools_and_gets_the_core_s_replies() {
    let mut rig = rig(Options::default());
    let table: [(u128, ShimRole, CallOrigin, &[&str]); 4] = [
        (
            1,
            ShimRole::Brain,
            turn(1, TurnAuthority::Addressed),
            &["jobs_dispatch", "jobs_status", "ask_user", "desktop_volume"],
        ),
        (2, ShimRole::Worker(ws(2)), job(2), &["ask_user", "report"]),
        (3, ShimRole::Librarian, job(3), &["learn_skill_list"]),
        (4, ShimRole::Session, CallOrigin::Session, &["session_say", "mesh_list"]),
    ];
    for (n, role, origin, tools) in table {
        let mut shim = if role == ShimRole::Session {
            let mut shim = rig.connect(&rig.from_owner, Ok(facts(&[], false))).await;
            shim.hello(&rig.owner, role).await;
            shim
        } else {
            rig.doing.set(ws(n), origin.clone());
            let token = rig.open(n, role);
            let mut shim = rig.inside(n).await;
            shim.hello(&token, role).await;
            shim
        };
        assert_eq!(shim.welcomed().await, tools, "{role:?}'s tools");
        for (id, tool) in (70..).zip(tools) {
            shim.call(id, tool).await;
            let (call, request) = rig.called().await;
            assert_eq!(request.origin, origin, "{role:?}'s origin");
            assert_eq!(request.tool.as_str(), *tool);
            assert_eq!(request.args, Untrusted::new(json!({"n": id})));
            assert!(
                matches!(request.caller, Caller::Shim { role: of, .. } if of == role),
                "{:?}",
                request.caller
            );
            rig.reply(request.caller, call, "done").await;
            let expected = ResultLine { id, content: text("done"), is_error: false };
            assert_eq!(shim.result().await, expected, "{role:?} calling {tool}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_call_is_traced_to_its_turn_or_job_with_an_id_of_its_own() {
    let mut rig = rig(Options::default());
    let mut brain = rig.brain(1).await;
    let token = rig.open(2, ShimRole::Worker(ws(2)));
    rig.doing.set(ws(2), job(2));
    let mut worker = rig.shim(2, &token, ShimRole::Worker(ws(2))).await;
    let mut owner = rig.owner().await;
    brain.call(1, "jobs_status").await;
    let of_turn = rig.inputs.recv().await.unwrap().ctx;
    worker.call(1, "report").await;
    let of_job = rig.inputs.recv().await.unwrap().ctx;
    owner.call(1, "session_say").await;
    let of_owner = rig.inputs.recv().await.unwrap().ctx;
    assert_eq!((of_turn.turn, of_turn.job), (Some(TurnId::from_parts(1_790_000_000_000, 1)), None));
    assert_eq!((of_job.turn, of_job.job), (None, Some(JobId::from_parts(1_790_000_000_000, 2))));
    assert_eq!((of_owner.turn, of_owner.job), (None, None));
    assert_ne!(of_turn.call, of_job.call);
    assert_ne!(of_job.call, of_owner.call);
}

#[tokio::test(start_paused = true)]
async fn a_call_it_does_not_serve_never_reaches_the_core() {
    let mut rig = rig(Options::default());
    let mut brain = rig.brain(1).await;
    for (id, tool) in (1..).zip(["desktop_look", "report", "session_say", "dev_codemap", "no_such"])
    {
        brain.call(id, tool).await;
        assert_eq!(brain.result().await, refused(id, NOT_SERVED), "{tool}");
    }

    rig.doing.set(ws(1), turn(1, TurnAuthority::Ambient));
    for (id, tool) in (10..).zip(["jobs_dispatch", "ask_user", "desktop_volume"]) {
        brain.call(id, tool).await;
        assert_eq!(brain.result().await, refused(id, AMBIENT), "{tool} in an ambient turn");
    }

    let token = rig.open(2, ShimRole::Worker(ws(2)));
    let mut idle = rig.shim(2, &token, ShimRole::Worker(ws(2))).await;
    idle.call(20, "report").await;
    assert_eq!(idle.result().await, refused(20, IDLE));

    let ShimLine::Call(mut late) = call(21, "jobs_status") else { panic!("not a call") };
    late.meta.tool_use_id = Some(LATE.to_owned());
    brain.write(&ShimLine::Call(late)).await;
    assert_eq!(brain.result().await, refused(21, IDLE), "its id says its turn has ended");
    assert!(rig.core_is_idle().await, "the core heard of none of them");

    brain.call(30, "jobs_status").await;
    let (_, request) = rig.called().await;
    assert_eq!(request.origin, turn(1, TurnAuthority::Ambient), "a read passes, as ambient");
}

#[tokio::test(start_paused = true)]
async fn a_full_input_queue_answers_at_once_and_the_next_call_passes() {
    let mut rig = rig(Options { inputs: 1, ..Options::default() });
    let mut brain = rig.brain(1).await;
    brain.call(1, "jobs_status").await;
    brain.call(2, "jobs_status").await;
    assert_eq!(brain.result().await, refused(2, BUSY), "no room for the second");
    let (call, request) = rig.called().await;
    rig.reply(request.caller, call, "done").await;
    assert_eq!(brain.result().await.id, 1, "the first is still answered");
    brain.call(3, "jobs_status").await;
    let (_, request) = rig.called().await;
    assert_eq!(request.args, Untrusted::new(json!({"n": 3})));
}

/// The first call keeps its place, so the third needs the one that the second had.
#[tokio::test(start_paused = true)]
async fn a_call_that_the_core_has_no_room_for_gives_its_place_back() {
    let limits = Limits { calls: nz(2), ..Limits::default() };
    let mut rig = rig(Options { inputs: 1, limits, ..Options::default() });
    let mut brain = rig.brain(1).await;
    brain.call(1, "jobs_status").await;
    brain.call(2, "jobs_status").await;
    assert_eq!(brain.result().await, refused(2, BUSY), "the queue is full with the first");
    let _first = rig.called().await;
    brain.call(3, "jobs_status").await;
    let (_, request) = rig.called().await;
    assert_eq!(request.args, Untrusted::new(json!({"n": 3})));
}

#[tokio::test(start_paused = true)]
async fn a_connection_has_only_so_many_calls_waiting() {
    let limits = Limits { calls: nz(3), ..Limits::default() };
    let mut rig = rig(Options { limits, ..Options::default() });
    let mut brain = rig.brain(1).await;
    let mut other = rig.brain(2).await;
    for id in 1..=4 {
        brain.call(id, "jobs_status").await;
    }
    assert_eq!(brain.result().await, refused(4, BUSY));
    let (first, request) = rig.called().await;
    rig.reply(request.caller, first, "done").await;
    assert_eq!(brain.result().await.id, 1);
    brain.call(5, "jobs_status").await;
    assert!(brain.is_quiet().await, "an answered call makes room for another");
    other.call(1, "jobs_status").await;
    assert!(other.is_quiet().await, "another connection has room of its own");
}

/// A generator that never has any bytes.
struct NoBytes;

impl TokenSource for NoBytes {
    fn fill(&self, _bytes: &mut [u8; TOKEN_BYTES]) -> Result<(), RandomFailed> {
        Err(RandomFailed)
    }
}

#[tokio::test(start_paused = true)]
async fn a_call_with_no_id_to_give_it_is_refused() {
    let mut rig = rig(Options { random: Arc::new(NoBytes), ..Options::default() });
    let mut brain = rig.brain(1).await;
    brain.call(1, "jobs_status").await;
    assert_eq!(brain.result().await, refused(1, BUSY));
    assert!(rig.core_is_idle().await);
}

#[tokio::test(start_paused = true)]
async fn a_reply_goes_only_to_the_call_connection_and_role_it_names() {
    let mut rig = rig(Options::default());
    let mut first = rig.brain(1).await;
    let mut second = rig.brain(2).await;
    first.call(1, "jobs_status").await;
    let (of_first, request) = rig.called().await;
    let Caller::Shim { connection, role } = request.caller else { panic!("not a shim's call") };
    second.call(1, "jobs_status").await;
    let (of_second, other) = rig.called().await;

    let unknown = CallId::from_parts(1, 1);
    rig.reply(Caller::Shim { connection, role: ShimRole::Librarian }, of_first, "x").await;
    rig.reply(Caller::Shim { connection: 999, role }, of_first, "x").await;
    rig.reply(Caller::Shim { connection, role }, unknown, "x").await;
    rig.reply(Caller::Shim { connection, role }, of_second, "x").await;
    assert!(first.is_quiet().await && second.is_quiet().await, "each was dropped");

    rig.reply(other.caller, of_second, "second").await;
    rig.reply(Caller::Shim { connection, role }, of_first, "first").await;
    rig.reply(Caller::Shim { connection, role }, of_first, "again").await;
    assert_eq!(first.result().await.content, text("first"));
    assert_eq!(second.result().await.content, text("second"));
    assert!(first.is_quiet().await, "a call is answered once");
}

#[tokio::test(start_paused = true)]
async fn a_result_too_large_to_send_is_said_to_be() {
    let mut rig = rig(Options::default());
    let mut brain = rig.brain(1).await;
    brain.call(1, "jobs_status").await;
    let (call, request) = rig.called().await;
    let base64 = "A".repeat(DISPATCH_MAX_LINE_BYTES);
    let image = Content::Image { mime: "image/png".to_owned(), base64 };
    rig.reply_with(request.caller, call, vec![image]).await;
    assert_eq!(brain.result().await, refused(1, TOO_LARGE));
    brain.call(2, "jobs_status").await;
    let _second = rig.called().await;
}

#[tokio::test(start_paused = true)]
async fn a_shim_that_stops_reading_is_let_go() {
    let mut rig = rig(Options::default());
    let token = rig.open(1, ShimRole::Brain);
    rig.doing.set(ws(1), turn(1, TurnAuthority::Addressed));
    let own = Ok(facts(&[JobKey::Session(ws(1))], true));
    let mut shim = rig.connect_with(&rig.from_sessions, 8 * 1024, Box::new(move || own)).await;
    shim.hello(&token, ShimRole::Brain).await;
    let _tools = shim.welcomed().await;
    shim.call(1, "jobs_status").await;
    let (call, request) = rig.called().await;
    rig.reply(request.caller.clone(), call, &"x".repeat(32 * 1024)).await;
    sleep(Limits::default().write_within + SETTLE).await;
    let mut line = Vec::new();
    let read = timeout(PATIENCE, shim.0.read_until(b'\n', &mut line)).await.unwrap().unwrap();
    assert!(read < 32 * 1024 && !line.ends_with(b"\n"), "cut off, and the connection closed");
    let mut next = rig.shim(1, &token, ShimRole::Brain).await;
    next.call(1, "jobs_status").await;
    let _served = rig.called().await;
}

#[tokio::test(start_paused = true)]
async fn replies_a_shim_does_not_read_are_bounded() {
    let limits = Limits { calls: nz(2), ..Limits::default() };
    let mut rig = rig(Options { limits, ..Options::default() });
    let token = rig.open(1, ShimRole::Brain);
    rig.doing.set(ws(1), turn(1, TurnAuthority::Addressed));
    let own = Ok(facts(&[JobKey::Session(ws(1))], true));
    let mut shim = rig.connect_with(&rig.from_sessions, 8 * 1024, Box::new(move || own)).await;
    shim.hello(&token, ShimRole::Brain).await;
    let _tools = shim.welcomed().await;
    let mut passed = 0;
    for id in 1..=20 {
        shim.call(id, "jobs_status").await;
        let Ok(input) = timeout(SETTLE, rig.inputs.recv()).await else { continue };
        let input = input.unwrap();
        let Input::ToolCall(request) = input.body else { panic!("not a call") };
        rig.reply(request.caller, input.ctx.call.unwrap(), &"x".repeat(16 * 1024)).await;
        passed += 1;
    }
    assert_eq!(passed, 2, "an unread reply still counts as its call");
    sleep(limits.write_within).await;
    let mut next = rig.shim(1, &token, ShimRole::Brain).await;
    next.call(1, "jobs_status").await;
    let _served = rig.called().await;
}

#[tokio::test(start_paused = true)]
async fn a_burst_of_refused_calls_loses_no_reply() {
    let mut rig = rig(Options::default());
    let token = rig.open(1, ShimRole::Brain);
    rig.doing.set(ws(1), turn(1, TurnAuthority::Addressed));
    let own = Ok(facts(&[JobKey::Session(ws(1))], true));
    let mut shim = rig.connect_with(&rig.from_sessions, 1024, Box::new(move || own)).await;
    shim.hello(&token, ShimRole::Brain).await;
    let _tools = shim.welcomed().await;
    shim.call(1, "jobs_status").await;
    let (first, request) = rig.called().await;

    let (read, mut write) = tokio::io::split(shim.0.into_inner());
    let sending = async {
        for id in 2..=500 {
            write.write_all(&encode(&call(id, "no_such")).unwrap()).await.unwrap();
        }
    };
    let reading = async {
        // Until nothing moves: both ways are full, and the refusals' room with them.
        sleep(SETTLE).await;
        rig.reply(request.caller, first, "done").await;
        sleep(SETTLE).await;
        let mut lines = BufReader::new(read).lines();
        let mut got = Vec::new();
        while got.len() < 500 {
            let line = timeout(PATIENCE, lines.next_line()).await.unwrap().unwrap();
            let line = parse(line.expect("the connection was closed").as_bytes()).unwrap();
            let DispatcherLine::Result(result) = line else { panic!("not a result") };
            got.push((result.id, result.is_error));
        }
        got
    };
    let ((), mut got) = tokio::join!(sending, reading);
    got.sort_unstable();
    let expected: Vec<(u64, bool)> = (1..=500).map(|id| (id, id != 1)).collect();
    assert_eq!(got, expected, "each answered once");
}

#[tokio::test(start_paused = true)]
async fn a_call_is_passed_on_with_the_id_the_cli_gave_its_use() {
    let mut rig = rig(Options::default());
    let token = rig.open(2, ShimRole::Worker(ws(2)));
    rig.doing.set(ws(2), job(2));
    let mut worker = rig.shim(2, &token, ShimRole::Worker(ws(2))).await;
    for (id, given) in (1..).zip([Some("toolu_01A"), None]) {
        let ShimLine::Call(mut line) = call(id, "ask_user") else { panic!("not a call") };
        line.meta.tool_use_id = given.map(str::to_owned);
        worker.write(&ShimLine::Call(line)).await;
        let (_, request) = rig.called().await;
        assert_eq!(request.tool_use_id.as_deref(), given);
    }
}

#[tokio::test(start_paused = true)]
async fn only_a_well_formed_traceparent_is_passed_on() {
    let good = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
    let mut rig = rig(Options::default());
    let mut brain = rig.brain(1).await;
    for (given, expected) in [(Some(good), Some(good)), (Some("my password"), None), (None, None)] {
        let ShimLine::Call(mut line) = call(1, "jobs_status") else { panic!("not a call") };
        line.meta.traceparent = given.map(str::to_owned);
        brain.write(&ShimLine::Call(line)).await;
        let (_, request) = rig.called().await;
        assert_eq!(request.traceparent.as_deref(), expected, "{given:?}");
    }
    assert!(is_traceparent(good));
    for bad in [
        "",
        "00",
        "01-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01",
        "00-0AF7651916CD43DD8448EB211C80319C-b7ad6b7169203331-01",
        "00-0af7651916cd43dd8448eb211c80319-b7ad6b7169203331-01",
        "00-0af7651916cd43dd8448eb211c80319c-b7ad6b716920333-01",
        "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-1",
        "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01-extra",
        "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01\n",
    ] {
        assert!(!is_traceparent(bad), "{bad:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_over_its_tool_s_budget_is_replaced_whole() {
    let mut rig = rig(Options::default());
    let mut brain = rig.brain(1).await;
    let most = "x".repeat(2 * usize::from(ResultBudget::MAX.tokens()));
    for (id, answer) in [(1, most.clone()), (2, format!("{most}x"))] {
        brain.call(id, "jobs_status").await;
        let (call, request) = rig.called().await;
        rig.reply(request.caller, call, &answer).await;
    }
    assert_eq!(brain.result().await, ResultLine { id: 1, content: text(&most), is_error: false });
    let ResultLine { id, content, is_error } = brain.result().await;
    let [Content::Text(said)] = content.as_slice() else { panic!("{content:?}") };
    assert!(said.get().starts_with("jobs_status answered with about"), "{said:?}");
    assert!(!said.get().contains("xx"), "none of the answer itself");
    assert_eq!((id, is_error), (2, true));
}
