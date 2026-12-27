//! Claude behind [`SessionStarter`] (BUILD.md section 6.13, stage S2): one future for each agent,
//! which carries what its home, its session and the clock do to the [`Agent`] that decides, and
//! what follows back. [`make`] builds it with the [`Hub`] it works through.
//!
//! - **Dropping the future is enough.** Its line goes with it, and that cancels the session.
//! - **Whoever starts an agent reads why it did not start**, as the end of a failed turn.
//! - **An agent works in a new folder of its own**, `run/<session>/cwd` in the node's data folder,
//!   and its home hears where that is. What it makes there stays. A start that names a folder is
//!   refused for now (`Starter::begin` says what is missing).
//! - **An agent has the tools of a coding job**, the shell too. Every call of them is judged on this
//!   computer, and what needs a yes is asked for at the agent's home (`agent/permits.rs`).
//! - **A question may wait half a day**, a permission half an hour. The tool, the CLI's own limit for
//!   a call and the agent take each time from one constant.
//! - **The person's own sessions come in by a [`Door`]** or not at all. Without one a node serves
//!   none of their tools and takes none of their calls.
//! - **A program that is installed later** is offered once the node starts again.
//!
//! # Prior art
//!
//! vibe-kanban (09576b3e65, `crates/executors`) starts each vendor's CLI behind one trait too, but
//! hands back a process that somebody else has to end, and learns only by starting it that a CLI
//! is missing. Here one future is the whole agent, and a node offers only what is there.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::env::consts::EXE_SUFFIX;
use std::fmt;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eileen_contracts::config::RoutingConfig;
use eileen_contracts::core_io::{Effect, Rung};
use eileen_contracts::harness::SessionSpec;
use eileen_contracts::ids::{ConnectorId, JobId, SessionId, TraceCtx, Untrusted, WorkerSessionId};
use eileen_contracts::jobs::{JobKind, Route, Tier};
use eileen_contracts::mesh::{
    AgentEnd, AgentEvent, PermitEnd, QuestionPart, RouteOffer, StartAgent, Want,
};
use eileen_contracts::tools::{ObservesRule, ResultBudget, TierRule, ToolSpec};
use eileen_core::shell::FOR_AGENTS;
use eileen_core::work_folder::WorkFolder;
use eileen_core::worker_policy::{Worker, session_spec};
use eileen_harness::HarnessConfig;
use eileen_harness::locate::ClaudeVersion;
use eileen_harness::models::is_full_id;
use eileen_harness::session::session_grounds;
use eileen_mcp::catalogue::{Op, Tool, specs};
use eileen_mesh::host::{CannotAsk, Covered, Running, Session, SessionStarter};
use eileen_rt::channel::Sender;
use eileen_runtime::cli::{CliError, OWNER_PIPE, Root, ServerParts, servers};
use eileen_runtime::sessions::{OsRandom, TOKEN_BYTES, TokenSource};
use eileen_stdx::clock::Clock;
use eileen_trace::names;
use tokio::time::{Instant, sleep_until};

use super::agent::{ANSWER_WITHIN_S, APPROVE, ASK_USER, Agent, Begin, Out, Place};
use super::hub::{Hub, Lines, OwnersCall};
use super::question::LONGEST_WAIT_S;
use crate::wiring::endpoints::Registry;
use crate::wiring::harness::{Parts, parts};
use crate::wiring::routes::stub::Stub;
use crate::wiring::{platform, server_parts};

/// The connector an agent's own tools belong to.
const CONNECTOR: &str = "pc.mesh";
/// The first claude CLI that leaves every shell line to a shell when it is told to, with
/// `CLAUDE_CODE_DISABLE_IN_PROCESS_SHELL_READS` (BUILD.md section 2.12).
const LEAVES_LINES: ClaudeVersion = ClaudeVersion { major: 2, minor: 1, patch: 333 };
/// The programs that Eileen runs from the folder of her own one.
const PROGRAMS: [&str; 7] = [
    "eileen",
    "eileen-apps",
    "eileen-desktop",
    "eileen-guard",
    "eileen-hud",
    "eileen-shim",
    "eileen-speech",
];
/// What `eileen-speech` loads from there, by its name on each system.
const LIBRARIES: [&str; 3] =
    ["libonnxruntime.dylib", "libonnxruntime.so.1.28.2", "onnxruntime.dll"];
