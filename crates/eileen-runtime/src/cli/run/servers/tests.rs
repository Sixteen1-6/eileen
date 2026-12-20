//! The servers of a run: made before anything starts, sharing one registry, and refusing a
//! second run's owner pipe.

use std::path::Path;
use std::sync::Arc;

#[cfg(any(windows, target_os = "linux"))]
use eileen_contracts::core_io::{EffectFamily, ShimRole};
use eileen_contracts::ids::{SessionId, WorkerSessionId};
use eileen_contracts::jobs::CallOrigin;
use eileen_platform::FakePathProbe;
use eileen_stdx::clock::Clock;
use eileen_supervisor::ipc::Jobs;
use eileen_trace::Redactor;

#[cfg(any(windows, target_os = "linux"))]
use super::sessions_pipe;
use super::{ServerParts, servers};
use crate::cli::{CliError, Root};
use crate::dispatch::server::Origins;
#[cfg(any(windows, target_os = "linux"))]
use crate::paths::place::Grounds;
use crate::pipes::Image;

/// No session is doing anything.
struct Idle;

impl Origins for Idle {
    fn origin(&self, _session: WorkerSessionId) -> Option<CallOrigin> {
        None
    }
}

/// The parts of a run, with an owner's pipe of the test's own.
fn parts(owner_pipe: &str) -> ServerParts {
    ServerParts {
        probe: Arc::new(FakePathProbe::default()),
        origins: Arc::new(Idle),
        shim: Image::new("eileen-shim".to_owned()),
        owner_pipe: owner_pipe.to_owned(),
    }
}

fn with_root<T>(session: SessionId, use_root: impl FnOnce(&Root<'_>) -> T) -> T {
    let redactor = Arc::new(Redactor::new());
    let clock: Arc<dyn Clock> = Arc::new(eileen_stdx::clock::SystemClock::new());
    let jobs = Jobs::new();
    let root = Root {
        data_dir: Path::new("data"),
        session,
        redactor: &redactor,
        clock: &clock,
        jobs: &jobs,
    };
    use_root(&root)
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn the_servers_share_one_registry_and_a_second_owner_pipe_is_refused() {
    // The process's id keeps the pipes apart from another run of the tests on this machine.
    let session = SessionId::from_parts(1_790_000_000_000, u128::from(std::process::id()));
    let owner = format!("eileen-test-owner-{session}");
    let made = with_root(session, |root| servers(root, parts(&owner))).unwrap();
    let names: Vec<&str> = made.components.iter().map(|c| c.name()).collect();
    assert_eq!(names, ["loopback", "dispatcher"]);
    let families: Vec<&[EffectFamily]> = made.components.iter().map(|c| c.accepts()).collect();
    assert_eq!(families, [&[EffectFamily::Hook][..], &[EffectFamily::ToolReply][..]]);

    let worker = WorkerSessionId::from_parts(1_790_000_000_001, 9);
    let (hook, shim) =
        made.sessions.open(worker, ShimRole::Worker(worker), Grounds::default()).unwrap();
    assert_eq!(shim.pipe, sessions_pipe(session), "the shim reaches this run's pipe");
    assert_ne!(hook.port, 0, "the hooks post to the bound port");
    assert_eq!(
        made.sessions.hook_role(worker, hook.token.expose()),
        Some(crate::sessions::Role::Worker)
    );

    let other = SessionId::from_parts(1_790_000_000_002, u128::from(std::process::id()));
    let again = with_root(other, |root| servers(root, parts(&owner)));
    let Err(CliError::Wiring(why)) = again else { panic!("a second owner pipe is refused") };
    assert!(why.starts_with("the owner's dispatcher pipe"), "{why}");
    drop(made);
}

#[cfg(not(any(windows, target_os = "linux")))]
#[tokio::test]
async fn an_os_with_no_pipes_says_so_and_makes_no_server() {
    let made = with_root(SessionId::from_parts(1_790_000_000_000, 7), |root| {
        servers(root, parts("eileen-test-owner"))
    });
    let Err(CliError::Wiring(why)) = made else { panic!("no pipes, no servers") };
    assert_eq!(why, "the sessions' dispatcher pipe: this OS has no pipes for Eileen yet");
}
