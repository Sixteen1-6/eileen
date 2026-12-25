use eileen_contracts::core_io::{PathAccess, PathClass, PathFact, ShimRole};
use eileen_contracts::harness::{HookDecision, HookReply, PermissionDecision, WorkerRefusal};
use eileen_contracts::ids::{AgentInputId, Personal, ToolName, TraceCtx};
use eileen_contracts::jobs::{CallOrigin, Cost};
use eileen_core::worker_policy::{Worker, session_spec};
use serde_json::json;

use super::*;
use crate::mesh::question::LONGEST_WAIT;

mod drawn;
mod mode;
mod permits;
mod questions;
mod uses;

/// One thing an agent did, as a test reads it.
#[derive(Debug, Clone, PartialEq)]
enum Act {
    Command(WorkerCmd),
    /// The answer to a hook, and whether the tool may run.
    Hook(u64, bool),
    /// The answer to a hook: a person has to allow it.
    Asks(u64),
    /// The answer to a call: its words, and whether they are an answer.
    Reply(CallId, String, bool),
    Report(AgentEvent),
    /// A question, and its number.
    Ask(String, u64),
    /// A request for a permission, and its number.
    Want(Want, u64),
    /// The request of this number is given up.
    GivesUp(u64, PermitEnd),
}

/// Writes down what an agent does, and numbers its questions and requests.
#[derive(Debug, Default)]
struct Notes {
    acts: Vec<Act>,
    asked: u64,
    nobody: bool,
    /// Why nobody can be asked for a permission, if so.
    cannot: Option<CannotAsk>,
    /// Whether the bypass mode covers it; `None` for no.
    mode: Option<Covered>,
    /// Whether the home has answered its requests, and the agent has yet to hear so.
    answered: bool,
    /// Why the last use that did not run did not.
    why: String,
    /// What the model reads beside the result of the last use that was not refused, if anything.
    beside: Option<String>,
    /// How long the last answered call took, in milliseconds.
    took: u32,
}

impl Out for Notes {
    fn effect(&mut self, effect: Effect) {
        if let Effect::ToolReply { result, .. } = &effect {
            self.took = result.duration_ms;
        }
        if let Effect::Hook(_, HookReply::PreToolUse { decision, .. }) = &effect {
            if let HookDecision::Ask { reason, .. } | HookDecision::Deny { reason } = decision {
                self.why.clone_from(reason);
            }
            self.beside = match decision {
                HookDecision::Tell { words } => Some(words.clone()),
                HookDecision::Ask { words, .. } => words.clone(),
                HookDecision::None | HookDecision::Deny { .. } => None,
            };
        }
        self.acts.push(read(effect));
    }

    fn report(&mut self, event: AgentEvent) {
        self.acts.push(Act::Report(event));
    }

    fn ask(&mut self, parts: Vec<QuestionPart>) -> Option<u64> {
        if self.nobody {
            return None;
        }
        self.asked += 1;
        self.acts.push(Act::Ask(parts[0].text.get().clone(), self.asked));
        Some(self.asked)
    }

    fn want(&mut self, want: Want) -> Result<u64, CannotAsk> {
        if let Some(why) = self.cannot {
            return Err(why);
        }
        self.asked += 1;
        self.acts.push(Act::Want(want, self.asked));
        Ok(self.asked)
    }

    fn give_up(&mut self, request: u64, how: PermitEnd) -> bool {
        self.acts.push(Act::GivesUp(request, how));
        !self.answered
    }

    fn covered(&mut self) -> Covered {
        self.mode.unwrap_or(Covered::No)
    }
}

