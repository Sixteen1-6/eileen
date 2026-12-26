//! `eileen run` (BUILD.md sections 2.1, 3.3.15 and 3.5): the core process from its start to its
//! end. [`run`] finds the data folder, starts the [`Process`] (its logs, its runtime, its session
//! id), draws the core's random seed, and runs the [`Driver`] with the core and the components
//! `eileen-cli` wires, until a stop signal or a component's failure ends it.
//!
//! - **Phases.** Every step that can fail before the core runs (the data folder, what
//!   [`Process::scope`] starts, the wiring with its servers' port and pipes) is
//!   checked first and reported as a [`CliError`], so a run that cannot start says why and
//!   starts no component. A run with a stub is refused in a folder a run without `--data-dir`
//!   would use before anything is written there.
//! - **Stopping.** The first stop signal ([`Process::run`]) triggers the run's `Shutdown`: the
//!   driver stops stepping and gives the components [`Limits::stop_within`] to end, then aborts
//!   the rest. A second Ctrl+C drops the run at once, which aborts every component's task. A
//!   component that fails ends the run the same way, and its name is the error.
//! - **Panics.** A panic in the core's step ends the run with an error, as [`Process::run`] says.
//! - **Flags.** `--muted` resumes the core from a snapshot that holds only the mute: its first
//!   step, which the driver gives it before any component starts, turns capture off before it
//!   starts the speech process, so nothing the microphone gave until then is ever heard, and the
//!   composition root keeps a real one closed until the unmute. `--console` runs the view of
//!   [`view`], and `--show-unnamed` lets it print the words that were not for Eileen, when the
//!   output is a terminal. The composition root reads the flags that put a test's part in place of
//!   a real one (`--audio-source`, `--audio-sink`, `--stub-speech` and `--stub-harness`): a run
//!   with any of them never opens the real microphone, and one with `--audio-sink` not the real
//!   speakers either. `--replay-models` and `--test-harness` say they are not built yet rather than being
//!   ignored.
//!
//! Prior art read: Vector's `src/app.rs` (commit d34b1fc3b6, MPL-2.0; nothing taken), which
//! prepares the process (options, tracing, configuration), starts its topology, waits on the
//! first of a signal or a component's crash, and stops with a deadline, a second signal quitting
//! at once. Eileen keeps those phases and the two signals; the deadline and the crash watch are
//! the driver's own, so this module only joins the pieces.
//!
//! [`Driver`]: crate::driver::Driver
//! [`Limits::stop_within`]: crate::driver::Limits

use std::io::{self, IsTerminal as _};
use std::path::Path;
use std::sync::Arc;

use eileen_contracts::ports::Component;
use eileen_contracts::record::CoreSnapshotV1;
use eileen_core::{CoreConfig, CorePorts};

use super::process::{Process, Root};
use super::{CliError, RunArgs, incident};
use crate::driver::{Driver, Limits, RunError, Setup};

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
        None => super::data_dir()?,
    };
    std::fs::create_dir_all(&data_dir).map_err(|e| CliError::Start("the data folder", e.kind()))?;
    stub_apart(args, &data_dir)?;
    Process::scope(&data_dir, |process| {
        let rng = Process::rng()?;
        let (setup, wired, view) = process.enter(|root| {
            let mut wired = wire(args, root)?;
            let shown = args.console.then(|| {
                let keys = view::terminal_keys(root.clock);
                let words = args.show_unnamed && io::stdout().is_terminal();
                view::start(&mut wired.components, &mut wired.config, io::stdout(), keys, words)
            });
            let setup = Setup {
                data_dir: root.data_dir.to_path_buf(),
                session: root.session,
                clock: Arc::clone(root.clock),
                rng,
                snapshot: resumed(args),
                limits: Limits::DEFAULT,
            };
            Ok::<_, CliError>((setup, wired, shown.transpose()?))
        })?;
        let Wired { config, ports, components } = wired;
        let ran = process.run("the core", |shutdown| async {
            let driver = Driver::new(config, ports, setup);
            driver.run(components, shutdown).await.map_err(CliError::from)
        });
        if let Some(view) = view {
            process.block_on(view.finish());
        }
        ran
    })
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
pub(crate) mod view;

#[cfg(test)]
mod tests;
