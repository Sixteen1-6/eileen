//! Model aliases resolved to full ids per CLI version (BUILD.md section 2.3, decision D53).
//!
//! `routing.models` maps Eileen's names (`fast`) to a vendor alias (`haiku`) or a full id
//! (`claude-haiku-5-5`). Aliases have moved between CLI builds, so the harness resolves each alias
//! the config names when a session first needs it, keeps the answers per CLI version in
//! `run/models.json` ([`ResolvedModels`]), resolves an alias again once the installed CLI's
//! version differs, and passes only full ids on command lines:
//! [`crate::session::session_files`] refuses a model that is not one.
//!
//! - **The model list first.** One CLI start answers the stream-json `initialize` request with
//!   every model it knows, each alias row with the full id it resolves to (`resolvedModel`):
//!   [`probe_list`] asks for it and reads only the alias and full id of each row, so no turn
//!   runs and no model is called. The reply also names the signed-in account: it is parsed
//!   with the rest of the reply into a value dropped once the rows are read, and never kept,
//!   logged or traced. Prior art: Zed's Claude Code adapter
//!   (`zed-industries/claude-code-acp`, `src/known-models.ts`, commit 37be4f3713) reads the
//!   same rows through the Agent SDK's `initializationResult()`.
//! - **One alias at a time after that.** A CLI that lists no full id for an alias (before
//!   `resolvedModel`, or an alias it does not list) is asked with a one-turn [`probe`] whose
//!   `system/init` reports the full id.
//! - A full id starts with [`FULL_ID_PREFIX`]; any other model text is an alias. So a config
//!   value that starts with `claude-` is passed as written and never probed. Both are checked
//!   before they reach a command line or the file: ASCII letters, digits, `-`, `.`, `_` and
//!   brackets only, at most [`MAX_MODEL_BYTES`], and never a leading `-`, which the CLI would read
//!   as a flag rather than the value of `--model`.
//! - Both probes start the CLI through `eileen_supervisor` in the Claude class, in the run's
//!   registry of jobs with no key (`HarnessConfig::jobs`), with no tools,
//!   no MCP server, no settings source and no session persistence, in the brain's environment
//!   allowlist with vendor memory, file checkpointing and connectors off, read stdout within the
//!   init deadline, and kill the process there with its stdin still open, then wait up to 10 s
//!   for it to go. The one-turn probe writes one user line and is killed at that turn's
//!   `system/init`, before the model's answer. Probes run one at a time and share one run
//!   folder, so one `resolve` runs at a time.
//! - The file is read with a size cap. A file that is missing, too large, malformed or written
//!   under another CLI version counts as no cache, and an entry that fails the checks above is
//!   probed again. With no CLI version known, nothing is read or written: the aliases are
//!   resolved for this run only. Nothing under a `.claude` folder is read, written or given to
//!   the probe.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_contracts::harness::BrainExit;
pub use eileen_contracts::harness::ResolvedModels;
use eileen_supervisor::watch::with_deadline;
use eileen_supervisor::{Child, ChildClass, ChildSpec, SupervisorError, spawn};
use eileen_trace::Redactor;
use serde_json::{Value, json};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader,
};
use tokio::process::{ChildStdin, ChildStdout};

use crate::HarnessConfig;
use crate::locate::{self, ClaudeVersion};
use crate::session::{probe_env, under_claude_folder};
use crate::stream::{self, Line};
use crate::tools::denied_tools;
use crate::worker::claude::reply_to;

/// The resolved aliases' file in the data folder's `run` folder (section 2.15).
pub const MODELS_FILE: &str = "models.json";

/// The most of [`MODELS_FILE`] that is read; a larger file counts as no cache.
pub const MAX_FILE_BYTES: u64 = 64 * 1024;

/// The longest alias or full id accepted.
pub const MAX_MODEL_BYTES: usize = 128;

/// What every Claude full id starts with. Any other model text is an alias to resolve.
pub const FULL_ID_PREFIX: &str = "claude-";