fn read(effect: Effect) -> Act {
    let family = effect.family();
    match effect {
        Effect::Worker(ws, command) => {
            assert_eq!(ws, session());
            Act::Command(command)
        }
        Effect::Hook(ws, HookReply::PreToolUse { request, decision }) => {
            assert_eq!(ws, session());
            match decision {
                HookDecision::None | HookDecision::Tell { .. } => Act::Hook(request, true),
                HookDecision::Ask { .. } => Act::Asks(request),
                HookDecision::Deny { .. } => Act::Hook(request, false),
            }
        }
        Effect::Hook(_, HookReply::PermissionRequest { request, decision }) => {
            assert!(matches!(decision, PermissionDecision::Deny { .. }));
            Act::Hook(request, false)
        }
        Effect::ToolReply { caller, call, result } => {
            assert_eq!(caller, self::caller());
            let [Content::Text(text)] = result.content.as_slice() else { panic!("{result:?}") };
            Act::Reply(call, text.get().clone(), !result.is_error)
        }
        Effect::Speech(_)
        | Effect::Audio(_)
        | Effect::Brain(_)
        | Effect::ToolForward { .. }
        | Effect::Sidecar(..)
        | Effect::Hud(_)
        | Effect::Learn(_)
        | Effect::Settings(_)
        | Effect::Persist(_)
        | Effect::Emit(_)
        | Effect::SetTimer { .. }
        | Effect::CancelTimer(_)
        | Effect::Incident(_)
        | Effect::Notify(_)
        | Effect::Machine(_) => panic!("an agent has no use for {family:?}"),
    }
}

/// An agent, and the time.
struct Bench {
    agent: Agent,
    out: Notes,
    now: Duration,
}

impl Bench {
    fn new() -> Self {
        Self::of(begin(), None)
    }

    /// One that the bypass mode has covered from its start.
    fn of(begin: Begin, mode: Option<Covered>) -> Self {
        let mut out = Notes { mode, ..Notes::default() };
        let agent = Agent::begin(begin, &mut out);
        Self { agent, out, now: Duration::ZERO }
    }

    /// An agent whose first turn is under way, and what it did until then forgotten.
    fn working() -> Self {
        Self::working_on(begin(), None)
    }

    fn working_on(begin: Begin, mode: Option<Covered>) -> Self {
        let mut bench = Self::of(begin, mode);
        bench.did(WorkerEvent::Ready { pid: 1 });
        bench.did(init());
        bench.acts();
        bench
    }

    /// An agent whose first turn is over.
    fn idle() -> Self {
        let mut bench = Self::working();
        bench.did(done(false, "Fixed."));
        bench.acts();
        bench
    }

    fn did(&mut self, event: WorkerEvent) {
        self.agent.heard(Heard::Did(event), self.now, &mut self.out);
    }

    fn hook(&mut self, request: u64, tool: &str) {
        let hook = hook(request, tool, PathClass::JobFolder);
        self.agent.heard(Heard::Hook(hook), self.now, &mut self.out);
    }

    fn call(&mut self, number: u64, tool: &str, args: Value) {
        self.agent.heard(call(number, tool, args), self.now, &mut self.out);
    }

    /// The session uses `ask_user`: its hook, which has to pass, and then its call.
    fn ask(&mut self, number: u64, question: &str) {
        self.ask_with(number, json!({ "question": question }));
    }

    fn ask_with(&mut self, number: u64, args: Value) {
        self.hook(number, ASK_USER_THERE);
        assert_eq!(self.out.acts.pop(), Some(Act::Hook(number, true)));
        self.call(number, ASK_USER, args);
    }

    fn told(&mut self, told: Told) {
        self.agent.told(told, self.now, &mut self.out);
    }

    fn message(&mut self, text: &str) {
        self.told(Told::Message(AgentInputId::from_parts(1, 1), text.to_owned()));
    }

    fn pass(&mut self, time: Duration) {
        self.now += time;
        self.agent.tick(self.now, &mut self.out);
    }

    /// What it did since this was last asked.
    fn acts(&mut self) -> Vec<Act> {
        mem::take(&mut self.out.acts)
    }
}

fn session() -> WorkerSessionId {
    WorkerSessionId::from_parts(1, 1)
}

fn job() -> JobId {
    JobId::from_parts(1, 2)
}

fn call_id(number: u64) -> CallId {
    CallId::from_parts(1, number.into())
}

/// The vendor's id for the use that hook or call `number` belongs to.
fn used(number: u64) -> String {
    format!("use {number}")
}