/// The model of an agent when neither its home nor the person's routing names one: a name in
/// `routing.models`.
const MODEL: &str = "mid";
/// The built-in tools of a coding job (BUILD.md section 3.3.9) that the core's own workers do not
/// get yet. An agent gets them, since a node can wait for a person's yes. A line for PowerShell
/// always needs one.
const TOOLS: &[&str] = if cfg!(windows) {
    &["Glob", "Bash", "PowerShell", "WebSearch", "WebFetch"]
} else {
    &["Glob", "Bash", "WebSearch", "WebFetch"]
};

/// The person's own sessions, which reach a node by its [`owner_pipe`].
///
/// A caller there must be outside the jobs of every Eileen on the computer (BUILD.md section 6.13).
/// So a node has a door only where [`refuses_what_other_runs_started`] says that the system can
/// tell. On Linux it has none.
///
/// [`refuses_what_other_runs_started`]: eileen_supervisor::ipc::refuses_what_other_runs_started
#[derive(Debug)]
pub struct Door {
    /// The file by which they find it ([`ServerParts::session_file`]). On Windows only a node under
    /// the one name of the owner's pipe may have one, so a test's own has none there.
    pub session_file: Option<PathBuf>,
    /// The tools they get.
    pub tools: Vec<ToolSpec>,
    /// Takes their calls. [`Lines::send`] takes the answers.
    pub calls: Sender<OwnersCall>,
}

/// The name of a node's pipe for the person's own sessions, which it has with a [`Door`] or without.
///
/// - On Windows it is the one name [`OWNER_PIPE`], so a node and `eileen run` never run beside each
///   other: the second fails and says that the pipe is taken. Nothing else keeps them apart there.
///   What the one started would pass for the person's own at the other.
/// - Elsewhere this run has a name of its own. On macOS each run leaves a mark, by which the others
///   know what it started ([`adopt_orphans`](eileen_supervisor::ipc::adopt_orphans)).
#[must_use]
pub fn owner_pipe(session: SessionId) -> String {
    if cfg!(windows) { OWNER_PIPE.to_owned() } else { format!("eileen-mesh-owner-{session}") }
}

/// Makes what a node runs agents with, and starts none of it: Eileen's own servers and harness in
/// a [`Hub`], and the [`Starter`] over them. `root.data_dir` is a folder of the node's own, not that
/// of `eileen run`, and `eileens` is Eileen's data folder, which none of its agents may touch. `pipe` is [`owner_pipe`], or a test's own name. Without a `door` the node serves
/// none of the person's own sessions. `stub` plays the claude CLI when there is one.
///
/// Needs the process's tokio runtime entered, as the pipes do. As `eileen run` does, the process has
/// to call [`adopt_orphans`](eileen_supervisor::ipc::adopt_orphans) before it starts its first child
/// and [`end_run`](eileen_supervisor::ipc::end_run) last of all.
///
/// # Errors
///
/// [`CliError`] naming the part that could not be made.
pub fn make(
    root: &Root<'_>,
    eileens: &Path,
    routing: &RoutingConfig,
    pipe: String,
    door: Option<Door>,
    stub: Option<Stub>,
) -> Result<(Hub, Starter), CliError> {
    let platform = platform(root.data_dir)?;
    let (mut brings, doing) = server_parts(root, &platform)?;
    let calls = fit(&mut brings, pipe, door)?;
    let probe = Arc::clone(&brings.probe);
    let made = servers(root, brings)?;
    let registry = Registry { sessions: made.sessions, probe };
    let Parts { mut config, endpoints } = parts(root, registry, routing, &doing, stub, None);
    adapt(&mut config);
    let mut components = made.components;
    components.push(eileen_harness::component(&config, endpoints, Arc::clone(root.redactor)));
    let hub = Hub::new(components, calls).map_err(wiring)?;
    let (clock, random) = (Arc::clone(root.clock), Arc::new(OsRandom));
    let starter = Starter::new(hub.lines(), config, eileens, model(routing), clock, random);
    Ok((hub, starter))
}

