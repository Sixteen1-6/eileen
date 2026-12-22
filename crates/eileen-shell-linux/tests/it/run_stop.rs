//! `eileen run` with the Linux shell and the runtime's servers, as the Linux arm of `eileen-cli`'s
//! wiring composes them, started in a helper process on the private bus and stopped at SIGINT:
//! the desktop lane's `linux_session::run` without a logind session, its sockets in a runtime
//! folder of the test's own. `tests/common/eileen_run.rs` says how the helper runs and what the
//! test checks.
//!
//! `e2e` runs the real `eileen` binary with slice S1's stubs the same way, in a runtime folder of
//! its own and with the private bus's address for the Linux shell #457 adds: the desktop lane's
//! `linux_session::conversation` without a logind session. `tests/common/conversation.rs` says
//! what it runs and checks. It is an `e2e` module, which nextest runs one at a time with a longer
//! slow-timeout (`.config/nextest.toml`), since the recording alone lasts 11 s.

use std::fs;

use eileen_dbus_linux::testing::PrivateBus;

use crate::core_ports;

#[path = "../common/conversation.rs"]
mod conversation;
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

mod e2e {
    use std::ffi::OsStr;

    use eileen_dbus_linux::testing::PrivateBus;

    use super::conversation::{Folder, Sockets, programs};

    #[tokio::test]
    async fn eileen_with_stubs_answers_and_stops_at_sigint_leaving_no_socket_or_speech_process() {
        let Some(programs) = programs() else { return };
        let bus = PrivateBus::start();
        let folder = Folder::new("it", &programs);
        let runtime_dir = folder.file("run");
        let mut sockets = Sockets::before(&runtime_dir);
        let envs = [
            ("XDG_RUNTIME_DIR", runtime_dir.as_os_str()),
            ("DBUS_SESSION_BUS_ADDRESS", OsStr::new(bus.address())),
        ];
        let mut run = folder.starts(&envs);
        run.answers().await.unwrap();
        let (speech, brains) = (run.speech(), run.brains());
        // The runtime folder is the test's own, so the owner's pipe there is this run's, and
        // whatever the stop leaves there is the run's too.
        sockets.found(true, &speech);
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
}