const fn caller() -> Caller {
    Caller::Shim { connection: 7, role: ShimRole::Brain }
}

fn spec() -> SessionSpec {
    session_spec(Worker {
        session: session(),
        folder: session(),
        kind: JobKind::Coding,
        route: Route::CLAUDE,
        model: "mid",
        trace: TraceCtx { job: Some(job()), ..TraceCtx::default() },
    })
}

fn begin() -> Begin {
    let (folder, task) = ("/there/cwd".to_owned(), "fix the test".to_owned());
    Begin { spec: spec(), folder, job: job(), task, reads_lines: false }
}

fn init() -> WorkerEvent {
    WorkerEvent::Init {
        session_id: "s".to_owned(),
        model: "a-model".to_owned(),
        tools: vec![],
        mcp_servers: vec![],
        plugins: vec![],
        capabilities: vec![],
    }
}

fn done(is_error: bool, summary: &str) -> WorkerEvent {
    WorkerEvent::TurnDone { cost: Cost::default(), is_error, summary: words(summary) }
}

/// The session tells that it uses `tool`, which hook `number` asks about.
fn tool_use(number: u64, tool: &str, input: Value) -> WorkerEvent {
    let (tool_use_id, name) = (used(number), tool.to_owned());
    WorkerEvent::ToolUse { tool_use_id, name, input: Untrusted::new(input) }
}

/// The result of use `number`, without an error if it is `ok`.
fn result(number: u64, ok: bool) -> WorkerEvent {
    WorkerEvent::ToolResult { tool_use_id: used(number), ok, observed: None }
}

/// The session is about to use `tool` on a file that lies in a place of this `class`.
fn hook(request: u64, tool: &str, class: PathClass) -> HookRequest {
    use_of(request, tool, json!({ "file_path": "a.rs" }), vec![path("file_path", class)])
}

/// Where the argument `arg` of a call leads.
fn path(arg: &str, class: PathClass) -> PathFact {
    PathFact {
        arg: arg.to_owned(),
        class,
        access: PathAccess::Read,
        canonical: Personal::new("somewhere".to_owned()),
        runs_code: false,
        opens_web: false,
        git_component: false,
    }
}

fn use_of(request: u64, tool: &str, input: Value, paths: Vec<PathFact>) -> HookRequest {
    HookRequest::PreToolUse {
        request,
        tool_name: tool.to_owned(),
        tool_input: Untrusted::new(input),
        tool_use_id: used(request),
        paths,
        git: vec![],
        urls: vec![],
    }
}

fn call(number: u64, tool: &str, args: Value) -> Heard {
    let origin = CallOrigin::Worker { job: job(), session: session(), route: Route::CLAUDE };
    let request = ToolCallRequest {
        caller: caller(),
        origin,
        tool: ToolName::new(tool).unwrap(),
        args: Untrusted::new(args),
        paths: vec![],
        urls: vec![],
        traceparent: None,
        tool_use_id: Some(used(number)),
    };
    Heard::Call(call_id(number), request)
}

fn words(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}

fn prompt(text: &str) -> Act {
    Act::Command(WorkerCmd::Prompt { text: text.to_owned() })
}

const fn interrupt() -> Act {
    Act::Command(WorkerCmd::Interrupt)
}

fn said(text: &str) -> Act {
    Act::Report(AgentEvent::Said { text: words(text) })
}

fn turn_ended(failed: bool, summary: &str) -> Act {
    Act::Report(AgentEvent::TurnEnded { failed, summary: words(summary) })
}

const fn unanswered(question: u64) -> Act {
    Act::Report(AgentEvent::Settled { question, answered: false })
}

fn refused(number: u64, why: &str) -> Act {
    Act::Reply(call_id(number), why.to_owned(), false)
}

fn answered(number: u64, answer: &str) -> Act {
    Act::Reply(call_id(number), answer.to_owned(), true)
}

fn asked(question: &str, number: u64) -> Act {
    Act::Ask(question.to_owned(), number)
}

fn started() -> Act {
    let [model, folder] = ["a-model", "/there/cwd"].map(|text| Some(words(text)));
    Act::Report(AgentEvent::Started { model, folder })
}

