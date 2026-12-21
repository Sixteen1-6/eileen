//! `eileen run` with the Linux shell and the runtime's servers, as the Linux arm of `eileen-cli`'s
//! wiring composes them, started in a helper process on the private bus and stopped at SIGINT:
//! the desktop lane's `linux_session::run` without a logind session, its sockets in a runtime
//! folder of the test's own. `tests/common/eileen_run.rs` says how the helper runs and what the
//! test checks.

use std::fs;

use eileen_dbus_linux::testing::PrivateBus;

use crate::core_ports;

#[path = "../common/eileen_run.rs"]
mod eileen_run;

use eileen_run::{Home, Running};

/// The helper the test starts.
const HELPER: &str = "run_stop::helper";

#[tokio::test]
async fn eileen_run_with_the_linux_shell_stops_at_sigint_and_leaves_nothing() {
    let bus = PrivateBus::start();
    let home = Home::new("run-stop");
    let runtime_dir = home.path().join("run");
    fs::create_dir_all(&runtime_dir).unwrap();
    let mut run = Running::start(HELPER, home.path(), bus.address(), Some(&runtime_dir));
    let pipes = run.wired(&runtime_dir).await;
    run.on_bus(&bus.connect().await).await;
    run.stops_at_sigint(&runtime_dir, &pipes).await;
}

/// A helper's side: nothing unless a test started this binary as one. A plain test, since
/// `eileen run` builds its runtime itself.
#[test]
fn helper() {
    eileen_run::helper(core_ports::ports);
}
