//! Eileen's drivers for vendor CLIs (BUILD.md sections 2.3, 2.5 and 3.3.8): Claude workers and
//! the Claude brain, the warm pool's session lifecycle, the brain benchmark, and the Codex, ACP,
//! `DeepSeek` and local routes as designed slots. The stream-json parser, each session's spawn
//! files, the CLI's location, `eileen doctor claude`, the single-session [`ClaudeWorker`] and
//! [`ClaudeBrain`], the session endpoints' lifecycle ([`session::endpoints`]), the model
//! aliases resolved per CLI version ([`models`]), the event shape comparison ([`contract`]),
//! coding jobs' worktrees and snapshots ([`git`]) and the component's worker sessions and brain
//! slots ([`component()`]) are built. The pool and the benchmark are still to come.
//!
//! # Owns
//!
//! - [`WorkerDriver`] and [`BrainBackend`] with their enum dispatch ([`AnyWorker`], [`AnyBrain`]),
//!   [`worker_for`], [`brain_for`] and [`brain_benchmark`].
//! - The harness [`component()`] (the brain's Primary, Spare and Fallback slots, the workers) and
//!   `eileen bench brain`, `eileen claude` and `eileen doctor claude` ([`cli`]).
//! - The typed stream-json parser and its mappings to `WorkerEvent` and `BrainEvent`
//!   ([`stream`]), the stdio control protocol's lines with the interrupt and the request for a
//!   permission mode that Eileen writes ([`stream::control`]), and the lines' shapes
//!   `cargo xtask contract-claude` compares ([`contract`]).
//! - The CLI's built-in tools ([`tools`]), and which of them no session gets: those that start
//!   agents, go on in the background or move the session to another folder.
//! - What each Claude session spawns with ([`session`]): its command line, settings file, MCP
//!   config and environment, the flag constants the nightly CLI drift job reads
//!   ([`session::CLAUDE_FLAGS`], [`session::CLAUDE_UNLISTED_FLAGS`]), and its endpoints'
//!   lifecycle over [`SessionEndpoints`] ([`session::endpoints`]).
//! - Finding the real `claude` executable ([`locate`]), again at every start of a process, since an
//!   update can move it: through npm's shim or the native installer's layout, with its version and
//!   the oldest Eileen runs ([`locate::MIN_CLI`]); and the full id each model alias names under that version, from the CLI's own model list or a one-turn
//!   probe, resolved when a session first needs it and kept in `run/models.json` under a known
//!   CLI version, or for the run only when the version is unknown ([`models`]). Off Windows, the
//!   toolchain folders a coding worker's `PATH` gets too ([`locate::toolchain_dirs`]).
//! - `eileen doctor claude` ([`cli::doctor`]): the CLI found, its version, `claude auth status`
//!   by exit code, the running sessions' versions and the toolchains a worker sees.
//! - Coding jobs' git ([`git`]): a fan-out child's worktree, and the snapshot ref under
//!   `refs/eileen/` a job editing in place records and restores.
//! - The messages of `codex app-server` ([`codex::wire`]), for a driver that is still to come.
//! - The `stream_json_line`, `control_message`, `codex_line`, `cli_locate` and `git_answer` targets
//!   in `fuzz_entry`.
//!
//! # Does not own
//!
//! - Decisions about jobs, sessions and approvals (`eileen-core`), starting processes
//!   (`eileen-supervisor`), build slots (`eileen-buildguard`), or the hook endpoint
//!   (`eileen-runtime`). `SessionSpec`, `JobBinding` and `BrainSlot` are contract types.
//!
//! # Invariants
//!
//! - Every vendor process and `git` call starts through `eileen_supervisor`, in a Job Object
//!   (`disallowed-methods` bans `Command::new`; check 14).
//! - No `git` call starts a program that a repository's settings name (a hook, a filter, a
//!   monitor), and none fetches (`git::tests::quiet`).
//! - Only Claude has drivers. Other routes are `RouteUnavailable` (`tests`).
//!   The brain gives one `Ready` after `initialize` and `mcp_status`, before any user line.
//!   Each turn needs an init listing only `eileen`, and takes an interrupt only from then on. One
//!   turn runs at a time, an interrupted one until its own `result`, and of the questions the
//!   core sends meanwhile only the newest is asked. The 30 s silence deadline survives dropped
//!   reads and pauses for outstanding Eileen tools (`eileen-stub-harness::it::brain` and
//!   `it::component_brain`).
//! - A brain's `Exited` says why it is gone (`BrainExit`, section 3.3.8): the core's order, or the
//!   error that ended it or kept it from starting, which is logged once every time.
//!   `DriverError::brain_exit` and `ModelError::brain_exit` list every error, so a new one has to
//!   choose its reason. A turn's `result` that reports a sign-in failure, or an account the vendor
//!   does not serve, ends the brain, since the CLI can stay up after one and nothing else would say
//!   why (`eileen-stub-harness::it::brain` and `it::component_brain`).
//! - A worker binds only after `mcp_status` lists `eileen` as connected. Any init that lacks
//!   that connection or reports an auto-memory folder (D77) ends the session before its first
//!   message, with a `worker.refused` log. It spawns through `eileen_supervisor` in the Claude
//!   class with exactly the session's environment, and its hook and shim tokens are registered
//!   with the process's redactor until its last stderr line is logged; only its scratch working
//!   folder is created, or a general job's in [`HarnessConfig::jobs_dir`], new for each job
//!   (`component::job_folders`), and a repository named as its working folder must exist; every
//!   write to it and every wait for its readiness, its job's first init or its exit has a
//!   deadline, which a dropped call does not start again; a write that fails or passes its
//!   deadline ends the session, since part of a line may have reached the CLI; cancel kills its
//!   Job Object and waits for the job to empty, also when a dropped call left it waiting for its
//!   own exit; `next_event` is cancel-safe; a spec asking for what the driver does not carry out
//!   yet (snapshots, worktrees, build slots, a job memory limit) is refused
//!   (`eileen-stub-harness::it::worker` and `it::first_turn`, `worker::claude::tests`).
//! - A session tells of a call to the model that got no answer by what the CLI itself marks or
//!   says, never by the model's words, and just before the line that says it. A call that is tried
//!   again has the CLI's wait, and one that ended its turn has none. That a call got through is
//!   told once, and only after one that failed. A limit that is used up is never told with a reset
//!   that is past (`stream::service::tests`, `stream::plan::tests`, the `stream_json_line` fuzz
//!   target, `worker::claude::tests::failed_turn`, `eileen-stub-harness::it::service`).
//! - `--model` carries only a full id: `session_files` refuses any other model text; the
//!   component resolves a session's model name in that session's task, before its spawn, one
//!   resolution at a time and only for that session's alias, while a name already resolved
//!   never waits; a stop, a cancel or the init deadline ends the wait, and a model it cannot
//!   resolve ends the session with an exit and no endpoints, after a refusal if the deadline had
//!   passed; the model list keeps only pairs one row names, whose alias and full id pass their
//!   checks, and reads nothing else of the `initialize` reply; the one-turn probe takes the id
//!   from its first `system/init` and kills the process there; and `run/models.json` counts only
//!   for the CLI version it was written under (`models::tests`, `component::model_ids::tests`,
//!   `eileen-stub-harness::it::models`, `it::component`, `it::component_brain`).
//! - A session's process enters the run's registry of jobs (`HarnessConfig::jobs`) under the
//!   session's own key while it lives, so the hook server and the dispatcher take its calls
//!   and its children's as that session's (`eileen-stub-harness::it::worker`, the session
//!   that enters the run's jobs under its key).
//! - What each session is doing is on record ([`Doing`]) from just before its turn or job is
//!   written to its process: a brain's turn until its end is read, a worker's job until it is
//!   cancelled or its process ends. From an interrupt on, a brain has no origin until every
//!   turn sent before it has ended, so a call left over from an interrupted turn is refused
//!   until then, and after that by its own id where the CLI sent one that the brain's driver
//!   read (`doing::tests`, `component::brains::tests`, `eileen-stub-harness::it::component` and
//!   `it::component_brain`).
//! - A session's endpoints are opened before each spawn with the role `shim_role` gives and the
//!   grounds `session::session_grounds` builds from the same rules as its files, into a copy of
//!   its spec; a refused `open` spawns and closes nothing, and `close` follows every
//!   end of a process whose `open` succeeded (`session::endpoints` and its tests). The
//!   component runs each worker session the core starts on a task of its own and gives the
//!   core one `Exited` for each session it starts or refuses: a cancel ends a session still
//!   starting at once, a command that finds its session's queue full cancels the session
//!   rather than being lost, and every session ends with the component, shut down or not
//!   (`eileen-stub-harness::it::component`).
//! - A stream-json line longer than `stream::MAX_LINE_BYTES` is malformed before it is parsed,
//!   an unknown `type` is `Unknown`, and a tool's input is redacted by the `Redactor` string by
//!   string before it is serialized and leaves the parser, at most 2 KB; the same line's shapes
//!   stay within `contract`'s caps (`stream::tests`, `contract::tests`, and the
//!   `stream_json_line` fuzz target).
//! - An interrupt is written only when `system/init` offers it, at most
//!   `stream::control::MAX_OPEN_REQUESTS` of a kind are open at once, and a `control_response`
//!   settles only a request Eileen sent and has not seen answered; one with no `request_id` is
//!   malformed, and one to a request that is not open settles nothing
//!   (`stream::control::SettleError::NotOpen`; `stream::control::tests`, and the
//!   `control_message` fuzz target).
//! - Only a worker's session that starts under the user's bypass mode
//!   ([`session::starts_in_bypass`]; never the brain or the librarian) enters the CLI's own bypass:
//!   before it is ready for its job, behind the same guard and `approve` tool as any other, and
//!   until it is told that the mode is over. It is said to be out of the bypass only when the CLI
//!   named the mode it is in. One whose CLI refuses to go back, names another mode or does not
//!   answer in time is ended instead, and so is any session whose `system/init` names another mode
//!   than it is to be in, but for a later turn of one that is to be in the bypass. A recycle never
//!   brings the mode back (`session::tests::bypass`, `worker::claude::tests::bypass`,
//!   `worker::claude::control::tests`, `session::endpoints::tests`,
//!   `eileen-stub-harness::it::bypass`).
//! - Every session spawns with `--setting-sources ""`, `--strict-mcp-config`, `--permission-mode
//!   dontAsk`, the `approve` permission-prompt tool, the subagent tools disallowed, vendor memory,
//!   file checkpointing, workflows, background tasks and the watch for a mod that its agent writes
//!   off, `MAX_MCP_OUTPUT_TOKENS` set, and its tokens only in its environment, never in a file or on
//!   the command line; the brain also turns auto-compaction off, loads its `eileen` tools up front
//!   (`alwaysLoad`), and gets no built-in tool and no third-party MCP server; the brain and the
//!   librarian get only the constructed allowlist, a worker the user's environment minus the
//!   denylist, and a coding one the toolchain folders its `PATH` lacks, last off Windows, where no
//!   folder added can shadow a system tool; one already on `PATH` keeps its place (sections 2.3, 2.5
//!   and 2.12; `session::tests`). Every path a session is given is absolute and none lies under a
//!   `.claude` folder. A third-party MCP server reaches only the job kinds its config entry names.
//! - The CLI found is npm's package binary or the native installer's, never the Claude desktop
//!   app's bundled copy or another `claude` on `PATH`, and never lies under a `.claude` folder;
//!   a `PATH` folder under one is refused before anything in it is looked at. On Unix a folder
//!   searched off `PATH`, npm's prefix or nvm's, is an absolute one, and a CLI there that another
//!   user could change, or lead to another file, is passed over
//!   (`locate::tests::the_desktop_app_copy_is_refused`,
//!   `locate::tests::a_bare_claude_exe_in_another_folder_is_passed_over`,
//!   `locate::tests::a_folder_under_the_users_claude_folder_is_never_searched`,
//!   `locate::unix::tests::a_claude_another_user_could_change_is_passed_over_off_path_alone`).
//! - `eileen doctor claude` reads `claude auth status` by its exit code only, never its output,
//!   and any exit code but 0 gets the `claude auth login` suggestion with nothing else started
//!   (`cli::doctor::tests::a_signed_out_cli_gets_the_login_suggestion_and_nothing_else_runs`,
//!   `cli::doctor::tests::any_non_zero_exit_of_auth_status_gets_the_login_suggestion`); every
//!   probe runs as a tool in a coding worker's environment, built by the same code as a
//!   worker's, with a deadline, and the CLI and the toolchains are looked for on that
//!   environment's `PATH`
//!   (`cli::doctor::tests::auth_status_runs_in_the_worker_environment_with_a_deadline`,
//!   `cli::doctor::tests::the_toolchains_are_looked_for_on_the_path_a_worker_gets`, and the
//!   version and vswhere probes in their own tests).
//! - Denials are read from the stream, and an `approve` call that errored, timed out or lost its
//!   server counts as one when the guard asked about the call (section 2.5;
//!   `stream::tests::failed_approve_calls_count_as_denials` and
//!   `stream::tests::a_failed_call_the_guard_did_not_ask_about_is_no_denial`).
//!
//! # Boundaries
//!
//! - Called by `eileen-cli` (the component) and `eileen-stub-harness`.
//! - May depend on `eileen-supervisor`, `eileen-buildguard`, `eileen-rt`, `eileen-contracts`,
//!   `eileen-stdx` and `eileen-trace`, and on `tokio` for IO and deadlines.
//! - Must not depend on `eileen-core` or `eileen-runtime` (the core decides), `eileen-mcp` or
//!   rmcp (section 3.1), or on a `-win` or `-linux` crate (check 15).
//! - Wire types: the vendors' CLI flags and protocols (stream-json for Claude), which only this
//!   crate knows (section 3.1); Eileen's side of them is contract types.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-harness`; the worker's runs against the stub:
//!   `cargo xtask test -p eileen-stub-harness worker`.
//! - Layers: unit tests for the parser and the flags, with insta snapshots of each session kind's
//!   command line, settings file and MCP config (the parser's against the lines CLI 2.1.304
//!   wrote in WP3's approval contract test, copied under `tests/fixtures/wp3-approval/`), runs
//!   against `eileen-stub-harness`, the CLI's location against fake npm and native layouts in a
//!   temporary folder, `ClaudeWorker` against the stub in `eileen-stub-harness::it::worker`
//!   (there because Cargo names the stub's binary only to its own package's tests), the
//!   endpoints' lifecycle against a fake registry (`session::endpoints::tests`), the component
//!   against the stub and a fake registry (`eileen-stub-harness::it::component`), the event
//!   shapes against every harness script (`contract::tests`), worktrees and snapshots against
//!   the real `git` in temporary repositories (`git::tests`), the doctor
//!   against a scripted probe runner, its supervised runner against
//!   this test binary run again as a chatty child
//!   (`cli::doctor::tests::the_supervised_runner_reads_a_real_child_to_its_exit`: exit code,
//!   the 4 KB cap on standard output, standard error drained), the four fuzz targets with their
//!   corpora replayed in `it::fuzz_corpus`, and `real_claude::` tests on the owner's PC
//!   (`it::real_claude`: the worker's start against the signed-in CLI, and a session under the
//!   user's bypass mode, whose list of tools is to be checked with each new CLI). The
//!   kill when a probe's deadline passes is dropping the supervised child, which
//!   `eileen-supervisor`'s own tests cover (dropping a child kills its job), since testing it
//!   here would need a real-time wait.
//! - A bug here starts as a stream-json line that became `Unknown`, or a session whose init
//!   lists a server it should not.
//!
//! # Traps
//!
//! - The real executable is resolved through the npm shim or the native layout, never the
//!   desktop app's copy. npm writes `claude.cmd`, `claude.ps1` and a shell script side by side;
//!   the `.cmd` and `.ps1` quote paths relative to their folder (`%dp0%`, `%~dp0`, `$basedir`).
//!   Only a legacy shim naming the package's `cli.js` can fall back to `bin\claude.exe`.
//!   A broken executable reference rules out that fallback.
//! - `claude auth status` prints the account's email and organisation, so the doctor reads its
//!   exit code only: standard output is null, and standard error is drained and dropped
//!   (`ChildSpec::raw_stderr`), since the supervisor would otherwise forward each line into
//!   tracing. Only exit code 0 is recorded as signed in, so every other code is read as signed
//!   out.
//! - On Windows tokio reads each child pipe on a blocking-pool thread, and a probe reads its
//!   standard output while draining its standard error, so the doctor's runtime needs two
//!   blocking threads (`cli::doctor::BLOCKING_THREADS`); with one, a child that fills its
//!   standard error stalls until the deadline.
//! - Windows links count too: a `claude.exe` in a `PATH` folder can be a symbolic link or sit
//!   behind a junction, so `locate` follows each link by reading it, checking every target by
//!   name before anything there is looked at, rather than canonicalizing, which would open
//!   whatever the link leads to.
//! - CI never holds vendor credentials, and no code path opens a vendor credential file.
//! - Only a CLI from [`locate::MIN_CLI`] on blocks a tool call when its guard hook fails, so every
//!   init's version is checked, and a session that gives output before a readable init is ended
//!   (`worker::claude::tests::a_cli_whose_guard_may_fail_open_is_never_bound`). A CLI with no
//!   sign-in may write no init at all, so two things may come first: its own message that a call
//!   to the model failed, and a failed `result`, which ends a worker's job or the brain's process
//!   (`eileen-stub-harness::it::signed_out::a_signed_out_cli_fails_the_job_with_that_reason`).
//! - The CLI writes `system/init` again at the start of every user turn, and `system/init`
//!   lists the subagent tool as `Task` while the model calls it `Agent`.
//! - CLI 2.1.316 writes nothing on stdout, `system/init` included, until the first user line
//!   arrives, so both drivers get readiness from the `initialize` and `mcp_status` control
//!   requests, which it answers before any user line, and the D77 memory check runs at the
//!   first turn's init (the amendment of 2026-11-01, #161). The core binds on
//!   `WorkerEvent::Ready` and holds hooks until `WorkerEvent::Init`. A worker's failed policy
//!   check gives `WorkerEvent::Refused` before `Exited`, with no line from the refused turn, and
//!   so does a job with no init by its deadline, since a CLI can take a line and write nothing.
//! - The CLI's `initialize` reply carries the signed-in account, so the shared driver checks
//!   only that it succeeded and drops it unread: it is never logged, traced, kept or written to
//!   a script, and the stub answers `initialize` with an empty response.
//! - In its bypass the CLI still asks about some calls by itself, a deletion it holds critical
//!   among them (<https://code.claude.com/docs/en/permission-modes>): an `approve` call that no
//!   `ask` of the guard's came before.
//! - Not every denial looks like one: an `approve` call that fails reaches the model as a tool
//!   error and is missing from `result.permission_denials`, so the parser reads it from the
//!   tool result's text (`stream::DenialKind::ApproveFailed`). The CLI wraps any tool that
//!   failed in the same text, so only a call the guard asked about counts.
//! - Windows variable names ignore case and Linux ones do not: `HostEnv::names_ignore_case`
//!   carries the host's rule, so on Windows `Path` is `PATH` and a session variable replaces
//!   every spelling of its name, while on Linux `http_proxy` and `HTTP_PROXY` both survive.
//! - The settings file and the MCP config name the tokens (`$EILEEN_HOOK_TOKEN` through
//!   `allowedEnvVars`, `${EILEEN_SHIM_TOKEN}`), and the CLI fills them from the session's
//!   environment; writing a token into either file puts it on disk.
//! - The CLI expands `${VAR}` in every MCP server's command, arguments and `env` from its own
//!   environment, which holds both tokens, so a third-party server whose command or arguments
//!   hold a `$` is refused (`session::SessionError::ExpandableMcpArg`); blanking the tokens in
//!   its `env` does not stop an expansion in its arguments.
//! - Redact a JSON value's strings before serializing it, never its text: serialized, a newline
//!   before a token is the `n` of `\n`, after which the `Redactor` sees no word start.
//! - One pass of the `Redactor` can leave a token: right after another match it has no word
//!   start until that match is replaced. The parser redacts each string until it settles.
//! - A `rate_limit_event` reports one window, while `PlanUsage` holds both with the nearer
//!   reset, so the events pass through `stream::PlanWindows` before they become `RateLimit`.
//!
//! # Logs and tracing
//!
//! - `worker.load_failed` (warn), once for each plugin or MCP server the CLI says it left out
//!   (at most `stream::MAX_LOAD_ERRORS` of each in one init, and those with no readable name count
//!   as one),
//!   and `worker.compacted` (info), each time the CLI replaces a conversation with a summary.
//!   They keep plain identifiers and numbers, never the CLI's message
//!   (`stream::notices::tests::an_init_names_what_the_cli_did_not_load_without_its_messages`).
//! - `worker.refused` (warn) when a Claude session is refused or killed for what its CLI reported
//!   (`eileen` not connected, a memory folder, a version too old, no sign-in, an account on hold,
//!   another permission mode, say), with Eileen's session id and the driver's reason. `worker.fault`
//!   (warn) covers every other start failure, failed writes, a turn gone silent, a call to the
//!   model that the CLI gave up on (with its cause, by a name the vendor lists), a control reply
//!   that matched nothing or carried an error, requests left unanswered until the next turn, a
//!   request for a permission mode left unanswered past its deadline, a turn begun outside the
//!   bypass, tools that [`tools`] does not have (by their number), a kill whose exit was not seen,
//!   a recycle's failed cancel, a start that ended before any spawn (a worker's or a brain
//!   instance's, under its `ws_` id), and a brain command no slot could carry out. Neither carries
//!   CLI text or a path
//!   (`worker::claude::tests::the_initialize_reply_is_dropped_unread_and_never_logged`, and the
//!   refusal tests in `eileen-stub-harness::it::worker` and `it::brain`). The rest of WP3's
//!   spans come with the pool and the brain. Tool inputs are redacted in the
//!   parser, so no later log sees them whole.
//!
//! # Do not change without a decision record
//!
//! - The flags every Claude session gets (section 2.5), the approval route, the subagent tools
//!   staying disallowed in v0.1, and which sessions may enter the CLI's own bypass (section 2.20).

