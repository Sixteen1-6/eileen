//! `eileen run` in the session, with the Linux shell and the runtime's servers as the Linux arm
//! of `eileen-cli`'s wiring composes them: started in a helper process whose environment has the
//! session's bus and no `XDG_RUNTIME_DIR`, so that its sockets are in `/run/user/<euid>`, the
//! folder logind made for the session's user (#624's fallback), and stopped at SIGINT.
//! `tests/common/eileen_run.rs` says how the helper runs and what the test checks; `run_stop` in
//! `tests/it` is the same test on the private bus.
//!
//! The test skips, saying why, where `/run/user/<euid>` is missing or is not the user's own with
//! mode 0700, as `runtime_dir`'s do, and fails so in a logind session or in the lane
//! (`EILEEN_SESSION_STEP`). A guard removes what the run leaves in that folder's `eileen` folder,
//! and that folder too when the test made it.

use std::env::{var, var_os};
use std::process::id;

use eileen_dbus_linux::session_bus;

use super::on_bus;
use super::runtime_dir::{Leftovers, run_user};

#[path = "../../common/core_ports.rs"]
mod core_ports;
#[path = "../../common/eileen_run.rs"]
mod eileen_run;

use eileen_run::{Home, Running, owner_pipe};

/// The helper the test starts.
const HELPER: &str = "linux_session::run::helper";

#[tokio::test]
async fn eileen_run_serves_from_run_user_with_the_linux_shell_and_stops_at_sigint() {
    let Some(run_user) = run_user() else {
        let lane = var_os("EILEEN_SESSION_STEP");
        assert!(lane.is_none(), "session.sh's step {lane:?} runs in a logind session");
        return;
    };
    let address = var("DBUS_SESSION_BUS_ADDRESS").unwrap();
    let home = Home::new("session-run");
    // Made before the helper, so they drop after it: the sessions' pipe's first, then the
    // owner's, which removes the folder when the test made it.
    let mut leftovers = vec![Leftovers::new(&run_user, &owner_pipe(id()))];
    let mut run = Running::start(HELPER, home.path(), &address, None);
    let pipes = run.wired(&run_user).await;
    leftovers.insert(0, Leftovers::new(&run_user, &pipes[0]));
    run.on_bus(&session_bus().await.unwrap()).await;
    run.stops_at_sigint(&run_user, &pipes).await;
}

/// A helper's side: nothing unless a test started this binary as one. A plain test, since
/// `eileen run` builds its runtime itself.
#[test]
fn helper() {
    eileen_run::helper(core_ports::ports);
}
