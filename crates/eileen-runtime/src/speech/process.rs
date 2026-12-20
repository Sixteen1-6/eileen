//! The speech process: how it is started, and the task that owns it to its end.

use std::ffi::OsString;
use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use eileen_contracts::connectors::SidecarId;
use eileen_contracts::harness::SessionToken;
use eileen_supervisor::ipc::{JobKey, Jobs};
use eileen_supervisor::{Child, ChildSpec, SupervisorError, spawn};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// The speech process's name, for its manifest and for logs.
pub(super) const BINARY: &str = "eileen-speech";

/// The variable that carries the process's token.
const TOKEN: &str = "EILEEN_SPEECH_TOKEN";

/// The variable that names the core, whose process the speech process checks the pipe's server
/// against before it sends its token.
const CORE_PID: &str = "EILEEN_CORE_PID";

/// Starts speech processes: the supervisor in a running Eileen, stand-ins in a test.
pub trait Launch: Send + Sync {
    /// Starts one that proves itself with `token`.
    ///
    /// # Errors
    ///
    /// [`SupervisorError`] when the OS refuses.
    fn launch(&self, token: &SessionToken) -> Result<Box<dyn Process>, SupervisorError>;
}

/// A started process. Dropping it kills it.
pub trait Process: Send {
    /// Starts killing it.
    ///
    /// # Errors
    ///
    /// The OS's error.
    fn kill(&mut self) -> io::Result<()>;

    /// Waits for its end, and returns its exit code. Dropping the future loses nothing.
    fn wait(&mut self) -> Pin<Box<dyn Future<Output = io::Result<Option<i32>>> + Send + '_>>;
}

/// `eileen-speech`, started by the supervisor in the job its connections are checked against.
#[derive(Debug, Clone)]
pub struct OsLaunch {
    /// Its full path.
    pub program: PathBuf,
    /// Its arguments before the pipe's, such as the stub's transcripts.
    pub args: Vec<OsString>,
    /// The pipe's name.
    pub pipe: String,
    /// Where its job is entered: the registry the pipe's [`crate::pipes::OsPipe`] reads.
    pub jobs: Jobs,
}

impl Launch for OsLaunch {
    fn launch(&self, token: &SessionToken) -> Result<Box<dyn Process>, SupervisorError> {
        let mut spec = ChildSpec::new(BINARY, &self.program)
            .args(&self.args)
            .args(["--pipe", &self.pipe])
            .envs([(TOKEN, token.expose()), (CORE_PID, &std::process::id().to_string())]);
        spec.piped = false;
        spec.jobs = Some(self.jobs.clone());
        spec.job_key = Some(JobKey::Sidecar(SidecarId::Speech));
        Ok(Box::new(spawn(&spec)?))
    }
}

impl Process for Child {
    fn kill(&mut self) -> io::Result<()> {
        self.start_kill()
    }

    fn wait(&mut self) -> Pin<Box<dyn Future<Output = io::Result<Option<i32>>> + Send + '_>> {
        Box::pin(async { Ok(Self::wait(self).await?.code()) })
    }
}

/// A process and the task that owns it, which ends with its exit code once it is gone, or with
/// none when it never started.
pub(super) struct Running {
    pub(super) task: JoinHandle<Option<i32>>,
    /// Dropping it kills the process as well.
    kill: Option<oneshot::Sender<()>>,
}

impl Running {
    /// Starts a process that proves itself with `token`.
    pub(super) fn start(launch: Arc<dyn Launch>, token: SessionToken) -> Self {
        let (kill, killed) = oneshot::channel();
        let task = eileen_rt::task::spawn("speech.process", own(launch, token, killed));
        Self { task, kill: Some(kill) }
    }

    /// Starts killing it; its task ends once it is gone.
    pub(super) fn kill(&mut self) {
        self.kill = None;
    }
}

async fn own(
    launch: Arc<dyn Launch>,
    token: SessionToken,
    mut killed: oneshot::Receiver<()>,
) -> Option<i32> {
    let mut process = match launch.launch(&token) {
        Ok(process) => process,
        Err(SupervisorError::Spawn { source, .. }) => {
            tracing::warn!(error = %source, "the speech process could not be started");
            return None;
        }
    };
    let ended = tokio::select! {
        ended = process.wait() => Some(ended),
        _ = &mut killed => None,
    };
    let ended = match ended {
        Some(ended) => ended,
        None => match process.kill() {
            Ok(()) => process.wait().await,
            Err(error) => Err(error),
        },
    };
    // Dropping the process kills whatever an error left of it.
    ended.unwrap_or_else(|error| {
        tracing::warn!(%error, "the speech process's end could not be followed");
        None
    })
}