#![forbid(unsafe_code)]

mod brain;
pub mod cli;
pub mod codex;
pub mod component;
pub mod contract;
mod doing;
#[doc(hidden)]
pub mod fuzz_entry;
pub mod git;
pub mod locate;
pub mod models;
pub mod session;
pub mod stream;
pub mod tools;
mod worker;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::locate::{ClaudeVersion, LocateEnv};
use crate::stream::Plan;
pub use brain::{
    AnyBrain, BrainBackend, BrainBenchResult, BrainSuite, ClaudeBrain, CodexBrain, DeepSeekBrain,
    LocalBrain, brain_benchmark, brain_for,
};
pub use doing::Doing;
use eileen_contracts::config::{ApprovalsConfig, McpConfig, RoutingConfig};
use eileen_contracts::core_io::EffectFamily;
use eileen_contracts::harness::{AccountProblem, BrainExit};
use eileen_contracts::jobs::Route;
use eileen_contracts::ports::{Component, IdleComponent};
use eileen_supervisor::ipc::Jobs;
use eileen_trace::Redactor;
pub use session::endpoints::{EndpointError, SessionEndpoints, SessionGrounds};
pub use worker::{
    AcpWorker, AnyWorker, ClaudeWorker, CodexWorker, WorkerDriver, WorkerSession, worker_for,
};

