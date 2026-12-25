//! What a server that asks at the door may count on besides the decision, on paused tokio time:
//! the core hears of the call as it was told, a denial says why, nothing stays behind of a call that
//! nobody waits for any more, and a door that closes leaves nobody waiting. What a decision does, the
//! bounds and the facts are tested through the hook endpoint (`loopback::server::tests`).

use std::num::NonZeroUsize;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use eileen_contracts::core_io::{Input, PathClass};
use eileen_contracts::harness::{HookDecision, HookRequest};
use eileen_contracts::ids::{Envelope, Untrusted, WorkerSessionId};
use eileen_platform::{
    Deadline, FakePathProbe, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind,
};
use eileen_rt::channel::{self, Receiver};
use serde_json::json;
use tokio::sync::{Mutex, Notify};
use tokio::time::{Instant, timeout};

use super::{Call, DENY_BUSY, DENY_LATE, Door, Limits, PROBE_CALL, SHELL, Until, deny};
use crate::paths::PathForm;
use crate::paths::place::Grounds;
use crate::paths::repository::OsFiles;
use crate::pipes::fakes::Inputs;

/// How long whoever asks waits in these tests, unless they give up before.
const PATIENCE: Duration = Duration::from_secs(9);

/// A door that places paths through `probe` and has room for `pending` calls, a way to the core
/// for `queued` questions, and the core's end of it.
fn door(
    probe: Arc<dyn PathProbe>,
    pending: usize,
    queued: usize,
) -> (Door, Inputs, Receiver<Envelope<Input>>) {
    let (sender, core) = channel::bounded("test.door.inputs", NonZeroUsize::new(queued).unwrap());
    (Door::new(probe, Arc::new(OsFiles), Limits { pending, placing: 1 }), Inputs(sender), core)
}

/// A probe that answers as the fake does, but keeps whoever asks for a full path until the test
/// lets go of `gate`.
#[derive(Default)]
struct Held {
    fake: FakePathProbe,
    asked: Notify,
    gate: Mutex<()>,
}

impl PathProbe for Held {
    fn full_path(&self, path: &str) -> Result<String, PlatformError> {
        let answer = self.fake.full_path(path);
        self.asked.notify_one();
        drop(self.gate.blocking_lock());
        answer
    }

    fn final_path(&self, path: &str, deadline: Deadline) -> Result<FinalPath, PlatformError> {
        self.fake.final_path(path, deadline)
    }

    fn link_names(&self, path: &str, deadline: Deadline) -> Result<Vec<String>, PlatformError> {
        self.fake.link_names(path, deadline)
    }

    fn short_path(&self, path: &str, deadline: Deadline) -> Result<Option<String>, PlatformError> {
        self.fake.short_path(path, deadline)
    }

    fn share(
        &self,
        host: &str,
        share: &str,
        deadline: Deadline,
    ) -> Result<ShareKind, PlatformError> {
        self.fake.share(host, share, deadline)
    }

    fn shortcut_target(
        &self,
        path: &str,
        deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        self.fake.shortcut_target(path, deadline)
    }

    fn handler(
        &self,
        extension: &str,
        deadline: Deadline,
    ) -> Result<Option<FileHandler>, PlatformError> {
        self.fake.handler(extension, deadline)
    }
}

/// A call with no path to place.
fn call() -> Call {
    Call {
        session: WorkerSessionId::from_parts(1_790_000_000_000, 1),
        grounds: Arc::new(Grounds::default()),
        tool: "WebFetch".to_owned(),
        input: Untrusted::new(json!({ "url": "https://example.com" })),
        id: "toolu_1".to_owned(),
        cwd: None,
    }
}

/// A call with one path to place. The path and the fake probe are Windows' on every OS, and grounds
/// are the OS's own unless a form is named.
fn read() -> Call {
    Call {
        grounds: Arc::new(Grounds { form: PathForm::Windows, ..Grounds::default() }),
        tool: "Read".to_owned(),
        input: Untrusted::new(json!({ "file_path": r"C:\job\a.txt" })),
        ..call()
    }
}

/// The question that the core gets about `call`.
async fn question(call: Call, probe: Arc<dyn PathProbe>) -> (WorkerSessionId, HookRequest) {
    let (door, inputs, mut core) = door(probe, 8, 8);
    tokio::select! {
        decision = door.decide(call, Instant::now() + PATIENCE, &inputs) => panic!("{decision:?}"),
        input = core.recv() => {
            let body = input.unwrap().body;
            let Input::Hook(session, request) = body else { panic!("{body:?}") };
            (session, request)
        }
    }
}

