//! The commands of BUILD.md section 3.5 that `eileen-runtime` implements, which `eileen-cli`
//! dispatches here: `run`, `say`, `status`, `jobs`, `about`, `setup`, `doctor` (every check but
//! `claude`), `voice` (forwarded to `eileen-speech.exe`), `trace`, `logs`, `incident`, `debug`,
//! `mcp-probe` and `bench`. `run` (its start and stop; [`run()`]), `incident show` and
//! `doctor machine` run so far.

pub(crate) mod incident;
mod machine;
mod process;
pub(crate) mod run;

pub use process::{Process, Root};
pub use run::servers::{
    NoOrigins, NoProbe, OWNER_PIPE, ServerParts, Servers, ShimUnnamed, servers, sessions_pipe,
    shim_path,
};
pub use run::speech::speech;
pub use run::{Wired, run};

use std::fmt;
use std::path::PathBuf;

use clap::{Args, Subcommand, ValueEnum};
use eileen_supervisor::{ChildSpec, run_in_place};

use crate::speech::BINARY;

/// Why a command of this crate failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CliError {
    /// The command exists, and WP2 has not built it yet.
    #[error("`{command}` is not built yet (WP2 builds it)")]
    NotBuilt {
        /// The command as the user typed it, without its arguments.
        command: &'static str,
    },
    /// A command this crate forwards to `eileen-speech`, which WP4 has not built yet.
    #[error("`{command}` is not built yet (WP4 builds it in eileen-speech)")]
    NotBuiltInSpeech {
        /// The command as the user typed it, without its arguments.
        command: &'static str,
    },
    /// A command this crate forwards to `eileen-speech` failed there, which said why.
    #[error("eileen-speech did not do it")]
    Speech,
    /// No user data directory can be located.
    #[error("Cannot find Eileen's data directory. Set EILEEN_DATA_DIR.")]
    NoDataDir,
    /// There are no incident bundles with both a manifest and a diagnostic lane.
    #[error("No incident has been captured yet.")]
    NoIncident,
    /// The bundle could not be read. Paths can contain personal data.
    #[error("Could not read the incident ({0}).")]
    IncidentRead(std::io::ErrorKind),
    /// The manifest does not parse or names another incident. The parser's message is dropped
    /// because it could quote the user's note.
    #[error("The incident manifest is invalid or its ID does not match the directory.")]
    InvalidManifest,
    /// One of the bundle's files exceeds the reader's memory budget.
    #[error("The incident's {0} is too large to summarise.")]
    IncidentTooLarge(&'static str),
    /// The diagnostic lane is empty or damaged.
    #[error("The incident's events.jsonl contains no readable spans or events.")]
    NoDiagnostics,
    /// The summary could not be written to standard output.
    #[error("Could not print the incident summary ({0}).")]
    IncidentOutput(std::io::ErrorKind),
    /// No folder for the machine-wide files can be located: which variables are missing.
    #[error("Cannot find the folder of Eileen's machine-wide files: {0}.")]
    NoMachineRoot(String),
    /// A doctor's report could not be written to standard output.
    #[error("Could not print the report ({0}).")]
    DoctorOutput(std::io::ErrorKind),
    /// A part `eileen run` needs before the core runs could not be made.
    #[error("Eileen could not start: {0} ({1}).")]
    Start(&'static str, std::io::ErrorKind),
    /// Tracing could not start: which part, never the error's words, which can quote the log
    /// folder.
    #[error("Eileen could not start its logs: {0}.")]
    Tracing(&'static str),
    /// The OS's random generator failed, so no session id was minted.
    #[error("Eileen could not start: the OS's random generator failed.")]
    Random,
    /// Another Eileen has the pipe that the owner's own sessions reach it by. On Windows a computer
    /// has one of these, elsewhere each of its users does.
    #[error("Eileen runs on this computer already.")]
    AlreadyRuns,
    /// A part the run needs could not be made, found before any component started: a server's
    /// pipe, the core's own tools, or two components that claim one family.
    #[error("Eileen could not start: {0}.")]
    Wiring(String),
    /// A component or the core ended the run. Names the component, never what it said.
    #[error("Eileen stopped: {0}.")]
    Stopped(String),
}

/// `eileen run`: start everything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Args)]
#[expect(clippy::struct_excessive_bools, reason = "one field per flag of `eileen run`")]
pub struct RunArgs {
    /// Use this data directory instead of the default.
    #[arg(long, value_name = "D")]
    pub data_dir: Option<PathBuf>,
    /// For tests: hear a WAV file instead of the microphone, as `wav:<file>`. The answers play
    /// through the speakers unless `--audio-sink` is given too.
    #[arg(long, value_name = "wav:F")]
    pub audio_source: Option<String>,
    /// For tests: write what Eileen says to a new WAV file instead of the speakers, as
    /// `capture:<file>`. Nothing is heard unless `--audio-source` is given too.
    #[arg(long, value_name = "capture:F")]
    pub audio_sink: Option<String>,
    /// For tests: hear a line of this file for each turn of the recording, with a tone for a
    /// voice, instead of the speech models. Needs `--audio-source` and a `--data-dir` other than
    /// the default.
    #[arg(long, value_name = "LINES", requires_all = ["audio_source", "data_dir"])]
    pub stub_speech: Option<PathBuf>,
    /// For tests: use the stub harness playing this script instead of the claude CLI. Needs a
    /// `--data-dir` other than the default.
    #[arg(long, value_name = "SCRIPT", requires = "data_dir", conflicts_with = "replay_models")]
    pub stub_harness: Option<PathBuf>,
    /// Answer brain and worker commands from the recordings in this folder.
    #[arg(long, value_name = "DIR")]
    pub replay_models: Option<PathBuf>,
    /// Start muted.
    #[arg(long)]
    pub muted: bool,
    /// Run without the HUD.
    #[arg(long)]
    pub no_hud: bool,
    /// Print what is heard, what Eileen says and the jobs, one line each.
    #[arg(long)]
    pub console: bool,
    /// With `--console`: also print the words that were not for Eileen, to see how she wrote her
    /// name. Only in a terminal, never into a file or a pipe.
    #[arg(long, requires = "console")]
    pub show_unnamed: bool,
    /// Enable the scenario runner's tool endpoint (never in normal runs).
    #[arg(long)]
    pub test_harness: bool,
}

/// `eileen say "<text>"`: a typed request into the running instance. Its `Debug` gives the
/// text's length only, because the text is the user's own words.
#[derive(Clone, PartialEq, Eq, Args)]
pub struct SayArgs {
    /// What to say to Eileen.
    pub text: String,
}

impl fmt::Debug for SayArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SayArgs").field("text_len", &self.text.len()).finish()
    }
}