/// Puts a node's tools and its `pipe` into what its servers are made of, and its `door` when it has
/// one. Gives what takes the calls of the person's own sessions.
fn fit(
    brings: &mut ServerParts,
    pipe: String,
    door: Option<Door>,
) -> Result<Option<Sender<OwnersCall>>, CliError> {
    brings.tools = tools()?;
    // The servers make this pipe in any case. Without a door nobody is given its token.
    brings.owner_pipe = pipe;
    let Some(Door { session_file, tools, calls }) = door else { return Ok(None) };
    brings.tools.extend(tools);
    brings.session_file = session_file;
    Ok(Some(calls))
}

/// The model of an agent whose home names none: the person's own for coding. As for a job of the
/// core, one that is named for another route does not count.
fn model(routing: &RoutingConfig) -> &str {
    let coding = routing.kinds.get(&JobKind::Coding);
    let claudes = coding.filter(|kind| kind.route.is_none_or(|route| route == Route::CLAUDE));
    claudes.and_then(|kind| kind.model.as_deref()).unwrap_or(MODEL)
}

fn wiring(error: impl fmt::Display) -> CliError {
    CliError::Wiring(error.to_string())
}

/// Changes the configuration of `eileen run`'s harness to that of a node's.
fn adapt(config: &mut HarnessConfig) {
    config.brain = None;
    config.hook_hold_s = LONGEST_WAIT_S;
    // Whoever asks for a model may say the vendor's own name for it.
    let vendors: Vec<String> = config.models.values().cloned().collect();
    for name in vendors {
        config.models.entry(name.clone()).or_insert(name);
    }
}

/// The tools of an agent: the one it asks its home with, and the one its CLI asks for a permission
/// with, which no model is told of. Neither touches anything.
fn tools() -> Result<Vec<ToolSpec>, CliError> {
    let ops = || vec![Op::new("", TierRule::Fixed(Tier::Observe), ObservesRule::None)];
    let ask_user = Tool {
        name: ASK_USER,
        description: "Asks the person you work for a question and waits for the answer. Ask when \
            only they can know or decide something you need. They read it on another computer, \
            below what you wrote before it, so write the details as text first, then ask in at \
            most 140 characters, with up to 4 options as long. An answer can take hours: leave \
            timeout_s out unless you can go on without it. Never ask for a password, PIN, \
            one-time code or card number. You cannot send an image.",
        ops: ops(),
        timeout_ms: u32::from(LONGEST_WAIT_S) * 1_000,
        budget: ResultBudget::MAX.tokens(),
        rung: Rung::AppApi,
    };
    let approve = Tool {
        name: APPROVE,
        description: "Claude Code itself asks for a permission with this.",
        ops: ops(),
        timeout_ms: ANSWER_WITHIN_S * 1_000,
        // A yes brings the whole input of the call back.
        budget: ResultBudget::MAX.tokens(),
        rung: Rung::AppApi,
    };
    let connector = ConnectorId::new(CONNECTOR).map_err(wiring)?;
    specs(&connector, vec![ask_user, approve]).map_err(wiring)
}

/// Whether this `part` of a harness is there. The log says which one is not.
fn there(part: &'static str, program: &Path) -> bool {
    let there = program.is_file();
    // Whoever looked for it has said so of one that has no path.
    if !there && !program.as_os_str().is_empty() {
        tracing::warn!(name: names::HARNESS_UNSET, part, error = "the program is not there");
    }
    there
}

/// Starts Claude on this computer, through a hub's components.
pub struct Starter {
    lines: Lines,
    offers: Vec<RouteOffer>,
    /// The names a model may be asked for by.
    models: BTreeSet<String>,
    /// The model of an agent whose home names none.
    model: String,
    /// Whether the CLI may answer a shell line itself.
    reads_lines: bool,
    /// What the harness makes an agent's session of.
    config: HarnessConfig,
    /// Eileen's data folder and her programs, by each path they are known by.
    data: Vec<String>,
    program: Vec<String>,
    clock: Arc<dyn Clock>,
    random: Arc<dyn TokenSource>,
}

