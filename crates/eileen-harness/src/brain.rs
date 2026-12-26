//! Brain backends (sections 2.3 and 3.3.8): a warm session that answers, dispatches jobs and
//! runs the deterministic `act` tools, and the brain benchmark (B10).

use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::harness::{BrainEvent, BrainExit, BrainSlot, SessionSpec};
use eileen_contracts::ids::{TurnId, WorkerSessionId};
use eileen_contracts::jobs::{Route, Toolset};
use eileen_contracts::speech::LanguageSupport;
use eileen_contracts::tools::toolset_members;
use eileen_trace::Redactor;
use tokio::time::Instant;

use crate::session::{is_brain, mcp_tool_timeout_ms};
use crate::stream::control::SendError;
use crate::stream::service::News;
use crate::stream::{self, Block, BrainAt, Line, Streamed};
use crate::worker::claude::{ClaudeSession, Output, start_failed};
use crate::{Doing, DriverError, HarnessConfig};

/// Silence during a brain turn (section 2.3). An idle session has no turn deadline.
const SILENCE: Duration = Duration::from_secs(30);

/// Bound the call ids kept from untrusted stdout, including calls that never get a result.
const MAX_CALLS: usize = 32;
const MAX_CALL_ID_BYTES: usize = 128;

/// A vendor CLI or API that can be the brain.
pub trait BrainBackend: Send {
    /// The route this backend serves.
    fn route(&self) -> Route;
    /// The languages its resolved model handles.
    fn languages(&self) -> LanguageSupport;
    /// Sends one turn's composed message. One turn runs at a time, an interrupted one until its
    /// `TurnDone`: the next is refused until then.
    fn turn(
        &mut self,
        turn: TurnId,
        message: String,
    ) -> impl Future<Output = Result<(), DriverError>> + Send;
    /// Interrupts the turn in progress, which its backend must have begun.
    fn interrupt(&mut self) -> impl Future<Output = Result<(), DriverError>> + Send;
    /// Starts a fresh session carrying `summary`.
    fn recycle(&mut self, summary: String) -> impl Future<Output = Result<(), DriverError>> + Send;
    /// The next event; `None` once the backend has stopped and every event was delivered.
    fn next_event(&mut self) -> impl Future<Output = Option<BrainEvent>> + Send;
}

/// What a brain says next to the component that drives it.
#[derive(Debug)]
pub(crate) enum Heard {
    /// The backend has begun the turn it was sent, which it says once, so from now on an interrupt
    /// reaches it. One sent sooner can come before there is anything to interrupt, and the turn
    /// then runs on.
    Begun,
    /// An event for the core.
    Event(BrainEvent),
}

/// One warm Claude process. The component supplies the slot and a fresh instance number
/// when it starts the process. A failed start gives just that instance's exit. Every exit says
/// why, from the error that ended the process, which is logged each time (section 3.3.8).
#[derive(Debug)]
pub struct ClaudeBrain {
    cfg: Box<HarnessConfig>,
    active: Option<Box<Active>>,
    pending: Option<BrainEvent>,
}

#[derive(Debug)]
struct Active {
    /// Where the ids of this session's tool calls go, for the origin of each.
    doing: Doing,
    session: WorkerSessionId,
    cli: ClaudeSession,
    redactor: Arc<Redactor>,
    which: BrainSlot,
    instance: u32,
    tool_timeout: Duration,
    turn: Option<Turn>,
    /// Whether it was told to stop, which is then what its exit says, whatever came of it.
    ordered: bool,
}

/// The turn whose output we are reading, until its `result`. No other prompt is written meanwhile:
/// the CLI can fold one into the running turn, which then answers both with one `result`.
#[derive(Debug)]
struct Turn {
    id: TurnId,
    until: Instant,
    calls: BTreeMap<String, Instant>,
    awaiting_init: bool,
    /// The newest attempt of the CLI's to repeat the last call, until a call gets through.
    last_retry: u32,
    /// Whether the core was told that this turn's calls fail, so it ends the question in time.
    failing: bool,
    /// Its text as far as it came word by word, to end it and to add what did not.
    streamed: Streamed,
    /// Whether it was told to stop, so that nobody waits for its calls any more.
    interrupted: bool,
}