#[test]
fn an_agent_gets_its_task_once_its_session_is_ready_and_tells_what_it_does() {
    let mut bench = Bench::new();
    assert_eq!(bench.acts(), [Act::Command(WorkerCmd::Start(Box::new(spec())))]);
    bench.did(WorkerEvent::Ready { pid: 1 });
    let acts = bench.acts();
    let [Act::Command(WorkerCmd::Bind(task))] = acts.as_slice() else { panic!("{acts:?}") };
    assert_eq!((task.job, task.kind, task.task.as_str()), (job(), JobKind::Coding, "fix the test"));
    assert_eq!(task.trace, spec().trace);
    bench.did(init());
    assert_eq!(bench.acts(), [started()]);

    let (id, input) = (words(&used(1)), json!({"file_path": "a.rs"}));
    bench.did(WorkerEvent::Narration { line: words("Reading the test") });
    bench.did(tool_use(1, "Read", input.clone()));
    bench.hook(1, "Read");
    bench.did(result(1, true));
    bench.did(WorkerEvent::Text { delta: words("It was a typo.") });
    bench.did(WorkerEvent::Malformed { line_len: 9 });
    bench.did(done(false, "It was a typo."));
    let expected = [
        said("Reading the test"),
        Act::Report(AgentEvent::ToolUsed {
            id: id.clone(),
            tool: words("Read"),
            input: Untrusted::new(input),
        }),
        Act::Hook(1, true),
        Act::Report(AgentEvent::ToolDone { id, ok: true }),
        said("It was a typo."),
        turn_ended(false, "It was a typo."),
    ];
    assert_eq!(bench.acts(), expected);
    assert_eq!((bench.agent.over(), bench.agent.due()), (None, None), "it waits for a message");
}

#[test]
fn each_message_has_a_turn_of_its_own_in_order() {
    let mut bench = Bench::working();
    bench.message("one");
    bench.message("two");
    assert_eq!(bench.acts(), [], "they wait for the turn under way");
    bench.did(done(false, "Fixed."));
    assert_eq!(bench.acts(), [turn_ended(false, "Fixed."), prompt("one")]);
    bench.did(done(true, "It broke."));
    assert_eq!(bench.acts(), [turn_ended(true, "It broke."), prompt("two")]);
    bench.did(done(false, "Done."));
    assert_eq!(bench.acts(), [turn_ended(false, "Done.")]);
    bench.did(done(false, "Again?"));
    assert_eq!(bench.acts(), [], "a result with no turn is no message's");
    bench.message("three");
    assert_eq!(bench.acts(), [prompt("three")], "with no turn under way it goes at once");
}

/// How many messages were told that their turn is over.
fn ends(acts: &[Act]) -> usize {
    let ended = |act: &&Act| matches!(act, Act::Report(AgentEvent::TurnEnded { .. }));
    acts.iter().filter(ended).count()
}

#[test]
fn messages_have_an_end_each_also_from_a_cli_that_would_merge_them() {
    let mut bench = Bench::working();
    bench.message("one");
    bench.message("two");
    // What this CLI is given during a turn joins that turn, and one result ends it.
    let (mut works, mut ended) = (true, 0);
    while mem::take(&mut works) {
        bench.did(done(false, "Done."));
        let acts = bench.acts();
        ended += ends(&acts);
        works = acts.iter().any(|act| matches!(act, Act::Command(WorkerCmd::Prompt { .. })));
    }
    assert_eq!(ended, 3, "one for the task and one for each message");
    assert!(bench.agent.turn.is_none());
}