/// The probe's run folder, `run/model-probe`, whose `cwd` folder it starts in. Its name is also
/// the probe's `EILEEN_SESSION_ID`, as every session's id names its run folder.
pub const PROBE_FOLDER: &str = "model-probe";

/// The probe's one user line. The probe is killed at that turn's `system/init`, so the model
/// rarely sees it; when the kill comes late, the answer is a word.
pub const PROBE_PROMPT: &str = "Reply with the single word ready.";

/// The `request_id` of the model list probe's `initialize` request.
pub const LIST_REQUEST_ID: &str = "eileen_models_1";

/// The longest stdout line a probe reads. Its `system/init` lists no tool and no server, and
/// the `initialize` reply a few dozen models and commands, so both are far smaller.
const MAX_PROBE_LINE_BYTES: u64 = 1024 * 1024;

/// How long the probe's process has to exit after the kill.
const EXIT_DEADLINE: Duration = Duration::from_secs(10);

/// Why a model could not be resolved, read or kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ModelError {
    /// The model is neither a full id nor a name `routing.models` holds.
    #[error("the model is neither a full id nor a name in routing.models")]
    UnknownName,
    /// The name's alias has not been resolved under the installed CLI.
    #[error("the model's alias has not been resolved under the installed CLI")]
    Unresolved,
    /// The model text holds characters a command line could misread, or is too long.
    #[error("the model text is not a safe alias or full id")]
    BadModel,
    /// `HarnessConfig::data_dir` is relative or lies under a `.claude` folder.
    #[error("the data folder is not an absolute path outside any .claude folder")]
    DataDir,
    /// No search finds a CLI, and `HarnessConfig::claude_exe` is not an absolute path outside a
    /// `.claude` folder: there was none as Eileen started either.
    #[error("the claude executable has not been located")]
    NoExecutable,
    /// The file, or the probe's folder, could not be written.
    #[error("the models file or the probe's folder could not be written: {kind}")]
    Files {
        /// The OS's error.
        kind: io::ErrorKind,
    },
    /// The probe could not be started.
    #[error("the model probe could not be started: {kind}")]
    Spawn {
        /// The OS's error.
        kind: io::ErrorKind,
    },
    /// The probe's user line could not be written.
    #[error("the model probe's user line could not be written: {kind}")]
    Write {
        /// The OS's error.
        kind: io::ErrorKind,
    },
    /// No `system/init`, or no answer to the model list's `initialize`, came within the init
    /// deadline, or another session's probe held this one up for that long.
    #[error("the model probe gave no answer within {secs} s")]
    Deadline {
        /// The deadline, seconds.
        secs: u64,
    },
    /// The probe's stdout closed or failed before its answer.
    #[error("the model probe ended before its answer")]
    Ended,
    /// A stdout line passed the probe's size cap.
    #[error("a line of the model probe's output passed its size cap")]
    LineTooLong,
    /// The probe's `system/init` named no full id.
    #[error("the model probe's system/init named no full id")]
    NotFullId,
    /// The CLI answered the model list's `initialize` with an error.
    #[error("the claude CLI refused the model list's initialize request")]
    ListRefused,
}

impl ModelError {
    /// Why a brain whose model this error left without a full id never started, as its `Exited`
    /// says it (section 3.3.8).
    pub(crate) const fn brain_exit(self) -> BrainExit {
        match self {
            Self::NoExecutable | Self::Spawn { kind: io::ErrorKind::NotFound } => {
                BrainExit::CliNotFound
            }
            Self::Deadline { .. } => BrainExit::TimedOut,
            Self::UnknownName | Self::Unresolved | Self::BadModel | Self::NotFullId => {
                BrainExit::BadSetting
            }
            Self::DataDir
            | Self::Files { .. }
            | Self::Spawn { .. }
            | Self::Write { .. }
            | Self::Ended
            | Self::LineTooLong
            | Self::ListRefused => BrainExit::Other,
        }
    }
}

/// Whether `model` is a Claude full id: [`FULL_ID_PREFIX`] and more, in the safe characters.
#[must_use]
pub fn is_full_id(model: &str) -> bool {
    model.len() > FULL_ID_PREFIX.len() && model.starts_with(FULL_ID_PREFIX) && safe_text(model)
}