impl Turn {
    fn new(id: TurnId) -> Self {
        Self {
            id,
            until: Instant::now() + SILENCE,
            calls: BTreeMap::new(),
            awaiting_init: true,
            last_retry: 0,
            failing: false,
            streamed: Streamed::default(),
            interrupted: false,
        }
    }

    /// A stream event starts a fresh silence interval. While Eileen tools run in parallel,
    /// count silence only after the last result or denial. Even a lost result can pause
    /// the clock only until the tool's own `MCP_TOOL_TIMEOUT`.
    fn progress(&mut self, line: &Line, tool_timeout: Duration) {
        let now = Instant::now();
        self.calls.retain(|_, end| *end > now);
        match line {
            Line::Control(_)
            | Line::Compacted(_)
            | Line::CallFailed(_)
            | Line::Unknown { .. }
            | Line::Malformed { .. } => return,
            Line::Init(_) => self.awaiting_init = false,
            // A retry counts as work only while its attempt rises within the CLI's own limit,
            // so the CLI's retries, not a repeated or replayed line, bound how long it lasts. It
            // counts as none in an interrupted turn, whose end the next question waits for, or when
            // the core knows of no failed call: nothing else would end that question for minutes.
            Line::ApiRetry(retry) => {
                let rises = retry.attempt > self.last_retry && retry.attempt <= retry.max_retries;
                if self.interrupted || !self.failing || !rises {
                    return;
                }
                self.last_retry = retry.attempt;
            }
            Line::Assistant(blocks) => {
                self.last_retry = 0;
                for block in blocks {
                    if let Block::ToolUse(call) = block
                        && self.calls.len() < MAX_CALLS
                        && (1..=MAX_CALL_ID_BYTES).contains(&call.id.len())
                        && dispatcher_tool(&call.name)
                    {
                        self.calls.entry(call.id.clone()).or_insert(now + tool_timeout);
                    }
                }
            }
            Line::ToolResults(results) => {
                for result in results {
                    self.calls.remove(&result.tool_use_id);
                }
            }
            Line::PermissionDenied(denial) => {
                if let Some(id) = &denial.tool_use_id {
                    self.calls.remove(id);
                }
            }
            Line::TextDelta(_) | Line::MessageStart | Line::Partial => self.last_retry = 0,
            Line::RateLimit(_)
            | Line::HookStarted(_)
            | Line::HookResponse(..)
            | Line::Result(_) => {}
        }
        self.until = self.calls.values().copied().max().unwrap_or(now) + SILENCE;
    }
}

/// Only the brain's own MCP calls can take time in Eileen's dispatcher.
fn dispatcher_tool(name: &str) -> bool {
    name.strip_prefix("mcp__eileen__").is_some_and(|tool| {
        toolset_members(Toolset::Brain).contains(&tool)
            || toolset_members(Toolset::Act).contains(&tool)
    })
}