impl Starter {
    /// A starter over `lines`, whose harness has `config`, where `eileens` is Eileen's data folder. An
    /// agent whose home names no model gets `model`. Its ids are made of `clock` and `random`.
    fn new(
        lines: Lines,
        config: HarnessConfig,
        eileens: &Path,
        model: &str,
        clock: Arc<dyn Clock>,
        random: Arc<dyn TokenSource>,
    ) -> Self {
        // A session needs both, so the log names both.
        let there = there("claude", &config.claude_exe) & there("shim", &config.shim_exe);
        let offer = there.then(|| RouteOffer {
            route: Route::CLAUDE,
            version: config.claude_version.map(|version| Untrusted::new(version.to_string())),
        });
        Self {
            lines,
            offers: offer.into_iter().collect(),
            models: config.models.keys().cloned().collect(),
            model: model.to_owned(),
            reads_lines: reads_lines(cfg!(windows), config.claude_version),
            data: known_as([Some(eileens), config.data_dir.parent()]),
            program: programs([std::env::current_exe().ok().as_deref(), Some(&*config.shim_exe)]),
            config,
            clock,
            random,
        }
    }

    /// What an agent begins with, or why it does not start.
    fn begin(&self, start: StartAgent) -> Result<Begin, Refused> {
        let StartAgent { agent: _, route, label: _, folder, model, task } = start;
        // FIXME(BUILD.md 6.13, S2): "a start that names no folder gets a new one in its jobs folder
        // (section 2.15), where a second agent can be started too; a folder that its `jobs.folder`
        // could not be is refused". For this Eileen has to make the jobs folder and check that
        // setting, and `worker_policy::Worker` has to name a folder by its path. A repository of the
        // person's also waits for what `worker_policy::session_spec` says.
        if !folder.is_empty() {
            return Err(Refused::Folder);
        }
        let model = model.unwrap_or_else(|| self.model.clone());
        if !is_full_id(&model) && !self.models.contains(&model) {
            let known: Vec<&str> = self.models.iter().map(String::as_str).collect();
            return Err(Refused::Model { asked: model, known: known.join(", ") });
        }
        let (session, job) = self.ids()?;
        let mut spec = session_spec(Worker {
            session,
            folder: &WorkFolder::Session(session),
            kind: JobKind::Coding,
            route,
            model: &model,
            trace: TraceCtx { job: Some(job), ..TraceCtx::default() },
        });
        spec.append_system_prompt = format!("{FOR_AGENTS}\n\n{}", spec.append_system_prompt);
        // One that is only among the first of these is refused by the CLI itself.
        for tools in [&mut spec.builtin_tools, &mut spec.allowed_tools] {
            tools.extend(TOOLS.iter().map(|tool| (*tool).to_owned()));
        }
        let place = self.place(&spec);
        Ok(Begin { spec, place, job, task })
    }

    /// Where the session of `spec` works.
    fn place(&self, spec: &SessionSpec) -> Place {
        let grounds = session_grounds(spec, &self.config);
        // Put together of its parts, so that Windows shows one kind of separator. The harness
        // starts nothing in a folder whose path is not text.
        let folder: PathBuf = Path::new(&grounds.cwd).components().collect();
        let folder = folder.to_string_lossy().into_owned();
        let name = |name: String| if cfg!(windows) { name.to_ascii_uppercase() } else { name };
        let env = grounds.env.into_iter().map(|(var, value)| (name(var), value));
        let variables: BTreeMap<_, _> = env.collect();
        let home = variables.get(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        Place {
            home: home.cloned().unwrap_or_default(),
            variables,
            data: self.data.clone(),
            // Not that of another agent, nor what else a session's run keeps: its settings are there,
            // which name the guard.
            work: vec![folder.clone()],
            folder,
            program: self.program.clone(),
            reads_as_judged: !self.reads_lines,
        }
    }

    fn ids(&self) -> Result<(WorkerSessionId, JobId), Refused> {
        let mut bytes = [0; TOKEN_BYTES];
        self.random.fill(&mut bytes).map_err(|_| Refused::Random)?;
        let ms = u64::try_from(self.clock.wall().0 / 1_000).unwrap_or(0);
        let number = |half: &[u8]| half.iter().fold(0, |all, byte| (all << 8) | u128::from(*byte));
        let (one, other) = bytes.split_at(TOKEN_BYTES / 2);
        Ok((WorkerSessionId::from_parts(ms, number(one)), JobId::from_parts(ms, number(other))))
    }
}

impl SessionStarter for Starter {
    fn offers(&self) -> Vec<RouteOffer> {
        self.offers.clone()
    }

    fn run(&self, start: StartAgent, session: Session) -> Running {
        match self.begin(start) {
            Ok(begin) => Box::pin(work(begin, self.lines.clone(), session)),
            Err(why) => Box::pin(async move {
                let summary = Untrusted::new(why.to_string());
                session.report(AgentEvent::TurnEnded { failed: true, summary });
                AgentEnd::NotStarted
            }),
        }
    }
}

impl fmt::Debug for Starter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Starter").field("offers", &self.offers).finish_non_exhaustive()
    }
}

