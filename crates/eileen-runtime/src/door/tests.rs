//! What a server that asks at the door may count on besides the decision, on paused tokio time:
//! nothing stays behind of a call that nobody waits for any more, and a door that closes leaves
//! nobody waiting. What a decision does, the bounds and the facts are tested through the hook
//! endpoint (`loopback::server::tests`).

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::Input;
use eileen_contracts::harness::{HookDecision, HookRequest};
use eileen_contracts::ids::{Envelope, Untrusted, WorkerSessionId};
use eileen_platform::FakePathProbe;
use eileen_rt::channel::{self, Receiver};
use serde_json::json;
use tokio::time::{Instant, timeout};

use super::{Call, Door, Limits};
use crate::paths::place::Grounds;
use crate::paths::repository::OsFiles;
use crate::pipes::fakes::Inputs;

/// How long whoever asks waits in these tests, unless they give up before.
const PATIENCE: Duration = Duration::from_secs(9);

/// A door with room for `pending` calls, a way to the core, and the core's end of it.
fn door(pending: usize) -> (Door, Inputs, Receiver<Envelope<Input>>) {
    let probe = Arc::new(FakePathProbe::default());
    let (sender, core) = channel::bounded("test.door.inputs", NonZeroUsize::new(8).unwrap());
    (Door::new(probe, Arc::new(OsFiles), Limits { pending, placing: 1 }), Inputs(sender), core)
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

/// Whether the core has a question about a call that it has not read yet.
fn asked(core: &mut Receiver<Envelope<Input>>) -> bool {
    core.try_recv()
        .is_ok_and(|input| matches!(input.body, Input::Hook(_, HookRequest::PreToolUse { .. })))
}

#[tokio::test(start_paused = true)]
async fn a_call_that_nobody_waits_for_any_more_gives_its_place_back() {
    let (door, inputs, mut core) = door(1);
    for _ in 0..2 {
        let by = Instant::now() + PATIENCE;
        let given_up = timeout(PATIENCE / 2, door.decide(call(), by, &inputs)).await.is_err();
        assert!(given_up && asked(&mut core), "the core was asked and had not decided");
    }
}

#[tokio::test(start_paused = true)]
async fn a_door_that_closes_denies_at_once_who_waits_and_who_comes_later() {
    let (door, inputs, mut core) = door(8);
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
