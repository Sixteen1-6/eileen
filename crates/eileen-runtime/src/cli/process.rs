//! What a process of Eileen's that starts others has around its own work (BUILD.md sections 2.1,
//! 2.12 and 2.13): `eileen run`, and a Mesh node (section 6.13). [`Process::scope`] starts the
//! logs and the tokio runtime, mints the session id, does the work it is given and then stops all
//! of it in the other order, whether the work was done or could not start.
//!
//! - **Callers are told apart.** [`adopt_orphans`] comes before the work, which can start the
//!   first child, and [`end_run`] after everything else. Between them a caller check knows all
//!   that this process starts: on Linux it adopts what its jobs orphan, and on macOS it leaves the
//!   run's mark for other runs. Whoever uses [`Process::scope`] cannot forget either. Only a crash
//!   skips the second, and so does a panic anywhere but in [`Process::run`]'s work.
//! - **Room for its connections.** On macOS and Linux it lets itself have as many files open as
//!   its servers and children can need ([`allow_enough`]).
//! - **Full speed.** On Windows it opts out of being slowed down as a process in the background
//!   ([`opt_out_of_ecoqos`]).
//! - **Stopping.** The first stop signal triggers the [`Shutdown`] that the work was given
//!   ([`Process::run`]). A second Ctrl+C drops the work at once, and what ends when the work lets
//!   go of it. A task that it only spawned ends with the runtime, right after.
//! - **Stop signals.** Ctrl+C everywhere. On Unix also SIGTERM, which a log out, `systemctl
//!   --user stop` and `kill` send, and SIGHUP, which the terminal the process started in sends as
//!   it closes: by default each would end the process at once, with no stop for its parts and the
//!   last log lines unwritten. The OS often sends several for one stop (systemd SIGHUP
//!   after SIGTERM, a closing terminal SIGHUP twice), so once the work is stopping these two are
//!   logged and otherwise ignored. SIGQUIT keeps its default, which ends a process that hangs at
//!   once, with a core dump where the system keeps them. On Linux a stop signal the process
//!   started with ignored, as `nohup` leaves SIGHUP, stays ignored. On Unix they are listened
//!   for from before the work, so one that comes while its parts are made stops it once it runs.
//!   A `signal.received` names each stop signal heard.
//! - **Panics.** A panic in the work that [`Process::run`] runs is caught, so the runtime still
//!   stops within its deadline and the trace guard still writes the last lines; the work then
//!   fails.
//!
//! Prior art read: Vector's `src/signal.rs` (commit d34b1fc3b6, MPL-2.0; nothing taken) stops at
//! SIGINT and SIGTERM, quits at once at SIGQUIT, and reloads its configuration at SIGHUP, as a
//! daemon does. Eileen reloads nothing by signal and runs in the user's session, where SIGHUP
//! means the terminal has gone and no Ctrl+C can follow, so SIGHUP stops it.

use std::future::Future;
use std::mem;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::ids::SessionId;
use eileen_stdx::clock::{Clock, SystemClock};
use eileen_stdx::rng::CoreRng;
use eileen_supervisor::files::allow_enough;
use eileen_supervisor::ipc::{IpcError, Jobs, adopt_orphans, end_run};
use eileen_supervisor::qos::opt_out_of_ecoqos;
use eileen_trace::{ProcessKind, Redactor, TraceConfig, TraceError, TraceGuard, names};
use tokio::runtime::Runtime;

use super::CliError;
use crate::driver::Shutdown;

/// What the process's runtime is called: its threads are `eileen-worker`.
const RUNTIME_NAME: &str = "eileen";

/// How long the runtime waits for blocking tasks still running once the work has ended.
const RUNTIME_STOP_WITHIN: Duration = Duration::from_secs(2);

/// What a process gives the composition root to make its parts with.
pub struct Root<'a> {
    /// The process's data folder.
    pub data_dir: &'a Path,
    /// The session id of this run of the process.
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

/// Ends at a stop signal.
type StopAsked = Pin<Box<dyn Future<Output = ()>>>;

/// A process that starts others, while [`Process::scope`] does its work.
pub struct Process {
    data_dir: PathBuf,
    session: SessionId,
    clock: Arc<dyn Clock>,
    jobs: Jobs,
    /// Ends at the first stop signal since the process started, until a run waits for it.
    first_stop: Option<StopAsked>,
    runtime: Runtime,
    trace: TraceGuard,
}

impl std::fmt::Debug for Process {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Process").field("session", &self.session).finish_non_exhaustive()
    }
}

impl Process {
    /// Does `work` in this process, whose data folder `data_dir` is there already and is no other
    /// process's, since the logs go there too. When this returns, everything of the process has
    /// ended but itself.
    ///
    /// Call it once in a process, outside of a tokio runtime, since it starts its own.
    ///
    /// # Errors
    ///
    /// The part that could not be started, before `work`, or what `work` ends with.
    pub fn scope<T, E: From<CliError>>(
        data_dir: &Path,
        work: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let done = Self::until_ended(data_dir, adopt_orphans, work);
        // Last, once the runtime has stopped: a child that lives now was left behind.
        end_run();
        done
    }