impl Active {
    /// The shared check found a connected `eileen`. Only a worker may have other servers.
    /// An earlier init can offer interrupts, but cannot vouch for a new turn.
    fn on_line(&mut self, line: Line) -> Result<Option<Heard>, DriverError> {
        if let Line::Init(init) = &line
            && init.mcp_servers.len() != 1
        {
            return Err(DriverError::UnexpectedMcpServer);
        }
        // Before the guards below, since a CLI with no sign-in may write no init for the turn. It
        // may also stay up, so nothing else would end the brain and say why.
        if let Line::Result(result) = &line
            && result.auth_failed
        {
            return Err(DriverError::SignedOut);
        }
        // Before the guard below: a call read between turns belongs to none that is still to come.
        if let Line::Assistant(blocks) = &line {
            let turn = self.turn.as_ref().map(|turn| turn.id);
            for block in blocks {
                if let Block::ToolUse(call) = block {
                    self.doing.called(self.session, turn, &call.id);
                }
            }
        }
        let Some(turn) = &mut self.turn else { return Ok(None) };
        if turn.awaiting_init
            && matches!(
                line,
                Line::TextDelta(_) | Line::Assistant(_) | Line::Result(_) | Line::Malformed { .. }
            )
        {
            return Err(DriverError::MissingInit);
        }
        let begins = turn.awaiting_init;
        turn.progress(&line, self.tool_timeout);
        if begins && !turn.awaiting_init {
            return Ok(Some(Heard::Begun));
        }
        let (instance, turn_id) = (self.instance, turn.id);
        let event = if let Some(text) = turn.streamed.completed_by(&line) {
            Some(BrainEvent::TextDelta { instance, turn: turn_id, text })
        } else {
            let at = BrainAt { which: self.which, instance, turn: Some(turn_id) };
            stream::brain_events(line, at).pop()
        };
        if matches!(event, Some(BrainEvent::TurnDone { .. })) {
            self.turn = None;
        }
        Ok(event.map(Heard::Event))
    }
}

impl ClaudeBrain {
    async fn start(
        &mut self,
        spec: SessionSpec,
        which: BrainSlot,
        instance: u32,
        redactor: &Arc<Redactor>,
    ) -> Result<(), DriverError> {
        if self.active.is_some() || self.pending.is_some() {
            return Err(DriverError::AlreadyStarted);
        }
        let mut cli = ClaudeSession::new();
        let started = if spec.route != Route::CLAUDE
            || !is_brain(&spec)
            || spec.chrome
            || spec.resume_session.is_some()
            || !spec.plugin_dirs.is_empty()
            || spec.model.is_empty()
        {
            Err(start_failed(spec.session, DriverError::NotBrain))
        } else {
            cli.start(&spec, &self.cfg, redactor).await
        };
        if let Err(error) = started {
            let code = if let DriverError::EndedBeforeReady { code } = error { code } else { None };
            let reason = error.brain_exit();
            self.pending = Some(BrainEvent::Exited { which, instance, code, reason });
            return Err(error);
        }
        let tool_timeout_ms = mcp_tool_timeout_ms(self.cfg.hook_hold_s);
        self.active = Some(Box::new(Active {
            doing: self.cfg.doing.clone(),
            session: spec.session,
            cli,
            redactor: Arc::clone(redactor),
            which,
            instance,
            tool_timeout: Duration::from_millis(u64::from(tool_timeout_ms)),
            turn: None,
            ordered: false,
        }));
        self.pending =
            Some(BrainEvent::Ready { which, instance, route: Route::CLAUDE, model: spec.model });
        Ok(())
    }

    /// What it says next; `None` once it has stopped and everything was delivered. A dropped call
    /// loses nothing.
    async fn heard(&mut self) -> Option<Heard> {
        if let Some(event) = self.pending.take() {
            return Some(Heard::Event(event));
        }
        let active = self.active.as_mut()?;
        loop {
            let until = active.turn.as_ref().map(|turn| turn.until);
            match active.cli.next(&active.redactor, until).await? {
                Output::Exited { code, fault } => {
                    let (which, instance) = (active.which, active.instance);
                    let reason = if active.ordered {
                        BrainExit::Ordered
                    } else {
                        fault.map_or(BrainExit::Other, DriverError::brain_exit)
                    };
                    self.active = None;
                    return Some(Heard::Event(BrainEvent::Exited {
                        which,
                        instance,
                        code,
                        reason,
                    }));
                }
                // A brain's exit says why it is gone (section 3.3.8), and it never changes its mode.
                Output::Refused(_) | Output::Bypass(_) => {}
                Output::Service(News(failed)) => {
                    // Between turns the user waits for none of its calls.
                    if let Some(turn) = &mut active.turn {
                        turn.failing = failed.is_some();
                        if failed.is_some_and(|call| call.starts_over) {
                            turn.streamed = Streamed::default();
                        }
                        let (instance, turn) = (active.instance, turn.id);
                        return Some(Heard::Event(BrainEvent::Service { instance, turn, failed }));
                    }
                }
                Output::Line(line) => match active.on_line(line) {
                    Ok(Some(heard)) => return Some(heard),
                    Ok(None) => {}
                    Err(reason) => active.cli.refuse(reason).await,
                },
            }
        }
    }
}