/// Whether `model` is an alias the probe may resolve: not a full id, in the safe characters.
#[must_use]
pub fn is_alias(model: &str) -> bool {
    !model.starts_with(FULL_ID_PREFIX) && safe_text(model)
}

/// Text that stays one value on a command line and in the file.
fn safe_text(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_MODEL_BYTES
        && !text.starts_with('-')
        && text.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'[' | b']')
        })
}

/// Where [`MODELS_FILE`] lives: `<data_dir>/run/models.json`.
#[must_use]
pub fn models_path(data_dir: &Path) -> PathBuf {
    data_dir.join("run").join(MODELS_FILE)
}

/// The full id a session's `model` names: a full id as it is, or a name in `routing` through
/// its value, a full id or an alias `resolved` holds.
///
/// # Errors
///
/// [`ModelError::UnknownName`] for anything else, [`ModelError::Unresolved`] for an alias not
/// resolved yet, and [`ModelError::BadModel`] for a value no command line may carry.
pub fn full_id(
    model: &str,
    routing: &BTreeMap<String, String>,
    resolved: &ResolvedModels,
) -> Result<String, ModelError> {
    if is_full_id(model) {
        return Ok(model.to_owned());
    }
    let target = routing.get(model).ok_or(ModelError::UnknownName)?;
    if is_full_id(target) {
        return Ok(target.clone());
    }
    if !is_alias(target) {
        return Err(ModelError::BadModel);
    }
    resolved.models.get(target).filter(|id| is_full_id(id)).cloned().ok_or(ModelError::Unresolved)
}

/// The aliases `routing` names that `resolved` lacks, each once, in order.
#[must_use]
pub fn to_probe<'a>(
    routing: &'a BTreeMap<String, String>,
    resolved: &ResolvedModels,
) -> BTreeSet<&'a str> {
    routing
        .values()
        .map(String::as_str)
        .filter(|value| is_alias(value) && !resolved.models.contains_key(*value))
        .collect()
}

/// The aliases resolved under `cli`, from [`MODELS_FILE`]: none when the file is missing, too
/// large or malformed, was written under another version, or the data folder fails
/// [`ModelError::DataDir`]'s check; entries that fail the alias or full id checks are left out.
pub async fn load(data_dir: &Path, cli: ClaudeVersion) -> ResolvedModels {
    let mut resolved = ResolvedModels { cli_version: cli.to_string(), models: BTreeMap::new() };
    if check_data_dir(data_dir).is_err() {
        return resolved;
    }
    let Ok(file) = tokio::fs::File::open(models_path(data_dir)).await else {
        return resolved;
    };
    let mut text = Vec::new();
    let read = file.take(MAX_FILE_BYTES + 1).read_to_end(&mut text).await;
    if read.is_err() || u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_FILE_BYTES {
        return resolved;
    }
    if let Ok(cached) = serde_json::from_slice::<ResolvedModels>(&text)
        && cached.cli_version == resolved.cli_version
    {
        resolved.models = cached.models;
        resolved.models.retain(|alias, id| is_alias(alias) && is_full_id(id));
    }
    resolved
}

/// Writes `resolved` to [`MODELS_FILE`] through a file beside it, renamed over it, so a reader
/// never sees half a file.
///
/// # Errors
///
/// [`ModelError::DataDir`], or [`ModelError::Files`] when a write fails.
pub async fn store(data_dir: &Path, resolved: &ResolvedModels) -> Result<(), ModelError> {
    check_data_dir(data_dir)?;
    let path = models_path(data_dir);
    let partial = path.with_extension("json.partial");
    let files = |error: io::Error| ModelError::Files { kind: error.kind() };
    let text = serde_json::to_vec_pretty(resolved)
        .map_err(|_| ModelError::Files { kind: io::ErrorKind::InvalidData })?;
    tokio::fs::create_dir_all(data_dir.join("run")).await.map_err(files)?;
    tokio::fs::write(&partial, text).await.map_err(files)?;
    tokio::fs::rename(&partial, &path).await.map_err(files)
}

