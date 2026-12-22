//! `eileen run` (BUILD.md sections 2.1, 3.3.15 and 3.5): the core process from its start to its
//! end. [`run`] finds the data folder, starts tracing, builds the process's tokio runtime, mints
//! the run's session id and the core's random seed, and runs the [`Driver`] with the core and
//! the components `eileen-cli` wires, until Ctrl+C or a component's failure ends it.
//!
//! - **Phases.** Every step that can fail before the core runs (the data folder, tracing, the
//!   runtime, the OS's random generator, on Linux adopting what the run's jobs orphan, the
//!   wiring with its servers' port and pipes) is
//!   checked first and reported as a [`CliError`], so a run that cannot start says why and
//!   starts no component. A run with a stub is refused in a folder a run without `--data-dir`
//!   would use before anything is written there.
//! - **Stopping.** The first Ctrl+C triggers the run's [`Shutdown`]: the driver stops stepping
//!   and gives the components [`Limits::stop_within`] to end, then aborts the rest. A second
//!   Ctrl+C drops the run at once, which aborts every component's task. A component that fails
//!   ends the run the same way, and its name is the error.
//! - **Panics.** A panic in the core's step is caught, so the runtime still stops within its
//!   deadline and the trace guard still writes the last lines; the run then fails.
//! - **Flags.** `--muted` resumes the core from a snapshot that holds only the mute: its first
//!   step turns capture off before it starts the speech process, so nothing the microphone gave
//!   until then is ever heard. `--console` runs the view of [`view`]. The composition root reads
//!   the flags that put a test's part in place of a real one (`--audio-source`, `--audio-sink`,
//!   `--stub-speech` and `--stub-harness`). `--replay-models` and `--test-harness` say they are
//!   not built yet rather than being ignored.
//!
//! Prior art read: Vector's `src/app.rs` (commit d34b1fc3b6, MPL-2.0; nothing taken), which
//! prepares the process (options, tracing, configuration), starts its topology, waits on the
//! first of a signal or a component's crash, and stops with a deadline, a second signal quitting
//! at once. Eileen keeps those phases and the two signals; the deadline and the crash watch are
//! the driver's own, so this module only joins the pieces.
//!
//! [`Driver`]: crate::driver::Driver
//! [`Limits::stop_within`]: crate::driver::Limits

use std::future::Future;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::ids::SessionId;
use eileen_contracts::ports::Component;
use eileen_contracts::record::CoreSnapshotV1;
use eileen_core::{CoreConfig, CorePorts};
use eileen_stdx::clock::{Clock, SystemClock};
use eileen_stdx::rng::CoreRng;
use eileen_trace::{ProcessKind, Redactor, TraceConfig, TraceError, names};

use eileen_supervisor::ipc::{Jobs, adopt_orphans};

use super::{CliError, RunArgs, incident};
use crate::driver::{Driver, Limits, RunError, Setup, Shutdown};

/// What the process's runtime is called: its threads are `eileen-worker`.
const RUNTIME_NAME: &str = "eileen";

/// How long the runtime waits for blocking tasks still running once the run has ended.
const RUNTIME_STOP_WITHIN: Duration = Duration::from_secs(2);

/// What the composition root builds for a run: the core's configuration and ports, and every
/// component.
pub struct Wired {
    /// The core's configuration, read at start.
    pub config: CoreConfig,
    /// The core's pure parts.
    pub ports: CorePorts,
    /// The components the driver starts.
    pub components: Vec<Box<dyn Component>>,
}

impl std::fmt::Debug for Wired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.components.iter().map(|c| c.name()).collect();
        f.debug_struct("Wired").field("components", &names).finish_non_exhaustive()
    }
}

/// What the run gives the composition root to wire with.
pub struct Root<'a> {
    /// Eileen's data folder.
    pub data_dir: &'a Path,
    /// The run's session id.
    pub session: SessionId,
    /// The process's redactor, which the log sinks share: every component that starts a process
    /// registers that process's secrets with it.
    pub redactor: &'a Arc<Redactor>,
    /// The process's clock, the one the core steps with.
    pub clock: &'a Arc<dyn Clock>,
    /// Every job Eileen starts its children in, which the servers check callers against.
    pub jobs: &'a Jobs,
}

