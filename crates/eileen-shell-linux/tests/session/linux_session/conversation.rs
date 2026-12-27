//! Slice S1's stub conversation in the session: the real `eileen`, with `eileen-speech` and
//! `eileen-stub-harness` for `claude`, started from an environment with the session's bus and no
//! `XDG_RUNTIME_DIR`, so that the core, the speech process and the brain's stub all meet in
//! `/run/user/<euid>`, the folder logind made for the session's user (#624's fallback), and
//! stopped at SIGINT. While it serves, its dispatcher closes a connection to each of its pipes
//! that ends without a hello, as it would any process's, and its hooks endpoint refuses its
//! brain's `Stop` hook from the test's process, which is in none of its jobs. Once it has stopped,
//! neither its speech process nor its brain runs on. `tests/common/conversation.rs` says what it
//! runs and checks; `run_stop::e2e` in `tests/it` is the same test in a runtime folder of its own,
//! and `run` here starts and stops the test's own copy of the Linux wiring from the same folder.
//!
//! - **Skips.** The test skips, saying why, where `/run/user/<euid>` is missing or is not the
//!   user's own with mode 0700, as `runtime_dir`'s do, and fails so in a logind session or in the
//!   lane (`EILEEN_SESSION_STEP`). The run takes the machine's owner's pipe,
//!   `eileen-dispatch-owner`, as an installed Eileen does, so where another Eileen holds it the
//!   run is refused at its start: the test says so, and skips, except in the lane, where it fails.
//! - **The shell.** The run has the Linux shell (`eileen-cli`'s `wiring`, #457), on the session
//!   bus whose address the test gives, and the test expects a connection of the run's process
//!   there, as `run` does of its helper's. It neither mutes nor unmutes the run: the session has
//!   neither a tray watcher nor a `GlobalShortcuts` portal, which `run_stop::e2e` plays on its own
//!   bus.

use std::env::var_os;

use eileen_dbus_linux::session_bus;
use eileen_runtime::cli::OWNER_PIPE;

use super::on_bus;
use super::runtime_dir::run_user;

#[path = "../../common/conversation.rs"]
mod talk;

use talk::{Folder, Sockets, programs};

#[tokio::test]
async fn eileen_answers_the_time_and_the_brain_in_the_session_from_run_user() {
    let lane = var_os("EILEEN_SESSION_STEP");
    let Some(run_user) = run_user() else {
        assert!(lane.is_none(), "session.sh's step {lane:?} runs in a logind session");
        return;
    };
    let Some(programs) = programs() else { return };
    let address = var_os("DBUS_SESSION_BUS_ADDRESS").unwrap();
    let folder = Folder::new("session", &programs);
    let mut sockets = Sockets::before(&run_user);
    let mut run = folder.starts(&[("DBUS_SESSION_BUS_ADDRESS", &address)]);
    if let Err(complaint) = run.answers().await {
        assert!(lane.is_none(), "another Eileen holds {OWNER_PIPE} in the lane: {complaint}");
        println!(
            "skipped: another Eileen holds {OWNER_PIPE} in {}: {complaint}",
            run_user.display()
        );
        return;
    }
    run.on_bus(&session_bus().await.unwrap()).await;
    let (speech, brains) = (run.speech().await, run.brains().await);
    // The owner's pipe is this run's when it is new in the folder, and checked then; the folder
    // is shared, so only the files of this run's pipes are checked.
    sockets.found(false, &speech);
    // A run that answered holds the owner's pipe, new in the folder or not, so both are this run's.
    sockets.close_a_silent_caller(&speech).await;
    for brain in &brains {
        brain.refuses_an_outsiders_hook(&folder).await;
    }
    run.reaps_orphans(&folder).await;
    run.stops().await;
    folder.knew_outsiders(brains.len());
    sockets.none_left();
    for process in speech {
        process.is_gone();
    }
    for brain in brains {
        brain.has_ended().await;
    }
    folder.spoke();
}