    /// [`Process::scope`] until everything of it but the process has ended. `keeps_track` is
    /// [`adopt_orphans`], but in a test where it fails.
    fn until_ended<T, E: From<CliError>>(
        data_dir: &Path,
        keeps_track: impl FnOnce() -> Result<(), IpcError>,
        work: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let mut process = Self::start(data_dir, keeps_track)?;
        let done = work(&mut process);
        let Self { runtime, trace, .. } = process;
        // A blocking task cannot be cancelled, so the runtime waits a bounded time for any still
        // running. The trace guard outlives it, so the last lines are written.
        runtime.shutdown_timeout(RUNTIME_STOP_WITHIN);
        drop(trace);
        done
    }

    fn start(
        data_dir: &Path,
        keeps_track: impl FnOnce() -> Result<(), IpcError>,
    ) -> Result<Self, CliError> {
        let trace = eileen_trace::init(ProcessKind::Core, &TraceConfig::new(Some(logs(data_dir))))
            .map_err(|error| CliError::Tracing(tracing_part(&error)))?;
        if let Err(error) = opt_out_of_ecoqos() {
            tracing::warn!(name: names::QOS_REFUSED, error = %error);
        }
        // Before the first connection and the first child, whose pipes count too.
        if let Err(error) = allow_enough() {
            tracing::warn!(name: names::FILES_FEW, error = %error);
        }
        let runtime = eileen_rt::runtime::build(
            RUNTIME_NAME,
            None,
            eileen_rt::runtime::DEFAULT_MAX_BLOCKING_THREADS,
        )
        .map_err(|e| CliError::Start("the runtime", e.kind()))?;
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let session = mint_session(&*clock, random_bits()?);
        // Before the first child, and inside the runtime, whose task then reaps the orphans on
        // Linux. There and on macOS no caller from outside this process's jobs is let in without
        // it.
        runtime.block_on(async { keeps_track() }).map_err(|error| {
            CliError::Wiring(format!("keeping track of what it starts: {error}"))
        })?;
        // On Unix the stop signals are listened for from here, so one that comes while the parts
        // are made is heard once they run instead of ending the process at once.
        let first_stop = {
            let _entered = runtime.enter();
            stop_asked(Stop::First)
        };
        let first_stop: Option<StopAsked> = Some(Box::pin(first_stop));
        let (data_dir, jobs) = (data_dir.to_path_buf(), Jobs::new());
        Ok(Self { data_dir, session, clock, jobs, first_stop, runtime, trace })
    }

