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