/// How long a Claude session may take by default from its spawn to being ready for its job, and
/// then a worker from its job's line to that job's first init. A worker's cold start under load took
/// 30 to 111 s (section 0).
pub const INIT_DEADLINE: Duration = Duration::from_secs(120);

/// What the harness reads at start. WP3 adds the rest of its fields (the pool sizes) as it
/// builds the drivers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessConfig {
    /// Eileen's data folder; each session's files go under `run/<session>/` in it.
    pub data_dir: PathBuf,
    /// The user's jobs folder (section 2.15), a full path, in which each general job gets a folder
    /// of its own. `None` for a run that may not use one, whose general jobs work in
    /// `run/<session>/cwd` as every other session does.
    pub jobs_dir: Option<PathBuf>,
    /// `approvals.hook_hold_s`: how long an `approve` call is held while the user decides,
    /// seconds. `MCP_TOOL_TIMEOUT` is this plus 30 s.
    pub hook_hold_s: u16,
    /// The absolute path of `eileen-shim` in Eileen's install folder, which each session's MCP
    /// config starts. Never a bare name: the CLI would search for it, from the worker's folder
    /// too.
    pub shim_exe: PathBuf,
    /// The approved third-party MCP servers: which job kinds get each, and its rung.
    pub mcp: McpConfig,
    /// The absolute path of the real `claude` executable, which the runtime fills from
    /// [`locate`]. Empty until then, and a worker refuses to start without it.
    pub claude_exe: PathBuf,
    /// Where each start looks for `claude` again, since an update can move it while Eileen runs;
    /// `claude_exe` is for when that finds nothing. `None` for a run that names its CLI, as a
    /// test's stub does, which then starts `claude_exe` alone.
    pub search: Option<LocateEnv>,
    /// What the runtime read from the user's machine, from which each session's environment is
    /// built (section 2.12).
    pub host: session::HostEnv,
    /// The run's registry of jobs, which each session's process enters under its own key
    /// (`JobKey::Session`) for as long as it lives, so the run's hook server and dispatcher
    /// know it and its children as that session's (section 3.1, decision D86). `None` for the
    /// stub drivers and tools that serve no session.
    pub jobs: Option<Jobs>,
    /// Where the component records what each session is doing: the turn a brain is in, the job
    /// a worker has. The composition root answers the dispatcher from a clone of it, which asks
    /// for the origin of each session's tool calls (section 2.12).
    pub doing: Doing,
    /// What the sessions hear of the account's plan, kept for all of them together.
    pub plan: Plan,
    /// How long a session may take from its spawn to being ready for its job, and then a worker to
    /// begin it ([`INIT_DEADLINE`]).
    pub init_deadline: Duration,
    /// The brain the component keeps; `None` serves no brain effect, as for the stub drivers.
    pub brain: Option<BrainSetup>,
    /// `routing.models`: Eileen's model names to vendor aliases or full ids, through which the
    /// component resolves the model each session's start names ([`models::full_id`]).
    pub models: BTreeMap<String, String>,
    /// The installed CLI's version, under which resolved aliases are kept in
    /// [`models::MODELS_FILE`]; `None` when the runtime could not tell, and then they are
    /// resolved for the run only.
    pub claude_version: Option<ClaudeVersion>,
}