/// The `paths` that there are, each as it stands and with its links followed, once.
fn known_as<const N: usize>(paths: [Option<&Path>; N]) -> Vec<String> {
    let paths = paths.into_iter().flatten().filter(|path| !path.as_os_str().is_empty());
    let known = paths.flat_map(|path| [Some(path.to_owned()), path.canonicalize().ok()]);
    let known: BTreeSet<_> =
        known.flatten().map(|path| path.to_string_lossy().into_owned()).collect();
    known.into_iter().collect()
}

/// Eileen's programs and their library in the folders of these `two`, whether they are there or not.
/// Not the folders themselves, which can hold the programs of others too.
fn programs(two: [Option<&Path>; 2]) -> Vec<String> {
    let folders = known_as(two.map(|program| program.and_then(Path::parent)));
    let names = PROGRAMS.iter().map(|name| format!("{name}{EXE_SUFFIX}"));
    let names: Vec<_> = names.chain(LIBRARIES.map(str::to_owned)).collect();
    let beside = |folder| names.iter().map(move |name| Path::new(folder).join(name));
    let all = folders.iter().flat_map(beside);
    all.map(|path| path.to_string_lossy().into_owned()).collect()
}

/// Whether a claude CLI of this `version` may answer a shell line itself, by its own reading of it.
/// Only the one for Windows does, until it knows how to leave each to a shell.
fn reads_lines(windows: bool, version: Option<ClaudeVersion>) -> bool {
    windows && version.is_none_or(|version| version < LEAVES_LINES)
}

/// Why an agent does not start, for whoever starts it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum Refused {
    #[error(
        "An agent there works only in a new folder of its own for now. Start it again without a \
         folder, and say in its task what it needs to know."
    )]
    Folder,
    #[error("The agent's computer knows no model {asked:?}. Name one of {known}, or a full id.")]
    Model { asked: String, known: String },
    #[error("The agent's computer could not make an id for it. Its random generator failed.")]
    Random,
}

/// Runs one agent, from the start of its session until that is gone or the node closes.
async fn work(begin: Begin, lines: Lines, home: Session) -> AgentEnd {
    let Some(mut line) = lines.open(begin.spec.session, begin.spec.trace).await else {
        return AgentEnd::NodeClosed;
    };
    let start = Instant::now();
    let mut stopped = false;
    let mut says = Says { home, effects: Vec::new() };
    let mut agent = Agent::begin(begin, &mut says);
    loop {
        for effect in mem::take(&mut says.effects) {
            line.send(effect).await;
        }
        if let Some(end) = agent.over() {
            return end;
        }
        let due = agent.due().and_then(|due| start.checked_add(due));
        tokio::select! {
            // The rare ones first, so that a busy session holds none of them up.
            biased;
            told = says.home.next(), if !stopped => {
                if let Some(told) = told {
                    agent.told(told, start.elapsed(), &mut says);
                } else {
                    stopped = true;
                    agent.end(AgentEnd::Stopped, start.elapsed(), &mut says);
                }
            }
            () = sleep_until(due.unwrap_or(start)), if due.is_some() => {
                agent.tick(start.elapsed(), &mut says);
            }
            heard = line.next() => {
                let Some(heard) = heard else { return AgentEnd::NodeClosed };
                agent.heard(heard, start.elapsed(), &mut says);
            }
        }
    }
}

/// Tells the home what an agent says, and keeps what it does for its line.
struct Says {
    home: Session,
    effects: Vec<Effect>,
}

impl Out for Says {
    fn effect(&mut self, effect: Effect) {
        self.effects.push(effect);
    }

    fn report(&mut self, event: AgentEvent) {
        self.home.report(event);
    }

    fn ask(&mut self, parts: Vec<QuestionPart>) -> Option<u64> {
        self.home.ask(parts)
    }

    fn want(&mut self, want: Want) -> Result<u64, CannotAsk> {
        self.home.want(want)
    }

    fn give_up(&mut self, request: u64, how: PermitEnd) -> bool {
        self.home.give_up(request, how)
    }

    fn covered(&mut self) -> Covered {
        self.home.covered()
    }
}
