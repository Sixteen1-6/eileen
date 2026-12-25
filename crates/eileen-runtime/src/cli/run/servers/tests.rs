//! The servers of a run: made before anything starts, sharing one registry, refusing a second
//! run's owner pipe, and serving no dispatcher where the OS has no pipes.

use std::path::Path;
use std::sync::Arc;

use eileen_platform::FakePathProbe;

use super::{NoOrigins, ServerParts};
use crate::dispatch::catalogue::core_tools;

#[cfg(target_os = "macos")]
mod callers;
mod session_file;

/// The parts of a run, with an owner's pipe of the test's own.
fn parts(owner_pipe: &str) -> ServerParts {
    ServerParts {
        probe: Arc::new(FakePathProbe::default()),
        origins: Arc::new(NoOrigins),
        tools: core_tools().unwrap(),
        owner_pipe: owner_pipe.to_owned(),
        session_file: None,
    }
}

#[test]
fn the_shim_is_the_executable_beside_eileen() {
    let exe = Path::new("install").join(format!("eileen{}", std::env::consts::EXE_SUFFIX));
    let shim = Path::new("install").join(format!("eileen-shim{}", std::env::consts::EXE_SUFFIX));
    assert_eq!(super::beside(&exe.to_string_lossy(), super::SHIM), shim.to_string_lossy());
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
#[tokio::test]
async fn an_os_with_no_pipes_serves_the_hooks_and_no_dispatcher() {
    use eileen_contracts::ids::SessionId;

    use crate::cli::run::tests::with_root;

    let made = with_root(SessionId::from_parts(1_790_000_000_000, 7), |root| {
        super::servers(root, parts("eileen-test-owner"))
    })
    .unwrap();
    let names: Vec<&str> = made.components.iter().map(|c| c.name()).collect();
    assert_eq!(names, ["loopback"], "a session's shim cannot connect, so no dispatcher");
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod os {
    //! On the OS's own pipes. This test binary starts itself as the run that makes the servers,
    //! in an environment of its own, where Linux's sockets go in a folder of the test's own. On
    //! macOS they go in the user's cache folder, under names that carry the test's process id.

    use std::env::{current_exe, temp_dir, var_os};
    use std::ffi::OsString;
    use std::process::id;
    use std::time::Duration;

    use eileen_contracts::core_io::ShimRole;
    use eileen_contracts::ids::{SessionId, WorkerSessionId};
    use eileen_supervisor::{ChildSpec, spawn};
    use tokio::io::AsyncReadExt as _;
    use tokio::time::timeout;

    use super::{ServerParts, parts};
    use crate::cli::CliError;
    use crate::cli::run::servers::{make, sessions_pipe};
    use crate::cli::run::speech::speech;
    use crate::cli::run::tests::with_root;
    use crate::paths::place::Grounds;
    use crate::sessions::Role;

    /// A guard against a hang, never a measurement.
    const HANG: Duration = Duration::from_secs(20);

    /// Set for the copy that makes the servers.
    const MAKER: &str = "EILEEN_SERVERS_TEST_MAKER";

    #[tokio::test]
    async fn the_servers_share_one_registry_and_a_second_owner_pipe_is_refused() {
        // Short, since a Linux socket's path under it holds 108 bytes.
        let dir = temp_dir().join(format!("e-servers-{}", id()));
        let _left_by_a_crash = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .unwrap();
        let spec = ChildSpec::new("test.servers", current_exe().unwrap())
            .args(["cli::run::servers::tests::os::as_the_run", "--exact", "--nocapture"])
            .envs([(MAKER, OsString::from("1")), ("XDG_RUNTIME_DIR", OsString::from(&dir))]);
        let mut child = spawn(&spec).unwrap();
        let mut said = String::new();
        let mut stdout = child.take_stdout().unwrap();
        timeout(HANG, stdout.read_to_string(&mut said)).await.expect("a hang").unwrap();
        let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
        let _best_effort = std::fs::remove_dir_all(&dir);
        assert!(status.success() && said.contains("1 passed"), "{status:?}: {said}");
    }

    /// The run's side of the test above; nothing unless that test started it.
    #[tokio::test]
    async fn as_the_run() {
        if var_os(MAKER).is_none() {
            return;
        }
        let session = SessionId::from_parts(1_790_000_000_000, u128::from(id()));
        let owner = format!("eileen-test-owner-{}", id());
        // One of the core's two tools, as a run brings that serves its own.
        let tools = parts(&owner).tools.split_off(1);
        let its_own = ServerParts { tools, ..parts(&owner) };
        let made = with_root(session, |root| make(root, its_own)).unwrap();
        let dispatcher = made.dispatcher.as_ref().expect("this OS has pipes");
        let served = format!("{dispatcher:?}");
        assert!(served.contains("tools: 1,"), "the tools the run brought, no others: {served}");

        let worker = WorkerSessionId::from_parts(1_790_000_000_001, 9);
        let (hook, shim) =
            made.sessions.open(worker, ShimRole::Worker(worker), Grounds::default()).unwrap();
        assert_eq!(shim.pipe, sessions_pipe(session), "the shim reaches this run's pipe");
        let loopback = format!("{:?}", made.loopback);
        assert!(loopback.contains(&format!(":{})", hook.port)), "the bound port: {loopback}");
        assert_eq!(made.sessions.hook_role(worker, hook.token.expose()), Some(Role::Worker));
        // Each server shows how many sessions its registry holds: the one just opened.
        for server in [loopback, format!("{dispatcher:?}")] {
            assert!(server.contains("open: 1"), "one registry: {server}");
        }

        let other = SessionId::from_parts(1_790_000_000_002, u128::from(id()));
        let again = with_root(other, |root| make(root, parts(&owner)));
        let Err(CliError::Wiring(why)) = again else { panic!("a second owner pipe is refused") };
        assert!(why.starts_with("the owner's dispatcher pipe"), "{why}");

        let speech_of_the_run = || with_root(session, |root| speech(root, None));
        let _held = speech_of_the_run().unwrap().expect("this OS has pipes");
        let Err(CliError::Wiring(why)) = speech_of_the_run() else {
            panic!("a speech pipe whose name is taken is refused")
        };
        assert!(why.starts_with("the speech pipe"), "{why}");
    }
}
