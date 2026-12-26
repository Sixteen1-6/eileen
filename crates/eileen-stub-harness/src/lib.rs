//! A stand-in for `claude -p` in tests (BUILD.md sections 3.3.16 and 4.7): it speaks the same
//! stream-json and plays `StubScriptLine` scripts from `tests/harness-scripts/*.ndjson`, so CI
//! runs workers and the brain with no vendor CLI and no credentials. Development only. A lib and
//! the `eileen-stub-harness` binary.
//!
//! The stub takes `--stub-script <path>` ([`SCRIPT_ARG`]), then `EILEEN_STUB_SCRIPT` ([`SCRIPT_ENV`]),
//! then `stub.ndjson` in the session's scratch folder. This lets the brain keep its usual argv
//! and environment allowlist. Of the CLI's own arguments it heeds the one that lets a session enter
//! the CLI's bypass ([`ALLOW_BYPASS_ARG`]) and the four that its tier guard needs (`guard.rs`), and
//! ignores the others. The whole script is
//! loaded and checked before anything plays. Then each line plays in order: an `Event` is
//! written as one stream-json line, its `json` text exactly as the script holds it (key order
//! and number digits included); a `Delay` waits, a `Crash` exits with its code, `Malformed`
//! writes its bytes as one line, a `Narration` is written as an assistant text message whose
//! lines start with `> `, a `PermissionRequest` goes to the session's tier guard, and `AwaitUser`
//! holds until the next `user` line arrives on stdin. After the last line it waits for stdin to
//! close, as the CLI waits for its next turn.
//!
//! When `EILEEN_STUB_ENV_FILE` ([`ENV_FILE_ENV`]) names a file, the stub first appends its own
//! environment to it as one JSON object per run, so a test reads back exactly what the driver
//! spawned it with and how many times it was started.
//!
//! # Owns
//!
//! - Playing a script: its lines in order, held where the script waits for a user line, with its
//!   faults (crash, delay, malformed line).
//! - Answering the control requests the driver sends, whenever they arrive (before the first
//!   user line, between lines, during a delay or while held), as CLI 2.1.316 answers them
//!   before any user line: `interrupt` and `initialize` get a success `control_response` with
//!   their `request_id`, and `mcp_status` one whose `response` is `{"mcpServers": [...]}`, the
//!   `mcp_servers` of the script's first `system/init`. `set_permission_mode` gets one that names
//!   the mode the session is in from then on, which every later init of the script names too; for
//!   `bypassPermissions` that needs [`ALLOW_BYPASS_ARG`], and without it, or for a mode the CLI
//!   does not have, the reply is an error, as the CLI's documentation says. Any other request
//!   gets an error reply.
//!   The stub answers and plays on: an interrupt ends the delays of a turn that has begun, and
//!   the script holds what the CLI writes after one. The replies copy the `control_response`
//!   envelope Eileen sends the CLI (`docs/research/fixtures/wp3-approval/stdio-control.json`,
//!   `sent_to_cli`). No reply the CLI wrote to an interrupt, to `mcp_status` or to
//!   `set_permission_mode` has been recorded; WP3 acceptance 3's owner-run check records them,
//!   and they replace these.
//! - Asking the tier guard about a `PermissionRequest` line, as the CLI does before a tool runs:
//!   the `PreToolUse` hook of the session's settings file (`guard.rs`). When the CLI would run the
//!   call the script goes on, whose next lines say what it did. While the stub waits for the guard,
//!   for the hook's timeout at most, it answers nothing on stdin.
//! - The `stub_script` fuzz target's entry (`fuzz_entry`): scripts and stdin lines, both
//!   untrusted input (section 3.3.16 asks a fuzz target of every parser of its formats).
//! - The binary `eileen run --stub-harness` starts in place of the claude CLI ([`run`]).
//! - Recording its environment for a test ([`ENV_FILE_ENV`]).
//!
//! # Does not own
//!
//! - The scripts (`tests/harness-scripts/`, recorded and redacted from real sessions), the
//!   driver it stands in for (`eileen-harness`), or the script format (`eileen-contracts`).
//! - Playing what follows a guard's `ask` or `deny`, which `wp3/approval-contract` adds (`approve`
//!   through the shim, and the refusal the model reads, section 4.7). Until then a call that does
//!   not run ends the run, and nothing after it plays: never a silent allow.
//!
//! # Invariants
//!
//! - Event shapes match the real CLI's: the nightly contract test compares them with the
//!   scripts (`cargo xtask contract-claude` on the owner's PC, which WP3 builds).
//! - A script that does not load plays nothing; the error names its line.
//! - Every line played is one stdout line: `load` refuses a `Malformed` line whose bytes hold
//!   `\n` or `\r`, and an `Event` with a `\r` between its tokens.
//! - Every stdin line read is bounded ([`MAX_INPUT_LINE_BYTES`]), and so is the queue between
//!   the reader thread and the player.
//!
//! # Boundaries
//!
//! - Started by `eileen-harness` through the supervisor in tests; no shipped crate depends on it
//!   (development only: section 3.1's table and `process = "tests"` in its metadata; no
//!   repository check enforces it yet).
//! - May depend on `eileen-harness`, `eileen-contracts` and `eileen-stdx`; the lib uses the last
//!   two. Its tests use `eileen-harness` (to read its stdout back, and `ClaudeWorker` to run
//!   jobs against it), `eileen-supervisor` (to start it) and `eileen-trace` (the `Redactor`) as
//!   dev-dependencies only.
//! - Must not depend on `eileen-trace` (it writes only the protocol on stdout), `eileen-rt`,
//!   `eileen-runtime` or rmcp (section 3.1), or on a `-win` or `-linux` crate (check 15).
//! - Wire types: stream-json, the stdio control lines and the `PreToolUse` hook's request, as the
//!   claude CLI writes them.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-stub-harness`.
//! - Layers: unit tests of the player on in-memory stdio; integration tests that start the
//!   binary through the supervisor and read its stdout with `eileen_harness::stream`; the same
//!   with a tier guard and a session's own settings (`it::guard`); a corpus test over
//!   `tests/harness-scripts/`; the `stub_script` corpus replay (`it::fuzz_corpus`);
//!   the Claude drivers running against it (`it::worker` and `it::brain`, WP3 acceptance 2)
//!   and the model-alias probe (`it::models`, acceptance 6), which live here because Cargo
//!   names this package's binary only to its own tests.
//! - A bug here starts as a harness test that passes against the stub and fails against the
//!   real CLI.
//!
//! # Traps
//!
//! - A script holds redacted text only; the `Redactor` runs before a recording becomes one, and
//!   the corpus test checks it leaves every script line unchanged.
//! - A user line that arrives during a turn is kept for the next `AwaitUser`, where the CLI can
//!   also read it in that turn; one that arrives after the script's last line is
//!   [`RunError::ScriptEnded`].
//!
//! # Logs and tracing
//!
//! - None: it writes only the protocol on stdout, and one `Error:` line on stderr when it fails.
//!   The environment record is a test's file, written only when a test names one.
//!
//! # Do not change without a decision record
//!
//! - The script format (`StubScriptLine`, a contract type).