#[test]
fn a_message_has_one_end_however_its_turn_fails() {
    let signed_out = || WorkerEvent::AuthFailed { message: words("Please run /login") };
    let exit = || WorkerEvent::Exited { code: Some(1) };
    // What the session does after the task was given, and whether the agent stays.
    let failures = [
        (vec![done(true, "It broke.")], true),
        (vec![done(true, "It broke."), done(true, "It broke.")], true),
        (vec![exit()], false),
        (vec![done(true, "It broke."), exit()], false),
        (vec![signed_out(), done(true, "Please run /login"), exit()], false),
        (vec![WorkerEvent::MemoryLimit { limit_mb: 2048 }, exit()], false),
    ];
    for (events, stays) in failures {
        let mut bench = Bench::working();
        for event in events.clone() {
            bench.did(event);
        }
        assert_eq!(ends(&bench.acts()), 1, "{events:?}");
        assert_eq!(bench.agent.over().is_none(), stays, "{events:?}");
    }
}

#[test]
fn a_message_too_many_is_told_so_and_the_rest_keep_their_turns() {
    let mut bench = Bench::working();
    for number in 0..MAX_WAITING {
        bench.message(&number.to_string());
    }
    assert_eq!(bench.acts(), []);
    bench.message("too many");
    let acts = bench.acts();
    let [Act::Report(AgentEvent::TurnEnded { failed: true, summary })] = acts.as_slice() else {
        panic!("{acts:?}")
    };
    assert!(summary.get().contains("was not read"), "{summary:?}");
    bench.did(done(false, "Fixed."));
    assert_eq!(bench.acts(), [turn_ended(false, "Fixed."), prompt("0")]);
}

#[test]
fn what_comes_before_the_first_init_waits_for_it() {
    let mut bench = Bench::new();
    bench.did(WorkerEvent::Ready { pid: 1 });
    bench.acts();
    bench.hook(1, "Write");
    bench.hook(2, "Bash");
    bench.hook(3, ASK_USER_THERE);
    assert_eq!(bench.acts(), []);
    assert_eq!(bench.agent.due(), Some(HOLD));
    bench.did(init());
    let expected = [started(), Act::Hook(1, true), Act::Asks(2), Act::Hook(3, true)];
    assert_eq!(bench.acts(), expected, "the home hears first that it started");
    bench.call(3, ASK_USER, json!({"question": "Which one?"}));
    assert_eq!(bench.acts(), [asked("Which one?", 1)]);
}

#[test]
fn what_waits_too_long_or_is_too_much_is_refused() {
    let mut bench = Bench::new();
    bench.did(WorkerEvent::Ready { pid: 1 });
    bench.acts();
    bench.hook(1, ASK_USER_THERE);
    bench.pass(Duration::from_secs(4));
    bench.hook(2, "Write");
    bench.pass(HOLD.saturating_sub(Duration::new(4, 1)));
    assert_eq!(bench.acts(), []);
    bench.pass(Duration::from_nanos(1));
    assert_eq!(bench.acts(), [Act::Hook(1, false)]);
    bench.did(init());
    assert_eq!(bench.acts(), [started(), Act::Hook(2, true)]);
    bench.call(1, ASK_USER, json!({"question": "Which one?"}));
    assert_eq!(bench.acts(), [refused(1, NOT_NOW)], "its use was not let through");

    let mut bench = Bench::new();
    bench.acts();
    for request in 0..MAX_HELD as u64 {
        bench.hook(request, "Write");
    }
    assert_eq!(bench.acts(), []);
    bench.hook(99, "Write");
    assert_eq!(bench.acts(), [Act::Hook(99, false)]);
}