/// What [`resolve`] found: every alias it could resolve, and what stopped it, if anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// The aliases resolved, from `known`, the file, the list or a probe, usable whatever
    /// `error` says.
    pub models: ResolvedModels,
    /// What left an alias asked for unresolved: the list's failure when a probe would only
    /// fail the same way, else the first probe that failed, else the write of [`MODELS_FILE`]
    /// that failed.
    pub error: Option<ModelError>,
}

/// Resolves under `cli` the aliases `routing` names: `only` when given, else all of them. It
/// starts from `known` and, under a known version, what [`MODELS_FILE`] holds for it. An alias
/// still missing comes from one [`probe_list`], which fills every missing alias it lists, and
/// one asked for and still missing after that from its own [`probe`]. The probes are skipped
/// when the list failed in a way they would repeat (the executable, the data folder, the start
/// or the deadline), and a probe that fails does not stop the next. The file is written again
/// when anything changed, so the next start does not ask again what this one resolved. Aliases
/// the config no longer names are dropped. With no `cli`, no file is read or written.
pub async fn resolve(
    cfg: &HarnessConfig,
    routing: &BTreeMap<String, String>,
    cli: Option<ClaudeVersion>,
    known: &ResolvedModels,
    only: Option<&str>,
) -> Resolution {
    let mut resolved = match cli {
        Some(cli) => load(&cfg.data_dir, cli).await,
        None => ResolvedModels::default(),
    };
    let named: BTreeSet<&str> = routing.values().map(String::as_str).collect();
    let cached = resolved.models.clone();
    for (alias, id) in &known.models {
        if is_full_id(id) {
            resolved.models.entry(alias.clone()).or_insert_with(|| id.clone());
        }
    }
    resolved.models.retain(|alias, _| named.contains(alias.as_str()));
    let mut changed = resolved.models != cached;
    let asked = |resolved: &ResolvedModels| -> BTreeSet<String> {
        let missing = to_probe(routing, resolved);
        missing
            .into_iter()
            .filter(|alias| only.is_none_or(|one| one == *alias))
            .map(str::to_owned)
            .collect()
    };
    let mut failed = None;
    if !asked(&resolved).is_empty() {
        match probe_list(cfg).await {
            Ok(listed) => {
                for alias in to_probe(routing, &resolved) {
                    if let Some(id) = listed.get(alias) {
                        resolved.models.insert(alias.to_owned(), id.clone());
                        changed = true;
                    }
                }
            }
            Err(error) if probes_repeat(&error) => failed = Some(error),
            // A CLI from before the list, or one that refused it: each alias gets its probe.
            Err(_) => {}
        }
    }
    if failed.is_none() {
        for alias in asked(&resolved) {
            match probe(cfg, &alias).await {
                Ok(id) => {
                    resolved.models.insert(alias, id);
                    changed = true;
                }
                Err(error) => failed = failed.or(Some(error)),
            }
        }
    }
    if changed
        && cli.is_some()
        && let Err(error) = store(&cfg.data_dir, &resolved).await
    {
        failed = failed.or(Some(error));
    }
    Resolution { models: resolved, error: failed }
}

/// Whether a probe would fail as the list did: both start the same executable in the same
/// folder with the same deadline.
const fn probes_repeat(error: &ModelError) -> bool {
    matches!(
        error,
        ModelError::NoExecutable
            | ModelError::DataDir
            | ModelError::Spawn { .. }
            | ModelError::Deadline { .. }
    )
}

/// Every alias the installed CLI lists with its full id: one CLI start whose `initialize`
/// reply must come within `HarnessConfig::init_deadline`, killed there and waited for up to
/// 10 s. Only the alias and full id of each row are read; a row that fails their checks is
/// left out.
///
/// # Errors
///
/// A [`ModelError`] naming the check, the spawn, the write or the read that failed.
pub async fn probe_list(cfg: &HarnessConfig) -> Result<BTreeMap<String, String>, ModelError> {
    let mut started = start_probe(cfg, list_argv()).await?;
    let deadline = cfg.init_deadline;
    let read = read_list(&mut started.stdin, BufReader::new(started.stdout));
    let found = with_deadline("claude.model_probe", deadline, read).await;
    // Stdin stays open through the kill: the kill, not the end of its input, ends the CLI.
    end(&mut started.child).await;
    drop(started.stdin);
    found.map_err(|_| ModelError::Deadline { secs: deadline.as_secs() })?
}