#![forbid(unsafe_code)]

#[doc(hidden)]
pub mod fuzz_entry;
mod guard;
mod play;
mod script;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;

use guard::Guard;
pub use play::{Ending, InputError, MAX_INPUT_LINE_BYTES};
pub use script::{Script, ScriptError, load};

/// The argument that names the script: `--stub-script <path>` or `--stub-script=<path>`. The stub
/// takes the claude CLI's own argv beside it.
pub const SCRIPT_ARG: &str = "--stub-script";

/// The claude CLI's argument without which a session never enters its bypass.
pub const ALLOW_BYPASS_ARG: &str = "--allow-dangerously-skip-permissions";

/// The environment variable that names the script when no argument does, so `ClaudeWorker` can
/// start the stub with exactly the argv it gives the claude CLI.
pub const SCRIPT_ENV: &str = "EILEEN_STUB_SCRIPT";

/// The environment variable that names a file the stub appends its environment to, one JSON
/// object of names and values per run, before it plays anything. Tests only: it holds the
/// session's tokens, and nothing but a test sets it.
pub const ENV_FILE_ENV: &str = "EILEEN_STUB_ENV_FILE";

/// The largest script read. The first scripts are a few kilobytes; a recording of a long
/// session stays far below this.
pub const MAX_SCRIPT_BYTES: u64 = 64 * 1024 * 1024;