#[test]
fn a_session_that_shows_no_init_in_time_is_ended() {
    let mut bench = Bench::new();
    bench.pass(INIT_WITHIN);
    bench.did(WorkerEvent::Ready { pid: 1 });
    bench.acts();
    assert_eq!(bench.agent.due(), Some(INIT_WITHIN * 2), "counted from when it got its task");
    bench.pass(INIT_WITHIN.saturating_sub(Duration::from_nanos(1)));
    assert_eq!(bench.acts(), []);
    bench.pass(Duration::from_nanos(1));
    let mut acts = bench.acts();
    assert_eq!(acts.pop(), Some(Act::Command(WorkerCmd::Cancel)));
    assert_eq!(failure(&acts), "Claude did not begin in time, so it was ended.");
    assert_eq!(bench.agent.due(), Some(bench.now + GONE_WITHIN));
    bench.did(init());
    bench.did(WorkerEvent::Exited { code: None });
    assert_eq!((bench.acts(), bench.agent.over()), (vec![], Some(AgentEnd::NotStarted)));

    let mut bench = Bench::working();
    assert_eq!(bench.agent.due(), None);
    bench.pass(INIT_WITHIN);
    assert_eq!(bench.acts(), [], "this one came in time");
    bench.did(done(false, "Fixed."));
    bench.message("and now?");
    assert_eq!(bench.agent.due(), None, "only the first one is waited for");

    // A turn can fail before the first init. The next message then has the whole time again.
    let mut bench = Bench::new();
    bench.did(WorkerEvent::Ready { pid: 1 });
    bench.did(done(true, "Overloaded."));
    assert_eq!(bench.agent.due(), None);
    bench.pass(INIT_WITHIN);
    bench.message("try again");
    assert_eq!(bench.agent.due(), Some(INIT_WITHIN * 2));
    bench.did(init());
    bench.did(done(false, "Fixed."));
    assert_eq!(bench.acts().pop(), Some(turn_ended(false, "Fixed.")));
}

#[test]
fn a_tool_runs_only_in_a_turn_and_only_as_the_rule_has_it() {
    let mut bench = Bench::working();
    for (request, tool) in (1..).zip(["Write", "Read", ASK_USER_THERE]) {
        bench.hook(request, tool);
        assert_eq!(bench.acts(), [Act::Hook(request, true)], "{tool}");
    }
    bench.hook(4, "Bash");
    let elsewhere = Heard::Hook(hook(5, "Write", PathClass::Elsewhere));
    bench.agent.heard(elsewhere, bench.now, &mut bench.out);
    assert_eq!(bench.acts(), [Act::Asks(4), Act::Asks(5)]);
    for (request, tool) in (6..).zip(["mcp__eileen__report", "mcp__eileen__approve"]) {
        bench.hook(request, tool);
        assert_eq!(bench.acts(), [Act::Hook(request, false)], "{tool} is not for an agent");
        assert_eq!(bench.out.why, NO_TOOL);
    }
    let permission = HookRequest::PermissionRequest {
        request: 8,
        tool_name: "Write".to_owned(),
        tool_input: Untrusted::new(Value::Null),
        tool_use_id: None,
    };
    bench.agent.heard(Heard::Hook(permission), bench.now, &mut bench.out);
    bench.agent.heard(Heard::Hook(HookRequest::SubagentStop), bench.now, &mut bench.out);
    assert_eq!(bench.acts(), [Act::Hook(8, false)], "and what only tells something gets no answer");

    bench.did(done(false, "Fixed."));
    bench.acts();
    bench.hook(9, "Write");
    bench.hook(10, ASK_USER_THERE);
    let none = [Act::Hook(9, false), Act::Hook(10, false)];
    assert_eq!(bench.acts(), none, "no turn is under way");
    bench.message("more");
    bench.told(Told::Interrupt);
    bench.acts();
    bench.hook(9, "Write");
    bench.hook(10, ASK_USER_THERE);
    assert_eq!(bench.acts(), none, "nor in a turn that was interrupted");
}

#[test]
fn an_interrupt_ends_the_turn_and_the_agent_stays() {
    let mut bench = Bench::working();
    bench.message("more");
    bench.told(Told::Interrupt);
    assert_eq!(bench.acts(), [interrupt()]);
    bench.did(done(true, "[a diagnostic]"));
    assert_eq!(bench.acts(), [turn_ended(false, "Interrupted."), prompt("more")]);
    bench.did(done(true, "It broke."));
    assert_eq!(bench.acts(), [turn_ended(true, "It broke.")], "the next one was not interrupted");
    bench.told(Told::Interrupt);
    assert_eq!(bench.acts(), [], "no turn is under way");
    // The turn was over before the interrupt reached it.
    bench.message("again");
    bench.told(Told::Interrupt);
    bench.acts();
    bench.did(done(false, "Done."));
    assert_eq!(bench.acts(), [turn_ended(false, "Done.")]);

    // The harness takes none before the first init.
    let mut bench = Bench::new();
    bench.did(WorkerEvent::Ready { pid: 1 });
    bench.acts();
    bench.told(Told::Interrupt);
    assert_eq!(bench.acts(), []);
    bench.did(init());
    assert_eq!(bench.acts(), [started(), interrupt()]);
}