/// The brain the harness component keeps (sections 2.3 and 3.3.8). Each slot's model is a name
/// from `routing.models` or a full id, which the component resolves when the slot's process
/// starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainSetup {
    /// `routing.brain`: the primary's, and the spare's, which runs the same route.
    pub primary: BrainModel,
    /// `routing.fallback_brain`, only when it differs from the primary: the `Fallback` slot
    /// starts nothing without it.
    pub fallback: Option<BrainModel>,
}

/// One brain slot's route and model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainModel {
    /// The route, which [`brain_for`] builds.
    pub route: Route,
    /// A name from `routing.models` (`fast`) or a full id.
    pub model: String,
}

/// A config with no data folder, no shim and no CLI, for the stub drivers. `session::session_files`
/// refuses it, so a session never starts from it by accident: the runtime fills both paths
/// before the first spawn.
impl Default for HarnessConfig {
    fn default() -> Self {
        Self {
            data_dir: PathBuf::new(),
            jobs_dir: None,
            hook_hold_s: ApprovalsConfig::default().hook_hold_s,
            shim_exe: PathBuf::new(),
            mcp: McpConfig::default(),
            claude_exe: PathBuf::new(),
            search: None,
            host: session::HostEnv::default(),
            jobs: None,
            doing: Doing::default(),
            plan: Plan::default(),
            init_deadline: INIT_DEADLINE,
            brain: None,
            models: RoutingConfig::default().models,
            claude_version: None,
        }
    }
}