/// The forms of `eileen jobs`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum JobsCommand {
    /// List the jobs.
    List,
    /// Follow one job's events.
    Tail {
        /// The job.
        id: String,
    },
    /// Cancel one job.
    Cancel {
        /// The job.
        id: String,
    },
}

/// The checks of `eileen doctor` the runtime runs; `eileen doctor claude` is the harness's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Subcommand)]
pub enum DoctorCheck {
    /// The microphone, the speakers and echo cancellation.
    Audio,
    /// Resolve, through `eileen-apps.exe doctor resolve`.
    Resolve {
        /// Check through this route only.
        #[arg(long, value_enum)]
        route: Option<ResolveRoute>,
    },
    /// Desktop control, through `eileen-desktop.exe`.
    Desktop,
    /// The machine profile: the facts, the plan with its reasons and the last benchmarks.
    Machine {
        /// Run the short benchmarks again.
        #[arg(long)]
        bench: bool,
    },
}

/// The routes `eileen doctor resolve --route` can name (section 2.7). `eileen-apps` has its own
/// copy, which this one is passed to: the core binary may not depend on the apps sidecar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ResolveRoute {
    /// Resolve's own MCP server.
    Mcp,
    /// The Lua bridge.
    Bridge,
}

/// `eileen trace ID | last`.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct TraceArgs {
    /// A turn or job id, or `last`.
    pub target: String,
}