impl std::fmt::Debug for Root<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Root").field("session", &self.session).finish_non_exhaustive()
    }
}

/// Runs `eileen run`: `wire` builds the core's configuration, its ports and the components
/// from the run's arguments and its [`Root`], inside the process's tokio runtime, so it can
/// make the servers' pipes; nothing it made has started yet when it fails. Returns once the run
/// has ended and every component's task with it.
///
/// # Errors
///
/// A flag not built yet, a start that failed before the core ran, or the component that ended
/// the run.
pub fn run(
    args: &RunArgs,
    wire: impl FnOnce(&RunArgs, &Root<'_>) -> Result<Wired, CliError>,
) -> Result<(), CliError> {
    not_built_flag(args)?;
    let data_dir = match &args.data_dir {
        Some(dir) => dir.clone(),
        None => incident::data_dir(std::env::var_os)?,
    };
    std::fs::create_dir_all(&data_dir).map_err(|e| CliError::Start("the data folder", e.kind()))?;
    stub_apart(args, &data_dir)?;
    let trace = eileen_trace::init(ProcessKind::Core, &TraceConfig::new(Some(logs(&data_dir))))
        .map_err(|error| CliError::Tracing(tracing_part(&error)))?;
    let runtime = eileen_rt::runtime::build(
        RUNTIME_NAME,
        None,
        eileen_rt::runtime::DEFAULT_MAX_BLOCKING_THREADS,
    )
    .map_err(|e| CliError::Start("the runtime", e.kind()))?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let session = mint_session(&*clock, random_bits()?);
    // The high half of 128 bits always fits.
    let rng = CoreRng::from_seed(u64::try_from(random_bits()? >> 64).unwrap_or_default());
    let jobs = Jobs::new();
    // Before the wiring, which can start the first child, and inside the runtime, whose task then
    // reaps the orphans. On Linux no caller from outside the run's jobs is let in without it.
    runtime
        .block_on(async { adopt_orphans() })
        .map_err(|error| CliError::Wiring(format!("adopting orphans: {error}")))?;
    let root = Root {
        data_dir: &data_dir,
        session,
        redactor: trace.redactor(),
        clock: &clock,
        jobs: &jobs,
    };
    let entered = runtime.enter();
    let Wired { config, ports, mut components } = wire(args, &root)?;
    let view = if args.console { Some(view::start(&mut components, io::stdout())?) } else { None };
    drop(entered);
    let snapshot = resumed(args);
    let setup = Setup { data_dir, session, clock, rng, snapshot, limits: Limits::DEFAULT };
    let shutdown = Shutdown::new();
    // A panic in the core's step unwinds out of `block_on`. It is caught so the runtime still
    // stops within its deadline and the trace guard still writes the last lines, which a plain
    // drop of the runtime would hold up with no deadline while a blocking task runs.
    let ran = panic::catch_unwind(AssertUnwindSafe(|| {
        runtime.block_on(until_stopped(
            Driver::new(config, ports, setup).run(components, shutdown.clone()),
            &shutdown,
            ctrl_c,
        ))
    }));
    if let Some(view) = view {
        runtime.block_on(view.finish());
    }
    // A blocking task cannot be cancelled, so the runtime waits a bounded time for any still
    // running. The trace guard outlives it, so the components' last lines are written.
    runtime.shutdown_timeout(RUNTIME_STOP_WITHIN);
    drop(trace);
    match ran {
        Ok(ran) => ran.map_err(CliError::from),
        Err(_) => Err(CliError::Stopped("the core panicked".to_owned())),
    }
}

/// What part of tracing failed, without the words of the error, which can quote the log folder.
const fn tracing_part(error: &TraceError) -> &'static str {
    match error {
        TraceError::Filter { .. } => "a log filter",
        TraceError::Logs { .. } => "the log folder",
        TraceError::AlreadyInitialised => "tracing, started twice",
    }
}

