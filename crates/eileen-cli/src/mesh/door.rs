//! Answers the calls that the person's own sessions make through a node's door (BUILD.md section
//! 6.13), with Mesh's tools.

use std::convert::Infallible;
use std::future::pending;
use std::num::NonZeroUsize;
use std::sync::Arc;

use eileen_contracts::core_io::{Content, Effect, Rung, ToolCallRequest, ToolResult};
use eileen_contracts::ids::{TraceCtx, Untrusted};
use eileen_mesh::tools::MeshTools;
use eileen_rt::channel::Receiver;
use eileen_rt::task::spawn;
use tokio::sync::Semaphore;

use super::hub::{Lines, OwnersCall};

/// The most calls answered at once. A `mesh_wait` can take 25 minutes.
pub const MAX_CALLS: usize = 128;
/// The most calls that wait to be looked at.
pub const MAX_WAITING: NonZeroUsize = NonZeroUsize::new(64).unwrap();

/// Answers the `calls` with `tools` for as long as it is polled, each beside the others.
pub async fn answer(mut calls: Receiver<OwnersCall>, tools: MeshTools, lines: Lines) -> Infallible {
    let (tools, places) = (Arc::new(tools), Arc::new(Semaphore::new(MAX_CALLS)));
    while let Some((call, request)) = calls.recv().await {
        let ToolCallRequest { caller, tool, args, .. } = request;
        let place = Arc::clone(&places).try_acquire_owned();
        let (tools, lines) = (Arc::clone(&tools), lines.clone());
        // Nobody waits for the task: each tool ends by itself, and the runtime ends it before that
        // when the program does.
        drop(spawn("mesh.call", async move {
            let result = match &place {
                Ok(_) => tools.call(tool.as_str(), &args).await,
                Err(_) => too_many(),
            };
            let ctx = TraceCtx { call: Some(call), ..TraceCtx::default() };
            lines.send(ctx, Effect::ToolReply { caller, call, result }).await;
        }));
    }
    pending().await
}

fn too_many() -> ToolResult {
    let text = format!("Mesh answers {MAX_CALLS} calls already. Call again in a minute.");
    ToolResult {
        content: vec![Content::Text(Untrusted::new(text))],
        is_error: true,
        verification: None,
        output: None,
        duration_ms: 0,
        rung: Some(Rung::AppApi),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eileen_contracts::core_io::ShimRole;
    use eileen_contracts::ids::{CallId, ToolName};
    use eileen_mesh::backend::{Carried, Carry, Machine, MeshEvent, Pending};
    use eileen_mesh::node::{Body, MachineId};
    use eileen_rt::channel;
    use eileen_stdx::clock::ManualClock;
    use eileen_stdx::rng::CoreRng;
    use serde_json::json;
    use tokio::sync::broadcast;
    use tokio::time::timeout;

    use super::*;
    use crate::mesh::hub::tests::{Bench, call, shim};

    /// A mesh that never says which computers there are.
    struct Silent(broadcast::Sender<MeshEvent>);

    impl Carry for Silent {
        fn machines(&self) -> Pending<'_, Vec<Machine>> {
            Box::pin(pending())
        }

        fn carry<'a>(&'a self, _: &'a MachineId, _: &'a str, _: Body) -> Pending<'a, Body> {
            Box::pin(pending())
        }

        fn events(&self) -> broadcast::Receiver<MeshEvent> {
            self.0.subscribe()
        }
    }

    fn asks(tool: &str) -> ToolCallRequest {
        let args = Untrusted::new(json!({}));
        ToolCallRequest {
            tool: ToolName::new(tool).unwrap(),
            args,
            ..call(shim(ShimRole::Session))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn calls_are_answered_beside_each_other_and_one_too_many_is_told_to_wait() {
        let mut bench = Bench::new().await;
        let (calls, taken) = channel::bounded("test.calls", MAX_WAITING);
        let backend = Arc::new(Carried(Silent(broadcast::channel(1).0)));
        let tools =
            MeshTools::new(backend, Arc::new(ManualClock::default()), CoreRng::from_seed(1));
        let _answers = spawn("test.door", answer(taken, tools, bench.lines.clone()));
        let id = |number: usize| CallId::from_parts(1, number.try_into().unwrap());
        for number in 0..=MAX_CALLS {
            calls.send((id(number), asks("mesh_list"))).await.unwrap();
        }
        // The next answer, whose it is and what it says.
        let mut next = async || {
            let envelope = timeout(Duration::from_secs(60), bench.servers.recv()).await.unwrap();
            let envelope = envelope.unwrap();
            let Effect::ToolReply { caller, call, result } = envelope.body else { panic!() };
            assert_eq!((envelope.ctx.call, caller), (Some(call), shim(ShimRole::Session)));
            let [Content::Text(text)] = &result.content[..] else { panic!("{result:?}") };
            (call, result.is_error, text.get().clone())
        };
        let (call, is_error, text) = next().await;
        assert_eq!((call, is_error), (id(MAX_CALLS), true), "the others wait for their computers");
        assert!(text.contains("Call again in a minute."), "{text}");
        let mut answered = Vec::new();
        for _ in 0..MAX_CALLS {
            answered.push(next().await.0);
        }
        answered.sort();
        assert_eq!(answered, (0..MAX_CALLS).map(id).collect::<Vec<_>>());
        // There is room again.
        calls.send((id(1_000), asks("mesh_lost"))).await.unwrap();
        let (call, is_error, text) = next().await;
        assert_eq!((call, is_error), (id(1_000), true));
        assert!(!text.contains("Call again in a minute."), "{text}");
    }
}