/// The aliases and full ids of the model rows in an `initialize` reply's `response`: each
/// row's `value` that is an alias, with its `resolvedModel` when that is a full id.
pub(crate) fn listed(response: &Value) -> BTreeMap<String, String> {
    let rows = response.get("models").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    rows.iter()
        .filter_map(|row| {
            let alias = row.get("value").and_then(Value::as_str)?;
            let id = row.get("resolvedModel").and_then(Value::as_str)?;
            (is_alias(alias) && is_full_id(id)).then(|| (alias.to_owned(), id.to_owned()))
        })
        .collect()
}

/// Writes the model list's `initialize` request, then reads stdout to its reply and gives the
/// listed models. A read that fails counts as the end of stdout.
pub(crate) async fn read_list(
    stdin: &mut (impl tokio::io::AsyncWrite + Unpin),
    mut stdout: impl AsyncBufRead + Unpin,
) -> Result<BTreeMap<String, String>, ModelError> {
    let line = json!({
        "type": "control_request",
        "request_id": LIST_REQUEST_ID,
        "request": { "subtype": "initialize" },
    });
    write_line(stdin, &line).await?;
    let mut buf = Vec::new();
    loop {
        let body = next_line(&mut stdout, &mut buf).await?;
        match reply_to(body, LIST_REQUEST_ID) {
            Some(Ok(response)) => return Ok(listed(&response)),
            Some(Err(())) => return Err(ModelError::ListRefused),
            None => {}
        }
    }
}

/// The full id the installed CLI gives `alias`: one probe session whose first `system/init`
/// must come within `HarnessConfig::init_deadline`, killed there and waited for up to 10 s.
///
/// # Errors
///
/// A [`ModelError`] naming the check, the spawn, the write or the read that failed.
pub async fn probe(cfg: &HarnessConfig, alias: &str) -> Result<String, ModelError> {
    if !is_alias(alias) {
        return Err(ModelError::BadModel);
    }
    let mut started = start_probe(cfg, probe_argv(alias)).await?;
    let deadline = cfg.init_deadline;
    let read = read_init(&mut started.stdin, started.stdout);
    let found = with_deadline("claude.model_probe", deadline, read).await;
    // Stdin stays open through the kill: the kill, not the end of its input, ends the CLI.
    end(&mut started.child).await;
    drop(started.stdin);
    let model = found.map_err(|_| ModelError::Deadline { secs: deadline.as_secs() })??;
    if is_full_id(&model) { Ok(model) } else { Err(ModelError::NotFullId) }
}