/// Runs `run` until it ends, triggering `shutdown` at the first `stop` and dropping `run` at
/// the second, which aborts every component's task.
async fn until_stopped<R, S, F>(run: R, shutdown: &Shutdown, mut stop: S) -> Result<(), RunError>
where
    R: Future<Output = Result<(), RunError>>,
    S: FnMut() -> F,
    F: Future<Output = ()>,
{
    let mut run = pin!(run);
    tokio::select! {
        biased;
        ran = &mut run => return ran,
        () = stop() => shutdown.trigger(),
    }
    tokio::select! {
        biased;
        ran = &mut run => ran,
        () = stop() => Ok(()),
    }
}

/// Resolves at the next Ctrl+C. Where the OS will not deliver it, never, after a warning: the
/// run still ends when a component fails, and the process can be stopped from outside.
async fn ctrl_c() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::warn!(name: names::SIGNAL_UNHEARD, signal = "ctrl_c", error = %error);
        std::future::pending::<()>().await;
    }
}

/// Refuses a flag of `eileen run` whose part is not built yet, rather than ignoring it.
fn not_built_flag(args: &RunArgs) -> Result<(), CliError> {
    let unbuilt = [
        // The responder accepts the brain's effects and reads no recording yet.
        (args.replay_models.is_some(), "eileen run --replay-models"),
        (args.test_harness, "eileen run --test-harness"),
    ];
    match unbuilt.into_iter().find(|(set, _)| *set) {
        Some((_, command)) => Err(CliError::NotBuilt { command }),
        None => Ok(()),
    }
}

/// Refuses a run with a stub in a folder a run without `--data-dir` would use, by whatever path
/// it is named: its scripted conversation would land among the user's own. A variable can be this
/// terminal's alone, so the folder each one gives counts, not only the one in use.
fn stub_apart(args: &RunArgs, data_dir: &Path) -> Result<(), CliError> {
    // As written where the OS gives no real path: for a folder that is not there, or on a volume
    // that cannot say one.
    let real = |dir: &Path| dir.canonicalize().or_else(|_| std::path::absolute(dir)).ok();
    let mut usual = incident::data_dirs(std::env::var_os);
    let stubbed = args.stub_speech.is_some() || args.stub_harness.is_some();
    if stubbed && usual.any(|usual| real(&usual) == real(data_dir)) {
        let reason = "--data-dir: a stub needs a folder of its own, not Eileen's usual one";
        return Err(CliError::Wiring(reason.to_owned()));
    }
    Ok(())
}

/// What the core resumes from: nothing yet but the mute `--muted` asks for, until the store keeps
/// checkpoints (section 3.3.16).
fn resumed(args: &RunArgs) -> Option<CoreSnapshotV1> {
    args.muted.then(|| CoreSnapshotV1 { v: 1, muted: true, ..CoreSnapshotV1::default() })
}

/// Where the core's log files go (section 2.13).
fn logs(data_dir: &Path) -> PathBuf {
    data_dir.join("logs")
}

/// 128 bits from the OS's random generator.
fn random_bits() -> Result<u128, CliError> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| CliError::Random)?;
    Ok(u128::from_le_bytes(bytes))
}

/// The run's session id: the wall clock's milliseconds and `random`.
fn mint_session(clock: &dyn Clock, random: u128) -> SessionId {
    let ms = u64::try_from(clock.wall().0 / 1_000).unwrap_or_default();
    SessionId::from_parts(ms, random)
}

impl From<RunError> for CliError {
    fn from(error: RunError) -> Self {
        match error {
            // Checked before any component starts.
            RunError::FamilyClaimedTwice { .. } => Self::Wiring(error.to_string()),
            RunError::Component { .. } | RunError::Panicked { .. } => {
                Self::Stopped(error.to_string())
            }
        }
    }
}

pub(crate) mod servers;
pub(crate) mod speech;
mod view;

#[cfg(test)]
mod tests;
