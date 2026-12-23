//! The transport on the OS's own pipe, jobs and processes. This test binary starts itself twice:
//! as the core, in an environment of its own, and from there as the speech process.

use std::env::{args, current_exe, temp_dir, var_os};
use std::ffi::OsString;

use std::process::id;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::connectors::SidecarCmd;
use eileen_contracts::harness::SessionToken;
use eileen_rt::channel;
use eileen_supervisor::ipc::{IpcError, Jobs, Moment, Peer, PipeConn, PipeServer};
use eileen_supervisor::{ChildSpec, SupervisorError, spawn};
use eileen_trace::Redactor;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::timeout;

use super::{Heard, Rig, Stand, hello, nz, run};
use crate::pipes::{Image, OsPipe};
use crate::sessions::OsRandom;
use crate::speech::{Launch, Limits, OsLaunch, Process, Setup};

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// Set for the copy that runs as the core.
const CORE: &str = "EILEEN_SPEECH_TEST_CORE";

/// Runs the test `core_of_one_that_<what>` in a copy of this binary, where Linux's sockets go in a folder of the
/// user's own, and expects it to pass.
async fn as_the_core_of_one_that(what: &str) {
    // Short, since a Linux socket's path under it holds 108 bytes.
    let dir = temp_dir().join(format!("e-speech-{}-{what}", id()));
    let _left_by_a_crash = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let spec = ChildSpec::new("test.core", current_exe().unwrap())
        .args([&*format!("speech::tests::os::core_of_one_that_{what}"), "--exact", "--nocapture"])
        .envs([(CORE, "1".into()), ("XDG_RUNTIME_DIR", OsString::from(&dir))]);
    let mut child = spawn(&spec).unwrap();
    let mut said = String::new();
    let mut stdout = child.take_stdout().unwrap();
    timeout(HANG * 2, stdout.read_to_string(&mut said)).await.expect("a hang").unwrap();
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    let _best_effort = std::fs::remove_dir_all(&dir);
    assert!(status.success() && said.contains("1 passed"), "{status:?}: {said}");
}

/// The real launch, which also tells the test each token.
struct Telling {
    real: OsLaunch,
    token: Mutex<Option<SessionToken>>,
}

impl Launch for Telling {
    fn launch(&self, token: &SessionToken) -> Result<Box<dyn Process>, SupervisorError> {
        *self.token.lock().unwrap() = Some(token.clone());
        self.real.launch(token)
    }
}

/// The transport over a real pipe, whose speech processes are copies of this binary told `what`.
fn real(what: &str) -> (Rig, String, Arc<Telling>) {
    let (pipe, jobs) = (format!("eileen-speech-test-{}", id()), Jobs::new());
    let server = PipeServer::bind(&pipe).unwrap();
    let taken = PipeServer::bind(&pipe);
    assert!(matches!(taken, Err(IpcError::NameTaken { .. })), "a name in use is refused");
    let args = ["speech::tests::os::speech_process", "--exact", "--nocapture", "--", what];
    let launch = Arc::new(Telling {
        real: OsLaunch {
            program: current_exe().unwrap(),
            args: args.map(OsString::from).to_vec(),
            pipe: pipe.clone(),
            data_dir: temp_dir(),
            jobs: jobs.clone(),
        },
        token: Mutex::default(),
    });
    let image = Peer::open(id(), Moment::now()).unwrap().image().unwrap().unwrap();
    let setup = Setup {
        image: Image::new(image),
        launch: Arc::<Telling>::clone(&launch),
        random: Arc::new(OsRandom),
        redactor: Arc::new(Redactor::new()),
        limits: Limits::default(),
    };
    let (door, _unused) = channel::bounded("test.speech", nz(1));
    let pipe_end = Box::new(OsPipe { server, jobs });
    (run(pipe_end, setup, 64, Arc::<Stand>::default(), door), pipe, launch)
}

/// The speech process: connects and stays until its connection closes, or only stays.
#[tokio::test]
async fn speech_process() {
    let Some(token) = var_os("EILEEN_SPEECH_TOKEN") else { return };
    let given: Vec<String> = args().skip_while(|arg| arg != "--").skip(1).collect();
    let [what, flag, pipe] = given.as_slice() else { panic!("{given:?}") };
    assert_eq!(flag, "--pipe");
    if what == "stay" {
        // Until the core kills it.
        let _nobody_did = timeout(HANG, std::future::pending::<()>()).await;
        return;
    }
    let mut conn = PipeConn::connect(pipe).unwrap();
    let core = var_os("EILEEN_CORE_PID").unwrap();
    assert_eq!(core.to_str(), Some(&*conn.server_pid().unwrap().to_string()));
    let token = SessionToken::new(token.into_string().unwrap());
    conn.write_all(&hello(&token)).await.unwrap();
    let _closed = timeout(HANG, conn.read(&mut [0; 1])).await.expect("a hang");
}

#[tokio::test]
async fn a_real_speech_process_connects_and_is_followed_to_its_end() {
    as_the_core_of_one_that("connects").await;
}

#[tokio::test]
async fn core_of_one_that_connects() {
    if var_os(CORE).is_none() {
        return;
    }
    let (mut rig, ..) = real("connect");
    for cmd in [SidecarCmd::Start, SidecarCmd::Restart] {
        rig.tell(cmd).await;
        let connection = rig.taken().await;
        assert_eq!(rig.heard().await, Heard::Ready);
        drop(connection);
        assert_eq!(rig.heard().await, Heard::Exited(Some(0)), "it leaves with its connection");
    }
    rig.stop().await;
}

#[tokio::test]
async fn a_real_process_eileen_did_not_start_is_refused_with_the_right_token() {
    as_the_core_of_one_that("stays").await;
}

/// The core itself plays the other process: the right program, with the right token, and outside
/// the speech process's job.
#[tokio::test]
async fn core_of_one_that_stays() {
    if var_os(CORE).is_none() {
        return;
    }
    let (mut rig, pipe, launch) = real("stay");
    rig.tell(SidecarCmd::Start).await;
    let token = launch.token.lock().unwrap().clone().unwrap();
    let mut conn = PipeConn::connect(&pipe).unwrap();
    conn.write_all(&hello(&token)).await.unwrap();
    let closed = timeout(HANG, conn.read(&mut [0; 1])).await.expect("a hang");
    assert!(matches!(closed, Ok(0) | Err(_)), "{closed:?}");
    assert!(rig.nothing_to_take().await);
    rig.tell(SidecarCmd::HangDumpThenKill).await;
    assert!(matches!(rig.heard().await, Heard::Exited(_)), "the one that stayed is killed");
    rig.stop().await;
}