/// How many stdin lines the reader keeps ahead of the player before it waits for it.
const INPUT_QUEUE: usize = 64;

/// The script named by `args` (the arguments after the program's name), else by `env` (the
/// value of [`SCRIPT_ENV`]). The argument wins when both name one. `--stub-script` with no
/// path after it names none.
#[must_use]
pub fn script_path(
    args: impl IntoIterator<Item = OsString>,
    env: Option<OsString>,
) -> Option<PathBuf> {
    let mut args = args.into_iter();
    let joined = format!("{SCRIPT_ARG}=");
    while let Some(arg) = args.next() {
        if arg == SCRIPT_ARG {
            return args.next().filter(|path| !path.is_empty()).map(PathBuf::from);
        }
        if let Some(path) = arg.to_str().and_then(|arg| arg.strip_prefix(joined.as_str())) {
            return (!path.is_empty()).then(|| PathBuf::from(path));
        }
    }
    env.filter(|path| !path.is_empty()).map(PathBuf::from)
}

/// Reads and loads the script at `path`.
pub fn read_script(path: &Path) -> Result<Script, RunError> {
    let read = |source| RunError::Read { path: path.to_owned(), source };
    let file = File::open(path).map_err(read)?;
    let mut text = String::new();
    file.take(MAX_SCRIPT_BYTES.saturating_add(1)).read_to_string(&mut text).map_err(read)?;
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_SCRIPT_BYTES {
        return Err(RunError::TooLarge { path: path.to_owned() });
    }
    Ok(load(&text)?)
}

/// A brain's allowlist omits the script variable. Only look for a local fixture in the
/// session's own scratch folder, since a worker may start in a repository.
fn scratch_script() -> Option<PathBuf> {
    let session = std::env::var_os("EILEEN_SESSION_ID")?;
    let cwd = std::env::current_dir().ok()?;
    let run = cwd.parent()?;
    if cwd.file_name()? != "cwd"
        || run.file_name()? != session
        || run.parent()?.file_name()? != "run"
    {
        return None;
    }
    let path = cwd.join("stub.ndjson");
    path.is_file().then_some(path)
}

/// Loads the selected script and plays it on stdout while a named thread reads stdin.
pub fn run() -> Result<Ending, RunError> {
    let path = script_path(std::env::args_os().skip(1), std::env::var_os(SCRIPT_ENV))
        .or_else(scratch_script)
        .ok_or(RunError::NoScript)?;
    let script = read_script(&path)?;
    if let Some(file) = std::env::var_os(ENV_FILE_ENV).filter(|file| !file.is_empty()) {
        record_env(Path::new(&file), std::env::vars_os())?;
    }
    let (queue, input) = mpsc::sync_channel(INPUT_QUEUE);
    // The reader is never joined: it may sit in a read of stdin when the script ends, and the
    // process ends with `main` whatever it is doing.
    let _reader = eileen_stdx::thread::spawn_named("stub-stdin", move || {
        play::read_input(io::stdin().lock(), &queue);
    })
    .map_err(RunError::Thread)?;
    let may_bypass = std::env::args_os().any(|arg| arg == ALLOW_BYPASS_ARG);
    let guard = Guard::of_session(std::env::args_os());
    let guard = guard.as_ref().map_err(|why| *why);
    play::play(&script, may_bypass, &input, guard, &mut io::stdout().lock())
}