/// A probe's process and its pipes.
struct Started {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

/// Starts a probe with `argv`, after the checks every probe makes.
async fn start_probe(cfg: &HarnessConfig, argv: Vec<String>) -> Result<Started, ModelError> {
    check_data_dir(&cfg.data_dir)?;
    let claude_exe = locate::current(cfg).await;
    if !claude_exe.is_absolute() || under_claude_folder(&claude_exe) {
        return Err(ModelError::NoExecutable);
    }
    let cwd = cfg.data_dir.join("run").join(PROBE_FOLDER).join("cwd");
    tokio::fs::create_dir_all(&cwd)
        .await
        .map_err(|error| ModelError::Files { kind: error.kind() })?;
    let env = probe_env(&cfg.host, PROBE_FOLDER);
    let spec = ChildSpec {
        env_clear: true,
        cwd: Some(cwd),
        // In the run's jobs with no key, as section 3.1 has every child of the core: a caller
        // check then knows it as Eileen's, though as no session's.
        jobs: cfg.jobs.clone(),
        ..ChildSpec::new("claude.model_probe", &claude_exe)
            .args(argv)
            .envs(env.vars())
            .class(ChildClass::ClaudeSession)
    };
    let mut child = spawn(&spec).map_err(|SupervisorError::Spawn { source, .. }| {
        ModelError::Spawn { kind: source.kind() }
    })?;
    let _stderr = child.forward_stderr();
    if let (Some(stdin), Some(stdout)) = (child.take_stdin(), child.take_stdout()) {
        Ok(Started { child, stdin, stdout })
    } else {
        end(&mut child).await;
        Err(ModelError::Spawn { kind: io::ErrorKind::BrokenPipe })
    }
}

/// The model list's command line: the one-turn probe's, with no model named.
pub(crate) fn list_argv() -> Vec<String> {
    let mut argv = probe_argv("");
    if let Some(at) = argv.iter().position(|arg| arg == "--model") {
        argv.drain(at..at.saturating_add(2));
    }
    argv
}

/// The probe's command line: the stream-json protocol, the alias, and nothing to load or run.
pub(crate) fn probe_argv(alias: &str) -> Vec<String> {
    let disallowed = denied_tools(false).join(",");
    [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--model",
        alias,
        "--setting-sources",
        "",
        "--strict-mcp-config",
        "--tools",
        "",
        "--disallowedTools",
        &disallowed,
        "--permission-mode",
        "dontAsk",
        "--no-session-persistence",
        "--no-chrome",
    ]
    .map(str::to_owned)
    .into()
}

/// Writes the probe's user line, then reads stdout to the first `system/init` and gives its
/// model. A read that fails counts as the end of stdout.
async fn read_init(stdin: &mut ChildStdin, stdout: ChildStdout) -> Result<String, ModelError> {
    let line = json!({ "type": "user", "message": { "role": "user", "content": PROBE_PROMPT } });
    write_line(stdin, &line).await?;
    let mut reader = BufReader::new(stdout);
    let redactor = Redactor::new();
    let mut buf = Vec::new();
    loop {
        let body = next_line(&mut reader, &mut buf).await?;
        if let Line::Init(init) = stream::parse(body, &redactor) {
            return Ok(init.model);
        }
    }
}

/// Writes `line` and its line ending to a probe's stdin.
async fn write_line(
    stdin: &mut (impl tokio::io::AsyncWrite + Unpin),
    line: &Value,
) -> Result<(), ModelError> {
    let written = async {
        stdin.write_all(line.to_string().as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await
    };
    written.await.map_err(|error| ModelError::Write { kind: error.kind() })
}

/// The next line of a probe's stdout, without its line ending, read into `buf` with the size
/// cap. A read that fails counts as the end of stdout.
async fn next_line<'b>(
    reader: &mut (impl AsyncBufRead + Unpin),
    buf: &'b mut Vec<u8>,
) -> Result<&'b [u8], ModelError> {
    buf.clear();
    let read = reader
        .take(MAX_PROBE_LINE_BYTES + 1)
        .read_until(b'\n', buf)
        .await
        .map_err(|_| ModelError::Ended)?;
    if read == 0 {
        return Err(ModelError::Ended);
    }
    let body = buf.strip_suffix(b"\n").unwrap_or(buf);
    if u64::try_from(body.len()).unwrap_or(u64::MAX) > MAX_PROBE_LINE_BYTES {
        return Err(ModelError::LineTooLong);
    }
    Ok(body.strip_suffix(b"\r").unwrap_or(body))
}

/// Kills the probe's process tree and waits, within [`EXIT_DEADLINE`], for it to be gone.
async fn end(child: &mut Child) {
    // A failed kill means the process has already gone; the wait below sees it either way.
    let _killed: io::Result<()> = child.start_kill();
    let _exited = with_deadline("claude.model_probe_exit", EXIT_DEADLINE, child.wait()).await;
}

fn check_data_dir(data_dir: &Path) -> Result<(), ModelError> {
    if data_dir.is_absolute() && !under_claude_folder(data_dir) {
        Ok(())
    } else {
        Err(ModelError::DataDir)
    }
}

#[cfg(test)]
mod tests;