/// Whether the core has a question about a call that it has not read yet.
fn asked(core: &mut Receiver<Envelope<Input>>) -> bool {
    core.try_recv()
        .is_ok_and(|input| matches!(input.body, Input::Hook(_, HookRequest::PreToolUse { .. })))
}

#[tokio::test(start_paused = true)]
async fn the_core_hears_of_a_call_as_it_was_told_at_the_door() {
    let (session, request) = question(call(), Arc::<FakePathProbe>::default()).await;
    let HookRequest::PreToolUse { tool_name, tool_input, tool_use_id, .. } = request else {
        panic!("{request:?}")
    };
    let told = call();
    assert_eq!(session, told.session);
    assert_eq!((tool_name, tool_input, tool_use_id), (told.tool, told.input, told.id));
}

/// A name that the disk is asked about for longer is one that nobody can place, and the call goes on
/// to the core in good time.
#[tokio::test(start_paused = true)]
async fn the_disk_has_a_second_for_each_question_about_a_call() {
    let line = || Call {
        grounds: Arc::new(Grounds {
            form: PathForm::Windows,
            cwd: r"C:\job".to_owned(),
            ..Grounds::default()
        }),
        tool: SHELL.to_owned(),
        input: Untrusted::new(json!({ "command": "cat a.txt" })),
        cwd: Some(r"C:\job".to_owned()),
        ..call()
    };
    for (takes, placed) in [(900, true), (1100, false)] {
        for call in [read(), line()] {
            let tool = call.tool.clone();
            let probe = Arc::<FakePathProbe>::default();
            // With this library the folder would be Git Bash's own, where no name can be placed.
            let missing = vec!["msys-2.0.dll".to_owned()];
            let found = FinalPath { existing: r"C:\job\usr\bin".to_owned(), missing };
            probe.set_final_path(r"C:\job\usr\bin\msys-2.0.dll", Ok(found));
            probe.set_file_time(Duration::from_millis(takes));
            let (_, request) = question(call, probe).await;
            let HookRequest::PreToolUse { paths, .. } = request else { panic!("{request:?}") };
            let known = paths.iter().any(|fact| fact.class != PathClass::Unknown);
            assert_eq!(known, placed, "{tool}, {takes} ms: {paths:?}");
        }
    }
}

/// The first call has the one place, so there is none for the second, and nobody decides the first.
#[tokio::test(start_paused = true)]
async fn a_denial_tells_a_door_with_no_room_from_a_decision_that_did_not_come() {
    let (door, inputs, _core) = door(Arc::<FakePathProbe>::default(), 1, 8);
    let by = Instant::now() + PATIENCE;
    let mut first = pin!(door.decide(call(), by, &inputs));
    assert!(timeout(Duration::ZERO, &mut first).await.is_err(), "it waits for the core");
    let shown = "Door { limits: Limits { pending: 1, placing: 1 }, waiting: 1, .. }";
    assert_eq!(format!("{door:?}"), shown, "nothing of the call");
    assert_eq!(door.decide(call(), by, &inputs).await, deny(DENY_BUSY));
    assert_eq!(first.await, deny(DENY_LATE));
}

#[tokio::test(start_paused = true)]
async fn a_call_that_the_disk_keeps_too_long_is_denied_as_late() {
    let probe = Arc::<Held>::default();
    let (door, inputs, mut core) = door(Arc::<Held>::clone(&probe), 8, 8);
    let gate = probe.gate.lock().await;
    let mut kept = pin!(door.decide(read(), Instant::now() + PATIENCE, &inputs));
    tokio::select! {
        decision = &mut kept => panic!("{decision:?}"),
        () = probe.asked.notified() => {}
    }
    tokio::time::advance(PATIENCE).await;
    assert_eq!(kept.await, deny(DENY_LATE));
    drop(gate);
    assert!(!asked(&mut core), "the core did not hear of it");
}

#[tokio::test(start_paused = true)]
async fn a_call_that_nobody_waits_for_any_more_gives_its_place_back() {
    let (door, inputs, mut core) = door(Arc::<FakePathProbe>::default(), 1, 8);
    for _ in 0..2 {
        let by = Instant::now() + PATIENCE;
        let given_up = timeout(PATIENCE / 2, door.decide(call(), by, &inputs)).await.is_err();
        assert!(given_up && asked(&mut core), "the core was asked and had not decided");
    }
}