/// Appends `vars` to `file` as one JSON object, names and values decoded lossily, so a file
/// that several runs append to holds one line per run.
fn record_env(
    file: &Path,
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Result<(), RunError> {
    let vars: BTreeMap<String, String> = vars
        .into_iter()
        .map(|(name, value)| {
            (name.to_string_lossy().into_owned(), value.to_string_lossy().into_owned())
        })
        .collect();
    let write = |source| RunError::EnvFile { path: file.to_owned(), source };
    let mut line = serde_json::to_string(&vars).map_err(|error| write(io::Error::other(error)))?;
    line.push('\n');
    let mut out = OpenOptions::new().create(true).append(true).open(file).map_err(write)?;
    out.write_all(line.as_bytes()).map_err(write)
}

/// Why the stub harness stopped without playing its script to the end.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// Neither the argument nor the environment named a script.
    #[error("no script: pass `--stub-script <path>` or set EILEEN_STUB_SCRIPT")]
    NoScript,
    /// The script could not be read.
    #[error("the script {} could not be read: {source}", .path.display())]
    Read {
        /// The script.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The script is larger than [`MAX_SCRIPT_BYTES`].
    #[error("the script {} is larger than MAX_SCRIPT_BYTES", .path.display())]
    TooLarge {
        /// The script.
        path: PathBuf,
    },
    /// The environment record could not be written.
    #[error("the environment record {} could not be written: {source}", .path.display())]
    EnvFile {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The script did not load.
    #[error(transparent)]
    Script(#[from] ScriptError),
    /// A `PermissionRequest` line in a session with no guard that the stub can ask.
    #[error(
        "line {line} is a PermissionRequest, and {why}; the run ends here and nothing was allowed"
    )]
    NoGuard {
        /// The 1-based line number.
        line: usize,
        /// Why there is none.
        why: &'static str,
    },
    /// The guard gave no answer about a `PermissionRequest` line, or one that the CLI takes for a
    /// failure.
    #[error(
        "line {line} is a PermissionRequest, and its guard gave no answer that the CLI takes: \
         {source}; the run ends here and nothing was allowed"
    )]
    Guard {
        /// The 1-based line number.
        line: usize,
        /// Why.
        source: io::Error,
    },
    /// The guard decided about a `PermissionRequest` line, and this stub does not play what comes
    /// of that yet: the run ends there, and nothing is allowed.
    #[error(
        "line {line} is a PermissionRequest, and the stub does not play yet what comes of the \
         guard's {decision}; the run ends here and nothing was allowed"
    )]
    NotPlayed {
        /// The 1-based line number.
        line: usize,
        /// What the guard decided, as it wrote it.
        decision: String,
    },
    /// The guard decided nothing about a call of a tool that the session does not list or does not
    /// have, so the CLI does not run it.
    #[error(
        "line {line} is a PermissionRequest that its guard left to the CLI, which does not run it: \
         --disallowedTools names {tool}, or the mode is dontAsk and --allowedTools does not list \
         it; the run ends here and nothing was allowed"
    )]
    NotListed {
        /// The 1-based line number.
        line: usize,
        /// The tool.
        tool: String,
    },
    /// Stdin carried a line that is not the protocol, or could not be read.
    #[error("stdin: {0}")]
    Input(#[from] InputError),
    /// A user line arrived after the script's last line: a turn the script does not have.
    #[error("a user line arrived after the script ended")]
    ScriptEnded,
    /// Stdout could not be written.
    #[error("stdout could not be written: {0}")]
    Output(io::Error),
    /// The thread that reads stdin did not start.
    #[error("the stdin reader did not start: {0}")]
    Thread(io::Error),
}

/// The `eileen-stub-harness` binary: plays the script and exits with the code a `Crash` line
/// gives, 0 when the script played, or 1 with the reason on standard error. Returns the
/// process's exit code, so no destructor is skipped.
#[must_use]
pub fn main() -> ExitCode {
    match run() {
        Ok(Ending::Crash(code)) => ExitCode::from(code),
        Ok(Ending::Played | Ending::InputClosed) => ExitCode::SUCCESS,
        Err(error) => match writeln!(io::stderr().lock(), "Error: {error}") {
            Ok(()) | Err(_) => ExitCode::FAILURE,
        },
    }
}

#[cfg(test)]
mod tests;