impl BrainBackend for ClaudeBrain {
    fn route(&self) -> Route {
        Route::CLAUDE
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    async fn turn(&mut self, turn: TurnId, message: String) -> Result<(), DriverError> {
        let active = self.active.as_mut().ok_or(DriverError::NoSession)?;
        if !active.cli.running() {
            return Err(DriverError::NoSession);
        }
        if active.turn.is_some() {
            return Err(DriverError::TurnInProgress);
        }
        active.cli.prompt(&message).await?;
        active.turn = Some(Turn::new(turn));
        Ok(())
    }

    async fn interrupt(&mut self) -> Result<(), DriverError> {
        let active = self.active.as_mut().ok_or(DriverError::NoSession)?;
        // The session keeps an earlier turn's offer, which says nothing about one not begun.
        let Some(turn) = active.turn.as_mut().filter(|turn| !turn.awaiting_init) else {
            return Err(SendError::NotBegun.into());
        };
        turn.interrupted = true;
        active.cli.interrupt().await
    }

    fn recycle(
        &mut self,
        _summary: String,
    ) -> impl Future<Output = Result<(), DriverError>> + Send {
        ready(Err(DriverError::Unsupported { command: "recycle" }))
    }

    async fn next_event(&mut self) -> Option<BrainEvent> {
        loop {
            if let Heard::Event(event) = self.heard().await? {
                return Some(event);
            }
        }
    }
}

/// Declares a designed slot whose calls answer `RouteUnavailable`.
macro_rules! stub_brain {
    ($(#[$doc:meta])* $name:ident, $route:expr, $languages:expr, $error:expr) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub struct $name;

        impl BrainBackend for $name {
            fn route(&self) -> Route {
                $route
            }

            fn languages(&self) -> LanguageSupport {
                $languages
            }

            fn turn(
                &mut self,
                _turn: TurnId,
                _message: String,
            ) -> impl Future<Output = Result<(), DriverError>> + Send {
                ready(Err($error))
            }

            fn interrupt(&mut self) -> impl Future<Output = Result<(), DriverError>> + Send {
                ready(Err($error))
            }

            fn recycle(
                &mut self,
                _summary: String,
            ) -> impl Future<Output = Result<(), DriverError>> + Send {
                ready(Err($error))
            }

            fn next_event(&mut self) -> impl Future<Output = Option<BrainEvent>> + Send {
                ready(None)
            }
        }
    };
}

stub_brain!(
    /// The Codex brain, a designed slot.
    CodexBrain,
    Route::CODEX,
    LanguageSupport::Listed(Vec::new()),
    DriverError::RouteUnavailable { route: Route::CODEX }
);

stub_brain!(
    /// The `DeepSeek` brain, a designed slot (configuration only in v0.1).
    DeepSeekBrain,
    Route::DEEPSEEK,
    LanguageSupport::Listed(Vec::new()),
    DriverError::RouteUnavailable { route: Route::DEEPSEEK }
);

stub_brain!(
    /// A local model as the brain, a designed slot.
    LocalBrain,
    Route::LOCAL,
    LanguageSupport::Listed(Vec::new()),
    DriverError::RouteUnavailable { route: Route::LOCAL }
);

/// Every brain backend, dispatched by variant.
#[derive(Debug)]
pub enum AnyBrain {
    /// Claude.
    Claude(ClaudeBrain),
    /// Codex.
    Codex(CodexBrain),
    /// `DeepSeek`.
    DeepSeek(DeepSeekBrain),
    /// A local model.
    Local(LocalBrain),
}

impl AnyBrain {
    /// Starts one instance with its resolved model and endpoints. Read `Ready` before
    /// sending the first turn. A failed start leaves an `Exited` for that instance.
    pub async fn start(
        &mut self,
        spec: SessionSpec,
        which: BrainSlot,
        instance: u32,
        redactor: &Arc<Redactor>,
    ) -> Result<(), DriverError> {
        match self {
            Self::Claude(brain) => brain.start(spec, which, instance, redactor).await,
            Self::Codex(_) | Self::DeepSeek(_) | Self::Local(_) => {
                Err(DriverError::RouteUnavailable { route: self.route() })
            }
        }
    }

    /// Whether its process still takes turns. One that does not is ending, and its `Exited`, which
    /// says why, comes next.
    pub(crate) fn running(&self) -> bool {
        match self {
            Self::Claude(brain) => brain.active.as_ref().is_some_and(|on| on.cli.running()),
            Self::Codex(_) | Self::DeepSeek(_) | Self::Local(_) => false,
        }
    }

    /// What it says next to the component, which interrupts a turn only once it has begun.
    pub(crate) async fn heard(&mut self) -> Option<Heard> {
        match self {
            Self::Claude(brain) => brain.heard().await,
            Self::Codex(_) | Self::DeepSeek(_) | Self::Local(_) => None,
        }
    }

    /// Stops the process and waits for its exit. The next event carries the exit code, with
    /// `Ordered` as the reason.
    pub async fn stop(&mut self) {
        if let Self::Claude(brain) = self
            && let Some(active) = &mut brain.active
        {
            brain.pending = None;
            // Before the kill, so a dropped stop leaves an exit that says so.
            active.ordered = true;
            active.cli.kill().await;
        }
    }
}

impl BrainBackend for AnyBrain {
    fn route(&self) -> Route {
        match self {
            Self::Claude(brain) => brain.route(),
            Self::Codex(brain) => brain.route(),
            Self::DeepSeek(brain) => brain.route(),
            Self::Local(brain) => brain.route(),
        }
    }

    fn languages(&self) -> LanguageSupport {
        match self {
            Self::Claude(brain) => brain.languages(),
            Self::Codex(brain) => brain.languages(),
            Self::DeepSeek(brain) => brain.languages(),
            Self::Local(brain) => brain.languages(),
        }
    }

    async fn turn(&mut self, turn: TurnId, message: String) -> Result<(), DriverError> {
        match self {
            Self::Claude(brain) => brain.turn(turn, message).await,
            Self::Codex(brain) => brain.turn(turn, message).await,
            Self::DeepSeek(brain) => brain.turn(turn, message).await,
            Self::Local(brain) => brain.turn(turn, message).await,
        }
    }

    async fn interrupt(&mut self) -> Result<(), DriverError> {
        match self {
            Self::Claude(brain) => brain.interrupt().await,
            Self::Codex(brain) => brain.interrupt().await,
            Self::DeepSeek(brain) => brain.interrupt().await,
            Self::Local(brain) => brain.interrupt().await,
        }
    }

    async fn recycle(&mut self, summary: String) -> Result<(), DriverError> {
        match self {
            Self::Claude(brain) => brain.recycle(summary).await,
            Self::Codex(brain) => brain.recycle(summary).await,
            Self::DeepSeek(brain) => brain.recycle(summary).await,
            Self::Local(brain) => brain.recycle(summary).await,
        }
    }

    async fn next_event(&mut self) -> Option<BrainEvent> {
        match self {
            Self::Claude(brain) => brain.next_event().await,
            Self::Codex(brain) => brain.next_event().await,
            Self::DeepSeek(brain) => brain.next_event().await,
            Self::Local(brain) => brain.next_event().await,
        }
    }
}

/// The brain backend for `route`; `RouteUnavailable` for every route but Claude in v0.1, a name
/// no build knows included. The
/// harness component holds up to three, one per `BrainSlot`, and stamps every event with its
/// process's instance.
pub fn brain_for(route: Route, cfg: &HarnessConfig) -> Result<AnyBrain, DriverError> {
    match route {
        Route::CLAUDE => Ok(AnyBrain::Claude(ClaudeBrain {
            cfg: Box::new(cfg.clone()),
            active: None,
            pending: None,
        })),
        _ => Err(DriverError::RouteUnavailable { route }),
    }
}

/// The brain benchmark's script (B10, section 4.7): scripted turns, the brain cases of the
/// resolver golden file and interruptions mid-answer. WP3 adds the cases and interruptions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrainSuite {
    /// The scripted turns, in order.
    pub turns: Vec<String>,
}

/// What the brain benchmark measured; `None` where it measured nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainBenchResult {
    /// The route benchmarked.
    pub route: Route,
    /// The resolved model id, when the backend reported one.
    pub model: Option<String>,
    /// Time to the first spoken word, median, in milliseconds.
    pub first_word_p50_ms: Option<u32>,
    /// Time to the first spoken word, 95th percentile, in milliseconds.
    pub first_word_p95_ms: Option<u32>,
    /// The golden cases answered with the right action, per thousand.
    pub right_action_per_mille: Option<u16>,
}