#[tokio::test(start_paused = true)]
async fn a_door_that_closes_denies_at_once_who_waits_and_who_comes_later() {
    let (door, inputs, mut core) = door(Arc::<FakePathProbe>::default(), 8, 8);
    let began = Instant::now();
    let closes = async {
        assert!(core.recv().await.is_some(), "the core was asked");
        door.close();
    };
    let (waited, ()) = tokio::join!(door.decide(call(), began + PATIENCE, &inputs), closes);
    let later = door.decide(call(), began + PATIENCE, &inputs).await;
    for decision in [waited, later] {
        assert!(matches!(decision, HookDecision::Deny { .. }), "{decision:?}");
    }
    assert_eq!(Instant::now(), began, "nobody waited for the deadline");
    assert!(!asked(&mut core), "the core did not hear of the later call");
}

/// The first call keeps the one place there is, so the second waits for its turn to be looked up.
#[tokio::test(start_paused = true)]
async fn a_door_that_closes_denies_who_waits_for_a_turn_and_who_is_looked_up() {
    let probe = Arc::<Held>::default();
    let (door, inputs, mut core) = door(Arc::<Held>::clone(&probe), 8, 8);
    let by = Instant::now() + PATIENCE;
    let gate = probe.gate.lock().await;
    let mut first = pin!(door.decide(read(), by, &inputs));
    tokio::select! {
        decision = &mut first => panic!("{decision:?}"),
        () = probe.asked.notified() => {}
    }
    let mut second = pin!(door.decide(read(), by, &inputs));
    assert!(timeout(Duration::ZERO, &mut second).await.is_err(), "it waits for its turn");
    door.close();
    let second = timeout(Duration::ZERO, second).await;
    assert!(matches!(second, Ok(HookDecision::Deny { .. })), "at once: {second:?}");
    drop(gate);
    assert!(matches!(first.await, HookDecision::Deny { .. }), "once it was looked up");
    assert!(!asked(&mut core), "the core heard of neither");
}

/// The first call takes the queue's one place, so the second one's question has none.
#[tokio::test(start_paused = true)]
async fn a_call_is_denied_at_once_when_the_core_s_queue_is_full() {
    let (door, inputs, _core) = door(Arc::<FakePathProbe>::default(), 8, 1);
    let began = Instant::now();
    let ask = async || (door.decide(call(), began + PATIENCE, &inputs).await, Instant::now());
    let (_, (decision, at)) = tokio::join!(ask(), ask());
    assert_eq!(decision, deny(DENY_BUSY));
    assert_eq!(at, began, "nobody waited for the deadline");
}

/// The disk is asked nothing more for a call that nobody waits for.
#[tokio::test(start_paused = true)]
async fn a_look_up_ends_with_the_question_that_was_open_when_the_asker_left() {
    let probe = Arc::<Held>::default();
    let (door, inputs, _core) = door(Arc::<Held>::clone(&probe), 8, 8);
    let by = Instant::now() + PATIENCE;
    let gate = probe.gate.lock().await;
    tokio::select! {
        decision = door.decide(read(), by, &inputs) => panic!("{decision:?}"),
        () = probe.asked.notified() => {}
    }
    drop(gate);
    // A look-up gives its one place back when it has ended.
    let _ended = door.placing.acquire().await.unwrap();
    assert_eq!(probe.fake.calls().len(), 1, "{:?}", probe.fake.calls());
}

/// What it asks of git's files is tested with the lines (`loopback::server::tests::lines`).
#[test]
fn a_look_up_that_was_stopped_has_no_question_left_for_the_disk() {
    let probe = Arc::<FakePathProbe>::default();
    let until = Until {
        probe: Arc::<FakePathProbe>::clone(&probe),
        files: Arc::new(OsFiles),
        stop: Arc::new(AtomicBool::new(true)),
    };
    let path = r"C:\job\a.txt";
    let refused = [
        until.full_path(path).is_err(),
        until.final_path(path, PROBE_CALL).is_err(),
        until.link_names(path, PROBE_CALL).is_err(),
        until.short_path(path, PROBE_CALL).is_err(),
        until.share("server", "share", PROBE_CALL).is_err(),
        until.shortcut_target(path, PROBE_CALL).is_err(),
        until.handler("txt", PROBE_CALL).is_err(),
    ];
    assert_eq!(refused, [true; 7]);
    assert!(probe.calls().is_empty(), "{:?}", probe.calls());
}