/// What went wrong in a driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DriverError {
    /// The route is not built in this version.
    #[error("the {} route is not available", .route.display_name())]
    RouteUnavailable {
        /// The route asked for.
        route: Route,
    },
    /// The spec does not describe a fresh Claude brain with only Eileen's tools.
    #[error("the session is not a Claude brain")]
    NotBrain,
    /// Another prompt would take over the current turn's deltas.
    #[error("the brain is still answering the previous turn")]
    TurnInProgress,
    /// The driver does not carry out this command yet: the pool, worktrees and snapshots come
    /// later in WP3.
    #[error("the driver does not carry out {command} yet")]
    Unsupported {
        /// The command.
        command: &'static str,
    },
    /// No search finds a CLI, and `HarnessConfig::claude_exe` is not an absolute path: there was
    /// none as Eileen started either.
    #[error("the claude executable has not been located")]
    NoExecutable,
    /// The session's files could not be built.
    #[error(transparent)]
    Session(#[from] session::SessionError),
    /// The session's run folder could not be written, its job's folder in the jobs folder could
    /// not be made, or the working folder it names outside the run folder (that one, or the job's
    /// repository) is not an existing folder.
    #[error("the session's {what} could not be prepared: {kind}")]
    Files {
        /// What was being written.
        what: &'static str,
        /// The OS's error.
        kind: std::io::ErrorKind,
    },
    /// The CLI could not be started.
    #[error("the claude CLI could not be started: {kind}")]
    Spawn {
        /// The OS's error.
        kind: std::io::ErrorKind,
    },
    /// The session did not show it was ready for its job within the deadline: `initialize`
    /// answered and `eileen` connected in `mcp_status`.
    #[error("the session was not ready within {secs} s")]
    ReadyDeadline {
        /// The deadline, seconds.
        secs: u64,
    },
    /// The session's process ended before it was ready.
    #[error("the session ended before it was ready (exit code {code:?})")]
    EndedBeforeReady {
        /// Its exit code, when it had one.
        code: Option<i32>,
    },
    /// The CLI answered a readiness control request with an error.
    #[error("the CLI answered the {request} control request with an error")]
    ControlRefused {
        /// The request's subtype.
        request: &'static str,
    },
    /// The CLI did not answer a control request within its deadline.
    #[error("the CLI did not answer the {request} control request within its deadline")]
    ControlDeadline {
        /// The request's subtype.
        request: &'static str,
    },
    /// The CLI named another permission mode than the session is to be in, or none, so what it
    /// lets through is not known and the session is killed there (sections 2.5 and 2.20).
    #[error("the session is not known to be in the permission mode it is to be in")]
    PermissionMode,
    /// The session was started without the flag that lets it enter the CLI's own bypass
    /// ([`session::ALLOW_BYPASS`]), so it stays in `dontAsk` and nothing was written.
    #[error("the session was not started under the bypass mode, so it cannot enter it")]
    BypassNotAllowed,
    /// `mcp_status` or a `system/init` does not list `eileen` as connected, so the session is
    /// never bound, or is killed at that init (section 2.5).
    #[error("the session does not list eileen as connected")]
    EileenNotConnected,
    /// A brain must start each answer, and a worker its first turn, with a checked `system/init`.
    #[error("the session gave output before an init that could be checked")]
    MissingInit,
    /// A brain's `system/init` listed another server alongside Eileen.
    #[error("the brain reported an unexpected MCP server")]
    UnexpectedMcpServer,
    /// A `system/init` reported an auto-memory folder, though every session starts with vendor
    /// memory off (D77), so the session is killed at that line.
    #[error("the session reported an auto-memory folder with vendor memory off")]
    MemoryPathReported,
    /// A `system/init` gave a version under [`locate::MIN_CLI`], or none that can be read, so a
    /// guard hook that fails might let the tool call go ahead.
    #[error("the CLI is older than {}, or gave no version", locate::MIN_CLI)]
    CliTooOld,
    /// A turn's `result` said nobody is signed in to the CLI, or that its sign-in does not work.
    /// The CLI may stay up after one, so the brain is killed there (section 3.3.8).
    #[error("the CLI is not signed in, or its sign-in does not work")]
    SignedOut,
    /// A turn showed that the vendor does not serve the account the CLI is signed in to, so the
    /// session is killed there, as for a missing sign-in.
    #[error("the vendor does not serve the account: {0:?}")]
    Account(AccountProblem),
    /// A session token could not be registered with the redactor, so the session would log it
    /// in clear.
    #[error("a session token could not be registered with the redactor")]
    SecretNotRegistered,
    /// A session is already started on this driver.
    #[error("a session is already started")]
    AlreadyStarted,
    /// There is no session: none was started, or it ended or was cancelled.
    #[error("there is no session")]
    NoSession,
    /// The session already has its job.
    #[error("the session already has its job")]
    AlreadyBound,
    /// A user turn came before the job's first line.
    #[error("the session has no job yet")]
    NotBound,
    /// The job carries a skill's text but names no skill, so nothing would say where its steps
    /// came from (section 2.10).
    #[error("the job carries a skill's text but names no skill")]
    UnnamedInlineSkill,
    /// The interrupt was not written.
    #[error(transparent)]
    Interrupt(#[from] stream::control::SendError),
    /// A write to the session's stdin failed.
    #[error("the session's stdin could not be written: {kind}")]
    Write {
        /// The OS's error.
        kind: std::io::ErrorKind,
    },
    /// A write to the session's stdin did not finish within its deadline.
    #[error("a write to the session's stdin passed its deadline")]
    WriteDeadline,
    /// A turn passed its deadline: a brain's was silent for as long as one may be (section 2.3), or
    /// a worker's first gave no init in its time (section 3.3.8).
    #[error("the turn passed its deadline")]
    TurnDeadline,
}

impl DriverError {
    /// Why a brain this error ended is gone, as its `Exited` says it (section 3.3.8).
    pub(crate) const fn brain_exit(self) -> BrainExit {
        match self {
            Self::NoExecutable | Self::Spawn { kind: std::io::ErrorKind::NotFound } => {
                BrainExit::CliNotFound
            }
            Self::CliTooOld => BrainExit::CliTooOld,
            Self::SignedOut => BrainExit::SignedOut,
            Self::Account(problem) => BrainExit::Account(problem),
            Self::ReadyDeadline { .. } | Self::ControlDeadline { .. } | Self::TurnDeadline => {
                BrainExit::TimedOut
            }
            Self::RouteUnavailable { .. } => BrainExit::BadSetting,
            Self::NotBrain
            | Self::TurnInProgress
            | Self::Unsupported { .. }
            | Self::Session(_)
            | Self::Files { .. }
            | Self::Spawn { .. }
            | Self::EndedBeforeReady { .. }
            | Self::ControlRefused { .. }
            | Self::PermissionMode
            | Self::BypassNotAllowed
            | Self::EileenNotConnected
            | Self::MissingInit
            | Self::UnexpectedMcpServer
            | Self::MemoryPathReported
            | Self::SecretNotRegistered
            | Self::AlreadyStarted
            | Self::NoSession
            | Self::AlreadyBound
            | Self::NotBound
            | Self::UnnamedInlineSkill
            | Self::Interrupt(_)
            | Self::Write { .. }
            | Self::WriteDeadline => BrainExit::Other,
        }
    }
}

/// The harness component (section 3.3.15): the worker sessions the core starts and the brain's
/// slots `cfg.brain` sets, each process opening its endpoints through `endpoints` before every
/// spawn and registering its tokens with `redactor`, the process's own, while it lives, and
/// entering the run's registry of jobs (`cfg.jobs`) under its own key.
#[must_use]
pub fn component(
    cfg: &HarnessConfig,
    endpoints: Arc<dyn SessionEndpoints>,
    redactor: Arc<Redactor>,
) -> Box<dyn Component> {
    Box::new(component::HarnessComponent::new(cfg.clone(), endpoints, redactor))
}

/// A harness that accepts the brain and worker families and does nothing, for a test that
/// wires components without a session registry to give [`component()`].
#[must_use]
pub fn unwired() -> Box<dyn Component> {
    Box::new(IdleComponent::new("harness", &[EffectFamily::Brain, EffectFamily::Worker]))
}

#[cfg(test)]
mod tests;
