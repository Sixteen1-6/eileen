//! The speech process: how it is started, and the task that owns it to its end.

use std::ffi::OsString;
use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, PoisonError};

use eileen_contracts::connectors::SidecarId;
use eileen_contracts::harness::SessionToken;
use eileen_supervisor::ipc::{JobKey, Jobs};
use eileen_supervisor::{Child, ChildSpec, SupervisorError, spawn};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::Shared;

/// The speech process's name: its executable's, beside Eileen's own, its manifest's and the logs'.
pub(crate) const BINARY: &str = "eileen-speech";

/// The variable that carries the process's token.
const TOKEN: &str = "EILEEN_SPEECH_TOKEN";

/// The variable that names the core, whose process the speech process checks the pipe's server
/// against before it sends its token.
const CORE_PID: &str = "EILEEN_CORE_PID";

/// The variable that names the run's data folder, in whose `models` folder the speech process
/// finds what `eileen-speech setup` put there.
const DATA_DIR: &str = "EILEEN_DATA_DIR";

/// How glibc's `malloc` is to give the speech process's freed memory back ([mallopt(3)]): a block
/// of 1 MiB or more is mapped on its own and unmapped when freed, and a heap's free end is kept up
/// to 64 MiB. Naming either also stops glibc from raising the first by itself, which kept some
/// 280 MB of weights the recognizer had freed (`onnx::open_file` in `eileen-speech`).
///
/// [mallopt(3)]: https://man7.org/linux/man-pages/man3/mallopt.3.html
const HEAP: [(&str, &str); 2] =
    [("MALLOC_MMAP_THRESHOLD_", "1048576"), ("MALLOC_TRIM_THRESHOLD_", "67108864")];

/// What of [`HEAP`] the process is started with: on Linux, what the environment it inherits does
/// not set already, since a variable added to a [`ChildSpec`] wins over the inherited one.
fn heap() -> impl Iterator<Item = (&'static str, &'static str)> {
    let ours = |name| cfg!(target_os = "linux") && std::env::var_os(name).is_none();
    HEAP.into_iter().filter(move |&(name, _)| ours(name))
}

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
    /// The run's data folder, a full path. The process is told it even when it is the usual one,
    /// so that the two never look in different folders.
    pub data_dir: PathBuf,
    /// Where its job is entered: the registry the pipe's [`crate::pipes::OsPipe`] reads.
    pub jobs: Jobs,
}

impl Launch for OsLaunch {
    fn launch(&self, token: &SessionToken) -> Result<Box<dyn Process>, SupervisorError> {
        let mut spec = ChildSpec::new(BINARY, &self.program)
            .args(&self.args)
            .args(["--pipe", &self.pipe])
            .envs([(TOKEN, token.expose()), (CORE_PID, &std::process::id().to_string())])
            .envs([(DATA_DIR, &self.data_dir)])
            .envs(heap());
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
    pub(super) fn start(shared: Arc<Shared>, token: SessionToken) -> Self {
        let (kill, killed) = oneshot::channel();
        let task = eileen_rt::task::spawn("speech.process", own(shared, token, killed));
        Self { task, kill: Some(kill) }
    }

    /// Starts killing it; its task ends once it is gone.
    pub(super) fn kill(&mut self) {
        self.kill = None;
    }
}

async fn own(
    shared: Arc<Shared>,
    token: SessionToken,
    mut killed: oneshot::Receiver<()>,
) -> Option<i32> {
    // What the process prints comes into this process's log. A full redactor counts the token
    // it refuses, and the process still runs: it keeps the token out of its own lines.
    let _secret = shared.setup.redactor.add_literal(token.expose());
    // The OS's error alone: the supervisor's own names the path, which can hold the user's name.
    let launched =
        shared.setup.launch.launch(&token).map_err(|SupervisorError::Spawn { source, .. }| source);
    let mut process =
        shared.starts.lock().unwrap_or_else(PoisonError::into_inner).check(launched)?;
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