/// Runs the brain benchmark (`eileen bench brain`, `CheckKind::BrainBenchmark`) against
/// `brain`. The stub measures nothing.
pub fn brain_benchmark(
    brain: &mut AnyBrain,
    _suite: &BrainSuite,
) -> impl Future<Output = BrainBenchResult> + Send {
    ready(BrainBenchResult {
        route: brain.route(),
        model: None,
        first_word_p50_ms: None,
        first_word_p95_ms: None,
        right_action_per_mille: None,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use eileen_contracts::harness::{BrainEvent, BrainExit, BrainSlot};
    use eileen_contracts::ids::{TurnId, WorkerSessionId};
    use eileen_contracts::jobs::TurnAuthority;
    use eileen_trace::Redactor;
    use tokio::time::{Instant, advance, timeout};

    use super::{Active, AnyBrain, BrainBackend as _, ClaudeBrain, Heard, Turn};
    use crate::DriverError;
    use crate::doing::Doing;
    use crate::stream::{Line, parse};
    use crate::worker::claude::ClaudeSession;
    use crate::worker::claude::tests::{HANG, refused, runtime};

    /// A ready brain's process, instance 1, between turns.
    fn active(doing: Doing, session: WorkerSessionId, cli: ClaudeSession) -> Active {
        Active {
            doing,
            session,
            cli,
            redactor: Arc::new(Redactor::new()),
            which: BrainSlot::Primary,
            instance: 1,
            tool_timeout: Duration::from_secs(150),
            turn: None,
            ordered: false,
        }
    }

    /// The ready brain whose process `cli` drives, for the component's tests.
    pub(crate) fn brain_on(cli: ClaudeSession) -> AnyBrain {
        let active = active(Doing::default(), WorkerSessionId::from_parts(1, 1), cli);
        let active = Some(Box::new(active));
        AnyBrain::Claude(ClaudeBrain { cfg: Box::default(), active, pending: None })
    }

    #[test]
    fn a_stop_while_it_is_being_killed_for_a_fault_makes_the_exit_an_ordered_one() {
        runtime().block_on(async {
            for (stopped, why) in [(false, BrainExit::SignedOut), (true, BrainExit::Ordered)] {
                let mut brain = brain_on(refused(DriverError::SignedOut));
                if stopped {
                    timeout(HANG, brain.stop()).await.unwrap();
                }
                let exit = timeout(HANG, brain.next_event()).await.unwrap();
                assert!(
                    matches!(exit, Some(BrainEvent::Exited { reason, .. }) if reason == why),
                    "stopped {stopped}: {exit:?}"
                );
            }
        });
    }

    /// Only the failed `result` of a CLI with no sign-in may come before the turn's init, and it
    /// says why the brain ends (section 3.3.8).
    #[tokio::test]
    async fn before_its_init_a_turn_takes_nothing_of_the_models() {
        let read = |line: String| parse(line.as_bytes(), &Redactor::new());
        let message = |block: &str| {
            read(format!(
                r#"{{"type":"assistant","message":{{"role":"assistant","content":[{block}]}},"parent_tool_use_id":null}}"#
            ))
        };
        let words = r#"{"type":"text","text":"Not logged in"}"#;
        let call =
            r#"{"type":"tool_use","id":"toolu_1","name":"mcp__eileen__jobs_control","input":{}}"#;
        let skill =
            r#"{"type":"tool_use","id":"toolu_2","name":"Skill","input":{"skill":"a-skill"}}"#;
        let result = |is_error: bool, text: &str| {
            read(format!(
                r#"{{"type":"result","subtype":"success","is_error":{is_error},"num_turns":1,"duration_ms":1,"duration_api_ms":0,"result":"{text}"}}"#
            ))
        };
        let session = WorkerSessionId::from_parts(1, 1);
        let mut active = active(Doing::default(), session, ClaudeSession::new());
        active.turn = Some(Turn::new(TurnId::from_parts(1, 1)));
        for (line, why) in [
            (message(words), DriverError::MissingInit),
            // Thoughts alone, which the parser drops: the model has begun.
            (message(""), DriverError::MissingInit),
            (message(call), DriverError::MissingInit),
            (message(&format!("{words},{call}")), DriverError::MissingInit),
            (message(&format!("{words},{skill}")), DriverError::MissingInit),
            (result(false, "It is noon."), DriverError::MissingInit),
            (result(true, "Not logged in \u{b7} Please run /login"), DriverError::SignedOut),
        ] {
            assert_eq!(active.on_line(line).err(), Some(why));
        }
    }

    /// Said twice, it would have the component write a second interrupt.
    #[tokio::test]
    async fn a_turn_begins_once_at_its_own_init() {
        let init = br#"{"type":"system","subtype":"init","session_id":"s","model":"m","mcp_servers":[{"name":"eileen","status":"connected"}]}"#;
        let init = || parse(init, &Redactor::new());
        let session = WorkerSessionId::from_parts(1, 1);
        let mut active = active(Doing::default(), session, ClaudeSession::new());
        assert!(matches!(active.on_line(init()), Ok(None)), "between turns");
        active.turn = Some(Turn::new(TurnId::from_parts(1, 1)));
        assert!(matches!(active.on_line(Line::Partial), Ok(None)), "no init yet");
        assert!(matches!(active.on_line(init()), Ok(Some(Heard::Begun))));
        assert!(matches!(active.on_line(init()), Ok(None)), "already begun");
    }

    /// The CLI's order for an interrupted turn is not recorded, so its call's block may come
    /// after its `result`.
    #[tokio::test]
    async fn a_call_read_between_turns_is_not_the_next_ones() {
        let (doing, session) = (Doing::default(), WorkerSessionId::from_parts(1, 1));
        let entry = doing.enter(session);
        entry.turn(TurnId::from_parts(1, 1), TurnAuthority::Ambient);
        entry.ended(TurnId::from_parts(1, 1));
        let mut active = active(doing.clone(), session, ClaudeSession::new());
        let call = parse(
            br#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"toolu_late","name":"mcp__eileen__jobs_control","input":{}}]},"parent_tool_use_id":null}"#,
            &Redactor::new(),
        );
        assert!(matches!(active.on_line(call), Ok(None)), "it says nothing to the core");
        entry.turn(TurnId::from_parts(1, 2), TurnAuthority::Addressed);
        assert_eq!(doing.origin(session, Some("toolu_late")), None);
        assert!(doing.origin(session, Some("toolu_new")).is_some(), "the next turn's own");
    }

    #[tokio::test(start_paused = true)]
    async fn the_deadline_runs_from_the_prompt_then_the_last_stream_event() {
        let mut turn = Turn::new(TurnId::from_parts(1, 1));
        let interval = Duration::from_secs(30);
        let tool_timeout = Duration::from_secs(150);
        assert_eq!(turn.until, Instant::now() + interval, "even before the init");
        let init = parse(
            br#"{"type":"system","subtype":"init","session_id":"s","model":"m"}"#,
            &Redactor::new(),
        );
        for line in [init, Line::Partial] {
            advance(Duration::from_secs(20)).await;
            turn.progress(&line, tool_timeout);
            assert_eq!(turn.until, Instant::now() + interval, "progress without speech");
        }
        let until = turn.until;
        advance(Duration::from_secs(20)).await;
        turn.progress(&Line::Unknown { kind: "keep_alive".to_owned() }, tool_timeout);
        let compacted =
            parse(br#"{"type":"system","subtype":"compact_boundary"}"#, &Redactor::new());
        turn.progress(&compacted, tool_timeout);
        assert_eq!(turn.until, until, "unrelated output cannot keep the turn alive");
    }

    #[tokio::test(start_paused = true)]
    async fn a_retry_line_restarts_the_silence_interval() {
        let mut turn = Turn { failing: true, ..Turn::new(TurnId::from_parts(1, 1)) };
        let line = parse(
            br#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":2000,"error_status":429,"error":"rate_limit"}"#,
            &Redactor::new(),
        );
        advance(Duration::from_secs(20)).await;
        turn.progress(&line, Duration::from_secs(150));
        assert_eq!(
            turn.until,
            Instant::now() + Duration::from_secs(30),
            "the CLI is still at work"
        );
        let until = turn.until;
        advance(Duration::from_secs(20)).await;
        turn.progress(&line, Duration::from_secs(150));
        assert_eq!(turn.until, until, "the same attempt again is no progress");
        let over = parse(
            br#"{"type":"system","subtype":"api_retry","attempt":11,"max_retries":10,"retry_delay_ms":2000,"error":"rate_limit"}"#,
            &Redactor::new(),
        );
        turn.progress(&over, Duration::from_secs(150));
        assert_eq!(turn.until, until, "nor an attempt past the CLI's own limit");
        turn.progress(&Line::Partial, Duration::from_secs(150));
        advance(Duration::from_secs(20)).await;
        turn.progress(&line, Duration::from_secs(150));
        let next_call = Instant::now() + Duration::from_secs(30);
        assert_eq!(turn.until, next_call, "a call after one that got through has its own tries");
    }

    /// The core ends a question whose calls fail in seconds, but only when it was told so.
    #[tokio::test(start_paused = true)]
    async fn a_retry_line_the_core_was_not_told_of_is_no_progress() {
        let mut turn = Turn::new(TurnId::from_parts(1, 1));
        let until = turn.until;
        let retry = parse(
            br#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":500,"error_status":400,"error":"invalid_request"}"#,
            &Redactor::new(),
        );
        advance(Duration::from_secs(20)).await;
        turn.progress(&retry, Duration::from_secs(150));
        assert_eq!(turn.until, until);
    }

    /// The next question waits until the turn has ended, so a CLI that goes on with its tries in
    /// spite of the interrupt is ended like one that says nothing.
    #[tokio::test(start_paused = true)]
    async fn a_retry_line_of_an_interrupted_turn_is_no_progress() {
        let AnyBrain::Claude(mut brain) = brain_on(ClaudeSession::new()) else {
            return;
        };
        let turn = Turn::new(TurnId::from_parts(1, 1));
        let turn = Turn { awaiting_init: false, failing: true, ..turn };
        let until = turn.until;
        brain.active.as_mut().unwrap().turn = Some(turn);
        let sent = brain.interrupt().await;
        assert!(sent.is_err(), "no process runs here, which makes no difference: {sent:?}");
        let turn = brain.active.as_mut().unwrap().turn.as_mut().unwrap();
        let retry = parse(
            br#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":500,"error_status":null,"error":"unknown"}"#,
            &Redactor::new(),
        );
        advance(Duration::from_secs(20)).await;
        turn.progress(&retry, Duration::from_secs(150));
        assert_eq!(turn.until, until);
        turn.progress(&Line::Partial, Duration::from_secs(150));
        assert!(turn.until > until, "a line of an answer still is, since that comes to an end");
    }
}
