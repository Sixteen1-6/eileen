//! What a server that asks at the door may count on besides the decision, on paused tokio time:
//! nothing stays behind of a call that nobody waits for any more, and a door that closes leaves
//! nobody waiting. What a decision does, the bounds and the facts are tested through the hook
//! endpoint (`loopback::server::tests`).

use std::num::NonZeroUsize;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::Input;
use eileen_contracts::harness::{HookDecision, HookRequest};
use eileen_contracts::ids::{Envelope, Untrusted, WorkerSessionId};
use eileen_platform::{
    Deadline, FakePathProbe, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind,
};
use eileen_rt::channel::{self, Receiver};
use serde_json::json;
use tokio::sync::{Mutex, Notify};
use tokio::time::{Instant, timeout};

use super::{Call, Door, Limits};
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

/// Whether the core has a question about a call that it has not read yet.
fn asked(core: &mut Receiver<Envelope<Input>>) -> bool {
    core.try_recv()
        .is_ok_and(|input| matches!(input.body, Input::Hook(_, HookRequest::PreToolUse { .. })))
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
    assert!(matches!(decision, HookDecision::Deny { .. }), "{decision:?}");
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