#[test]
fn an_interrupted_turn_has_one_end_also_when_the_cli_passes_over_the_interrupt() {
    // The CLI had not begun with the message when the first interrupt came.
    let mut bench = Bench::idle();
    bench.message("more");
    bench.told(Told::Interrupt);
    assert_eq!(bench.acts(), [prompt("more"), interrupt()]);
    bench.pass(AGAIN_AFTER.saturating_sub(Duration::from_nanos(1)));
    bench.told(Told::Interrupt);
    assert_eq!(bench.acts(), [interrupt()], "the home's own go through at once");
    assert_eq!(bench.agent.due(), Some(AGAIN_AFTER), "and move nothing");
    bench.pass(Duration::from_nanos(1));
    assert_eq!(bench.acts(), [interrupt()]);
    bench.did(done(true, "[a diagnostic]"));
    bench.did(done(true, "[a diagnostic]"));
    assert_eq!(bench.acts(), [turn_ended(false, "Interrupted.")]);
    assert_eq!(bench.agent.due(), None);

    // One that never stops. The next message must not get its result.
    let mut bench = Bench::working();
    bench.message("more");
    bench.told(Told::Interrupt);
    for _ in 1..MAX_INTERRUPTS {
        bench.pass(AGAIN_AFTER * 100);
        let again = Some(bench.now + AGAIN_AFTER);
        assert_eq!(bench.agent.due(), again, "as long again, however late this one came");
    }
    assert_eq!(bench.acts(), vec![interrupt(); MAX_INTERRUPTS as usize]);
    bench.pass(AGAIN_AFTER);
    let mut acts = bench.acts();
    assert_eq!(acts.pop(), Some(Act::Command(WorkerCmd::Cancel)));
    assert_eq!(failure(&acts), "Claude did not stop when it was told to, so it was ended.");
    assert_eq!(bench.agent.due(), Some(bench.now + GONE_WITHIN));
    bench.did(done(true, "[a diagnostic]"));
    bench.did(WorkerEvent::Exited { code: None });
    assert_eq!((bench.acts(), bench.agent.over()), (vec![], Some(AgentEnd::Stopped)));

    // Nor does it wait for ever for a session that never shows its first init.
    let mut bench = Bench::new();
    bench.did(WorkerEvent::Ready { pid: 1 });
    bench.told(Told::Interrupt);
    bench.acts();
    for _ in 0..MAX_INTERRUPTS {
        bench.pass(AGAIN_AFTER);
    }
    let acts = bench.acts();
    assert_eq!((ends(&acts), acts.last()), (1, Some(&Act::Command(WorkerCmd::Cancel))));
}

/// Why the agent's last turn failed.
fn failure(acts: &[Act]) -> &str {
    let [.., Act::Report(AgentEvent::TurnEnded { failed: true, summary })] = acts else {
        panic!("{acts:?}")
    };
    summary.get()
}

