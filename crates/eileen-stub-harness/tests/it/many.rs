//! As many sessions as one computer may run, asked for at the same moment. A Mac starts children
//! one at a time, and there a start used to fail when four others were on their way already.

use std::sync::Arc;

use tokio::sync::Barrier;
use tokio::time::timeout;

use super::worker::{HANG, Scratch, cancel, start, worker};

/// The most agents that a Mesh node runs at once.
const MANY: usize = 32;

#[test]
fn as_many_sessions_as_a_computer_runs_start_at_the_same_moment() {
    // On worker threads, as the runtime runs.
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let together = Arc::new(Barrier::new(MANY));
        let mut starting = Vec::new();
        for _ in 0..MANY {
            let together = Arc::clone(&together);
            starting.push(eileen_rt::task::spawn("test.session", async move {
                let dir = Scratch::new();
                let mut worker = worker(&dir, "worker-hello.ndjson");
                together.wait().await;
                let _pid: u32 = start(&mut worker).await;
                (worker, dir)
            }));
        }
        let mut running = Vec::new();
        for one in starting {
            running.push(timeout(HANG, one).await.unwrap().unwrap());
        }
        for (mut worker, _dir) in running {
            cancel(&mut worker).await;
        }
    });
}