    /// Makes its parts, inside the runtime, so that they can bind ports and pipes.
    pub fn enter<T>(&self, make: impl FnOnce(&Root<'_>) -> T) -> T {
        let _entered = self.runtime.enter();
        make(&Root {
            data_dir: &self.data_dir,
            session: self.session,
            redactor: self.trace.redactor(),
            clock: &self.clock,
            jobs: &self.jobs,
        })
    }

    /// Runs `work` until it ends by itself, or until it is stopped (see the module). `what` is what
    /// the error calls it when it panics. The first run hears a stop signal from the start of the
    /// process on, and one after it from its own start on.
    ///
    /// # Errors
    ///
    /// What `work` ends with, and [`CliError::Stopped`] when it panicked.
    pub fn run<F, E>(&mut self, what: &str, work: impl FnOnce(Shutdown) -> F) -> Result<(), E>
    where
        F: Future<Output = Result<(), E>>,
        E: From<CliError>,
    {
        let shutdown = Shutdown::new();
        let (mut listened, mut next) = (self.first_stop.take(), Stop::First);
        let stops = move || {
            let stop = mem::replace(&mut next, Stop::Again);
            listened.take().unwrap_or_else(|| Box::pin(stop_asked(stop)))
        };
        // A panic in the work unwinds out of `block_on`. It is caught so the runtime still stops
        // within its deadline and the trace guard still writes the last lines, which a plain drop
        // of the runtime would hold up with no deadline while a blocking task runs.
        let ran = panic::catch_unwind(AssertUnwindSafe(|| {
            self.runtime.block_on(until_stopped(work(shutdown.clone()), &shutdown, stops))
        }));
        ran.unwrap_or_else(|_| Err(CliError::Stopped(format!("{what} panicked")).into()))
    }

    /// Random numbers for its parts, seeded by the OS's generator.
    ///
    /// # Errors
    ///
    /// [`CliError::Random`] when that fails.
    pub fn rng() -> Result<CoreRng, CliError> {
        // The high half of 128 bits always fits.
        Ok(CoreRng::from_seed(u64::try_from(random_bits()? >> 64).unwrap_or_default()))
    }

    /// Runs what is left to do once the work has ended.
    pub(super) fn block_on<F: Future>(&self, rest: F) -> F::Output {
        self.runtime.block_on(rest)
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
/// the second, which aborts every task it holds.
async fn until_stopped<R, E, S, F>(run: R, shutdown: &Shutdown, mut stop: S) -> Result<(), E>
where
    R: Future<Output = Result<(), E>>,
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

/// Which stop a stop signal asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// The run's: any stop signal asks the components to stop.
    First,
    /// The run is stopping: only Ctrl+C, the user's second press, drops it. On Unix SIGTERM and
    /// SIGHUP are logged and otherwise ignored, since the OS often sends several for one stop.
    Again,
}

/// Resolves at the next stop signal that asks for `stop`: SIGINT (Ctrl+C), SIGTERM or SIGHUP,
/// each of which `signal.received` names. Each is listened for from this call on, before the
/// future is first polled, so one that comes before the run is polled is heard. One the OS will
/// not deliver is never heard, after a warning, and on Linux one the process started with
/// ignored stays ignored: the run still ends at another, or when a component fails.
#[cfg(unix)]
fn stop_asked(stop: Stop) -> impl Future<Output = ()> {
    use tokio::signal::unix::SignalKind;

    let mut terminate = listen(SignalKind::terminate(), "sigterm");
    let mut hangup = listen(SignalKind::hangup(), "sighup");
    let mut interrupt = listen(SignalKind::interrupt(), "sigint");
    async move {
        loop {
            // SIGINT last, so the SIGTERM and SIGHUP of a burst are logged before a Ctrl+C
            // that comes with them ends the wait.
            let signal = tokio::select! {
                biased;
                () = heard(terminate.as_mut()) => "sigterm",
                () = heard(hangup.as_mut()) => "sighup",
                () = heard(interrupt.as_mut()) => "sigint",
            };
            tracing::info!(name: names::SIGNAL_RECEIVED, signal);
            if stop == Stop::First || signal == "sigint" {
                return;
            }
        }
    }
}

/// Listens for `kind` from now on. Where the OS will not deliver it, `None`, after a warning;
/// where it is ignored, as the one who started the run asked, `None`, and it stays ignored.
#[cfg(unix)]
fn listen(
    kind: tokio::signal::unix::SignalKind,
    name: &'static str,
) -> Option<tokio::signal::unix::Signal> {
    if ignored(kind) {
        return None;
    }
    tokio::signal::unix::signal(kind)
        .inspect_err(
            |error| tracing::warn!(name: names::SIGNAL_UNHEARD, signal = name, error = %error),
        )
        .ok()
}

/// Whether `kind` is ignored, as `nohup` leaves SIGHUP and a shell leaves SIGINT for a job it
/// starts in the background. Listening would replace that, so the run would stop at a signal
/// the one who started it asked it to ignore. From `/proc/self/status` on Linux; a signal
/// Eileen already listens for has a handler, so it is never ignored.
#[cfg(target_os = "linux")]
fn ignored(kind: tokio::signal::unix::SignalKind) -> bool {
    std::fs::read_to_string("/proc/self/status")
        .is_ok_and(|status| ignored_in(&status, kind.as_raw_value()))
}

/// Whether `kind` is ignored: never on a Unix other than Linux, which has no
/// `/proc/self/status` to say so.
#[cfg(all(unix, not(target_os = "linux")))]
const fn ignored(_kind: tokio::signal::unix::SignalKind) -> bool {
    false
}

/// Whether the `SigIgn` mask of a `/proc/<pid>/status` text has `signal`'s bit set. A text
/// with no such mask, or one that does not read, ignores nothing.
#[cfg(target_os = "linux")]
fn ignored_in(status: &str, signal: std::os::raw::c_int) -> bool {
    let mask = status
        .lines()
        .find_map(|line| line.strip_prefix("SigIgn:"))
        .and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok());
    let bit = u32::try_from(signal).ok().and_then(|signal| signal.checked_sub(1));
    mask.zip(bit).and_then(|(mask, bit)| mask.checked_shr(bit)).is_some_and(|rest| rest & 1 == 1)
}

/// Resolves when `listener` hears its signal; never with no listener, or once the runtime that
/// delivers it has stopped.
#[cfg(unix)]
async fn heard(listener: Option<&mut tokio::signal::unix::Signal>) {
    if let Some(listener) = listener
        && listener.recv().await.is_some()
    {
        return;
    }
    std::future::pending::<()>().await;
}

/// Resolves at the next stop signal, Ctrl+C, which asks for either stop.
#[cfg(not(unix))]
fn stop_asked(_stop: Stop) -> impl Future<Output = ()> {
    ctrl_c()
}

/// Resolves at the next Ctrl+C, which `signal.received` names. Where the OS will not deliver
/// it, never, after a warning: the run still ends when a component fails, and the process can
/// be stopped from outside.
#[cfg(not(unix))]
async fn ctrl_c() {
    match tokio::signal::ctrl_c().await {
        Ok(()) => tracing::info!(name: names::SIGNAL_RECEIVED, signal = "ctrl_c"),
        Err(error) => {
            tracing::warn!(name: names::SIGNAL_UNHEARD, signal = "ctrl_c", error = %error);
            std::future::pending::<()>().await;
        }
    }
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

#[cfg(test)]
mod tests;