#[test]
fn a_session_that_exits_ends_its_agent_with_why() {
    let mut bench = Bench::new();
    bench.message("more");
    bench.hook(1, "Write");
    bench.acts();
    bench.did(WorkerEvent::Exited { code: Some(3) });
    let mut acts = bench.acts();
    assert_eq!(acts.pop(), Some(Act::Hook(1, false)), "what still waited has its answer");
    assert!(failure(&acts).starts_with("Claude did not start (exit code 3)."), "{acts:?}");
    assert_eq!(bench.agent.over(), Some(AgentEnd::NotStarted));

    let mut bench = Bench::new();
    bench.acts();
    bench.did(WorkerEvent::Refused { reason: WorkerRefusal::EileenNotConnected });
    bench.did(WorkerEvent::Exited { code: None });
    let why = "Claude could not go on: the worker could not reach Eileen's tools.";
    assert_eq!(failure(&bench.acts()), why);
    assert_eq!(bench.agent.over(), Some(AgentEnd::NotStarted));

    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.acts();
    bench.did(WorkerEvent::Exited { code: Some(1) });
    let acts = bench.acts();
    assert_eq!(acts[..2], [refused(1, WITHDRAWN), unanswered(1)]);
    assert_eq!(failure(&acts), "Claude ended in the middle of its turn (exit code 1).");
    assert_eq!(bench.agent.over(), Some(AgentEnd::Exited));

    let mut bench = Bench::working();
    bench.did(WorkerEvent::MemoryLimit { limit_mb: 2048 });
    bench.did(WorkerEvent::Exited { code: None });
    let why = "Claude could not go on: it reached its memory limit of 2048 MB.";
    assert_eq!(failure(&bench.acts()), why);

    let mut bench = Bench::idle();
    bench.did(WorkerEvent::Exited { code: Some(0) });
    assert_eq!((bench.acts(), bench.agent.over()), (vec![], Some(AgentEnd::Exited)));
    bench.message("still there?");
    bench.hook(2, "Write");
    assert_eq!(bench.acts(), [Act::Hook(2, false)], "nothing begins any more");
}

#[test]
fn a_missing_sign_in_ends_the_agent_and_says_what_to_do() {
    // A CLI that nobody signed in to may write no init at all.
    let mut without_init = Bench::new();
    without_init.did(WorkerEvent::Ready { pid: 1 });
    without_init.acts();
    for mut bench in [Bench::working(), without_init] {
        bench.did(WorkerEvent::AuthFailed { message: words("Please run /login") });
        let mut acts = bench.acts();
        assert_eq!(acts.pop(), Some(Act::Command(WorkerCmd::Cancel)));
        assert!(failure(&acts).starts_with("Claude is not signed in on the agent's computer"));
        bench.did(done(true, "Please run /login"));
        assert_eq!((bench.acts(), bench.agent.over()), (vec![], None));
        bench.did(WorkerEvent::Exited { code: None });
        assert_eq!((bench.acts(), bench.agent.over()), (vec![], Some(AgentEnd::SignIn)));
    }
}

#[test]
fn an_agent_that_is_ended_is_over_when_its_session_is_gone() {
    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.message("more");
    bench.acts();
    bench.agent.end(AgentEnd::Stopped, bench.now, &mut bench.out);
    bench.agent.end(AgentEnd::Exited, bench.now, &mut bench.out);
    let cancel = Act::Command(WorkerCmd::Cancel);
    assert_eq!(bench.acts(), [cancel, refused(1, WITHDRAWN), unanswered(1)]);
    bench.message("still there?");
    bench.told(Told::Interrupt);
    bench.did(WorkerEvent::Text { delta: words("Yes") });
    bench.did(done(false, "Yes"));
    assert_eq!(bench.acts(), []);
    bench.hook(2, "Write");
    bench.call(3, ASK_USER, json!({"question": "Really?"}));
    assert_eq!(bench.acts(), [Act::Hook(2, false), refused(3, NOT_NOW)]);
    assert_eq!(bench.agent.over(), None);
    bench.did(WorkerEvent::Exited { code: None });
    assert_eq!((bench.acts(), bench.agent.over()), (vec![], Some(AgentEnd::Stopped)));

    // One whose exit never comes does not stay for ever.
    let mut bench = Bench::new();
    bench.hook(1, "Write");
    bench.acts();
    bench.agent.end(AgentEnd::Stopped, bench.now, &mut bench.out);
    assert_eq!(bench.acts(), [Act::Command(WorkerCmd::Cancel), Act::Hook(1, false)]);
    bench.hook(2, "Write");
    assert_eq!(bench.acts(), [Act::Hook(2, false)], "nothing waits for an init any more");
    assert_eq!(bench.agent.due(), Some(GONE_WITHIN));
    bench.pass(GONE_WITHIN);
    assert_eq!(bench.agent.over(), Some(AgentEnd::Stopped));
}
