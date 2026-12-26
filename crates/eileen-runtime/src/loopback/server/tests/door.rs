//! The server's door, for whoever else asks there: the core's decisions reach them through this
//! server, and once it has ended nobody waits for one.

use std::sync::Arc;

use eileen_contracts::core_io::{Effect, Input};
use eileen_contracts::harness::{HookDecision, HookReply, HookRequest};
use eileen_contracts::ids::Untrusted;
use eileen_rt::channel;
use serde_json::json;
use tokio::time::{Instant, timeout};

use super::{Inputs, PATIENCE, effect, grounds, nz, rig, ws};
use crate::door::Call;

/// A call of session 1 whose decision needs no path.
fn call() -> Call {
    Call {
        session: ws(1),
        grounds: Arc::new(grounds()),
        tool: "WebFetch".to_owned(),
        input: Untrusted::new(json!({ "url": "https://example.com" })),
        id: "call_1".to_owned(),
        cwd: None,
    }
}

#[tokio::test]
async fn a_decision_reaches_whoever_else_asked_at_the_door() {
    let rig = rig();
    let (to_core, mut core) = channel::bounded("test.loopback.other", nz(1));
    let inputs = Inputs(Some(to_core));
    let asked = rig.door.decide(call(), Instant::now() + PATIENCE, &inputs);
    let decide = async {
        let input = core.recv().await.unwrap().body;
        let Input::Hook(session, HookRequest::PreToolUse { request, .. }) = input else {
            panic!("{input:?}")
        };
        let reply = HookReply::PreToolUse { request, decision: HookDecision::None };
        rig.effects.send(effect(Effect::Hook(session, reply))).await.unwrap();
    };
    let (decision, ()) = tokio::join!(asked, decide);
    assert_eq!(decision, HookDecision::None);
}

#[tokio::test]
async fn the_door_closes_with_the_server() {
    for stopped_midway in [false, true] {
        let rig = rig();
        if stopped_midway {
            rig.task.abort();
        } else {
            rig.shutdown.trigger();
        }
        let ended = timeout(PATIENCE, rig.task).await.unwrap();
        assert_eq!(ended.is_err(), stopped_midway, "how the server ended");
        // The core would still take the question, but nobody hands in its answer.
        let (to_core, _core) = channel::bounded("test.loopback.other", nz(1));
        let inputs = Inputs(Some(to_core));
        let asked = rig.door.decide(call(), Instant::now() + 2 * PATIENCE, &inputs);
        let decision = timeout(PATIENCE, asked).await.expect("it waits for nobody");
        assert!(matches!(decision, HookDecision::Deny { .. }), "{decision:?}");
    }
}