/// The forms of `eileen incident`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Subcommand)]
pub enum IncidentCommand {
    /// List the incidents.
    List,
    /// Summarise the latest captured incident.
    #[command(arg(clap::Arg::new("target").value_parser(["last"])))]
    Show,
    /// Capture an incident now.
    Capture,
    /// Pack an incident to share.
    Pack,
}

/// The forms of `eileen debug`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Subcommand)]
pub enum DebugCommand {
    /// Live counters.
    Stats,
    /// The running tasks.
    Tasks,
    /// A dump of the flight recorder.
    Dump,
}

/// Eileen's data folder on this computer (section 2.15): the one `EILEEN_DATA_DIR` names, else the
/// user's usual one. It may not be there yet.
///
/// # Errors
///
/// [`CliError::NoDataDir`] when no variable that says where it is has a value.
pub fn data_dir() -> Result<PathBuf, CliError> {
    incident::data_dir(std::env::var_os)
}

const fn not_built(command: &'static str) -> Result<(), CliError> {
    Err(CliError::NotBuilt { command })
}

/// Runs `eileen say`.
pub fn say(_args: SayArgs) -> Result<(), CliError> {
    not_built("eileen say")
}

/// Runs `eileen status`.
pub const fn status() -> Result<(), CliError> {
    not_built("eileen status")
}

/// Runs `eileen jobs`.
pub fn jobs(_command: Option<JobsCommand>) -> Result<(), CliError> {
    not_built("eileen jobs")
}

/// Runs `eileen about`.
pub const fn about() -> Result<(), CliError> {
    not_built("eileen about")
}

/// Runs `eileen setup`.
pub const fn setup() -> Result<(), CliError> {
    not_built("eileen setup")
}

/// Runs `eileen doctor`, every check or one.
pub fn doctor(check: Option<DoctorCheck>) -> Result<(), CliError> {
    match check {
        Some(DoctorCheck::Machine { bench }) => machine::show(bench),
        _ => not_built("eileen doctor"),
    }
}

/// Runs `eileen voice ...`, which passes its arguments to `eileen-speech.exe voice`.
/// `eileen-speech` stands beside this process's image, takes this process's place where the OS can
/// do that, and says itself what went wrong.
///
/// # Errors
///
/// [`CliError::Wiring`] when it cannot be started, and [`CliError::Speech`] when it failed and
/// this process is still there to say so.
pub fn voice(args: Vec<String>) -> Result<(), CliError> {
    let speech = run::servers::beside_eileen(BINARY).map_err(CliError::Wiring)?;
    let spec = ChildSpec::new(BINARY, speech).args(["voice"]).args(args);
    match run_in_place(&spec) {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err(CliError::Speech),
        Err(why) => Err(CliError::Wiring(why.to_string())),
    }
}

/// Runs `eileen trace`.
pub fn trace(_args: TraceArgs) -> Result<(), CliError> {
    not_built("eileen trace")
}

/// Runs `eileen logs`.
pub const fn logs() -> Result<(), CliError> {
    not_built("eileen logs")
}

/// Runs `eileen incident`.
pub fn incident(command: Option<IncidentCommand>) -> Result<(), CliError> {
    match command {
        Some(IncidentCommand::Show) => incident::show(),
        _ => not_built("eileen incident"),
    }
}

/// Runs `eileen debug`.
pub const fn debug(_command: Option<DebugCommand>) -> Result<(), CliError> {
    not_built("eileen debug")
}

/// Runs `eileen mcp-probe`.
pub const fn mcp_probe() -> Result<(), CliError> {
    not_built("eileen mcp-probe")
}

/// Runs `eileen bench`, the developer probe (`eileen bench brain` is the harness's).
pub const fn bench() -> Result<(), CliError> {
    not_built("eileen bench")
}
