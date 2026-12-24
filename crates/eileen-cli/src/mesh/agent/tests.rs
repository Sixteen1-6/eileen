use eileen_contracts::core_io::{PathAccess, PathClass, PathFact, ShimRole};
use eileen_contracts::harness::{HookDecision, HookReply, PermissionDecision, WorkerRefusal};
use eileen_contracts::ids::{AgentInputId, Personal, ToolName, TraceCtx};
use eileen_contracts::jobs::{CallOrigin, Cost};
use eileen_core::worker_policy::{Worker, session_spec};
use serde_json::json;

use super::*;
use crate::mesh::question::LONGEST_WAIT;

mod drawn;

/// One thing an agent did, as a test reads it.
#[derive(Debug, Clone, PartialEq)]
enum Act {
    Command(WorkerCmd),
    /// The answer to a hook, and whether the tool may run.
    Hook(u64, bool),
    /// The answer to a call: its words, and whether they are an answer.
    Reply(CallId, String, bool),
    Report(AgentEvent),
    /// A question, and its number.
    Ask(String, u64),
}

/// Writes down what an agent does, and numbers its questions.
#[derive(Debug, Default)]
struct Notes {
    acts: Vec<Act>,
    asked: u64,
    nobody: bool,
    /// How long the last answered call took, in milliseconds.
    took: u32,
}

impl Out for Notes {
    fn effect(&mut self, effect: Effect) {
        if let Effect::ToolReply { result, .. } = &effect {
            self.took = result.duration_ms;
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
            assert!(!matches!(decision, HookDecision::Ask { .. }), "nobody asks here yet");
            Act::Hook(request, decision == HookDecision::None)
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
        let mut out = Notes::default();
        let (folder, task) = ("/there/cwd".to_owned(), "fix the test".to_owned());
        let agent = Agent::begin(spec(), folder, job(), task, &mut out);
        Self { agent, out, now: Duration::ZERO }
    }

    /// An agent whose first turn is under way, and what it did until then forgotten.
    fn working() -> Self {
        let mut bench = Self::new();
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

    fn call(&mut self, number: u128, tool: &str, args: Value) {
        self.agent.heard(call(number, tool, args), self.now, &mut self.out);
    }

    fn ask(&mut self, number: u128, question: &str) {
        self.call(number, ASK_USER, json!({ "question": question }));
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

fn call_id(number: u128) -> CallId {
    CallId::from_parts(1, number)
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

fn hook(request: u64, tool: &str, class: PathClass) -> HookRequest {
    let path = PathFact {
        arg: "file_path".to_owned(),
        class,
        access: PathAccess::Write,
        canonical: Personal::new("somewhere".to_owned()),
        runs_code: false,
        opens_web: false,
        git_component: false,
    };
    HookRequest::PreToolUse {
        request,
        tool_name: tool.to_owned(),
        tool_input: Untrusted::new(Value::Null),
        tool_use_id: "u".to_owned(),
        paths: vec![path],
        git: vec![],
        urls: vec![],
    }
}

fn call(number: u128, tool: &str, args: Value) -> Heard {
    let origin = CallOrigin::Worker { job: job(), session: session(), route: Route::CLAUDE };
    let request = ToolCallRequest {
        caller: caller(),
        origin,
        tool: ToolName::new(tool).unwrap(),
        args: Untrusted::new(args),
        paths: vec![],
        urls: vec![],
        traceparent: None,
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

fn refused(number: u128, why: &str) -> Act {
    Act::Reply(call_id(number), why.to_owned(), false)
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

    let (id, input) = ("u1".to_owned(), Untrusted::new(json!({"file_path": "a.rs"})));
    bench.did(WorkerEvent::Narration { line: words("Reading the test") });
    bench.did(WorkerEvent::ToolUse {
        tool_use_id: id.clone(),
        name: "Read".to_owned(),
        input: input.clone(),
    });
    bench.did(WorkerEvent::ToolResult { tool_use_id: id.clone(), ok: true, observed: None });
    bench.did(WorkerEvent::Text { delta: words("It was a typo.") });
    bench.did(WorkerEvent::Malformed { line_len: 9 });
    bench.did(done(false, "It was a typo."));
    let expected = [
        said("Reading the test"),
        Act::Report(AgentEvent::ToolUsed { id: words(&id), tool: words("Read"), input }),
        Act::Report(AgentEvent::ToolDone { id: words(&id), ok: true }),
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
    bench.ask(3, "Which one?");
    assert_eq!(bench.acts(), []);
    assert_eq!(bench.agent.due(), Some(HOLD));
    bench.did(init());
    let expected = [started(), Act::Hook(1, true), Act::Hook(2, false), asked("Which one?", 1)];
    assert_eq!(bench.acts(), expected, "the home hears first that it started");
}

#[test]
fn what_waits_too_long_or_is_too_much_is_refused() {
    let mut bench = Bench::new();
    bench.did(WorkerEvent::Ready { pid: 1 });
    bench.acts();
    bench.hook(1, "Write");
    bench.pass(Duration::from_secs(4));
    bench.ask(2, "Which one?");
    bench.pass(HOLD.saturating_sub(Duration::new(4, 1)));
    assert_eq!(bench.acts(), []);
    bench.pass(Duration::from_nanos(1));
    assert_eq!(bench.acts(), [Act::Hook(1, false)]);
    bench.did(init());
    assert_eq!(bench.acts(), [started(), asked("Which one?", 1)]);

    let mut bench = Bench::new();
    bench.acts();
    for request in 0..MAX_HELD as u64 {
        bench.hook(request, "Write");
    }
    assert_eq!(bench.acts(), []);
    bench.hook(99, "Write");
    bench.ask(100, "Which one?");
    assert_eq!(bench.acts(), [Act::Hook(99, false), refused(100, NOT_NOW)]);
}

#[test]
fn a_tool_passes_only_in_a_turn_and_as_a_worker_of_the_core_may_use_it() {
    let mut bench = Bench::working();
    let tools = ["Write", "Read", ASK_USER_THERE, "Bash", "Glob", "mcp__eileen__report"];
    for (request, tool) in (1..).zip(tools) {
        bench.hook(request, tool);
        assert_eq!(bench.acts(), [Act::Hook(request, request <= 3)], "{tool}");
    }
    let elsewhere = Heard::Hook(hook(7, "Write", PathClass::Elsewhere));
    bench.agent.heard(elsewhere, bench.now, &mut bench.out);
    assert_eq!(bench.acts(), [Act::Hook(7, false)]);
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
    bench.ask(10, "Which one?");
    assert_eq!(bench.acts(), [Act::Hook(9, false), refused(10, NOT_NOW)], "no turn is under way");
    bench.message("more");
    bench.told(Told::Interrupt);
    bench.acts();
    bench.hook(11, "Write");
    bench.ask(12, "Which one?");
    let expected = [Act::Hook(11, false), refused(12, NOT_NOW)];
    assert_eq!(bench.acts(), expected, "nor in a turn that was interrupted");
}

#[test]
fn a_question_goes_home_and_its_answer_comes_back_to_its_call() {
    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.pass(Duration::from_secs(1));
    bench.ask(2, "And where?");
    assert_eq!(bench.acts(), [asked("Which one?", 1), asked("And where?", 2)]);
    bench.pass(Duration::from_secs(3));
    bench.told(Told::Answer(2, vec!["here".to_owned()]));
    assert_eq!(bench.acts(), [Act::Reply(call_id(2), "here".to_owned(), true)]);
    assert_eq!(bench.out.took, 3000);
    bench.told(Told::Answer(1, vec!["blue".to_owned()]));
    assert_eq!(bench.acts(), [Act::Reply(call_id(1), "blue".to_owned(), true)]);
    assert_eq!(bench.agent.due(), None);

    bench.call(3, "report", json!({}));
    bench.call(4, ASK_USER, json!({"question": "What is your password?"}));
    let acts = bench.acts();
    assert_eq!(acts[0], refused(3, NO_TOOL));
    assert!(matches!(&acts[1], Act::Reply(_, why, false) if why.contains("Never ask")), "{acts:?}");
    for number in 0..=MAX_OPEN as u128 {
        bench.ask(number, "And?");
    }
    assert_eq!(bench.acts()[MAX_OPEN..], [refused(MAX_OPEN as u128, TOO_MANY)]);
    let mut bench = Bench::working();
    bench.out.nobody = true;
    bench.ask(1, "Which one?");
    assert_eq!(bench.acts(), [refused(1, NOT_NOW)], "the host is gone");
}

#[test]
fn a_question_that_nobody_answers_in_time_is_closed_for_both() {
    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.call(2, ASK_USER, json!({"question": "Now?", "timeout_s": 60}));
    bench.acts();
    assert_eq!(bench.agent.due(), Some(Duration::from_mins(1)), "the first that runs out");
    bench.pass(Duration::from_secs(59));
    assert_eq!(bench.acts(), []);
    bench.pass(Duration::from_secs(1));
    assert_eq!(bench.acts(), [refused(2, UNANSWERED), unanswered(2)]);
    assert_eq!(bench.agent.due(), Some(LONGEST_WAIT));
    bench.pass(LONGEST_WAIT);
    assert_eq!(bench.acts(), [refused(1, UNANSWERED), unanswered(1)]);
}

#[test]
fn a_question_closes_with_its_turn_and_with_an_interrupt() {
    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.acts();
    bench.did(done(false, "Never mind."));
    let closed = [refused(1, WITHDRAWN), unanswered(1)];
    assert_eq!(bench.acts(), [&closed[..], &[turn_ended(false, "Never mind.")]].concat());

    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.acts();
    bench.told(Told::Interrupt);
    assert_eq!(bench.acts(), [&closed[..], &[interrupt()]].concat());
}

#[test]
fn an_answer_that_crosses_with_the_end_of_its_question_comes_with_the_next_message() {
    let blue = || Told::Answer(1, vec!["blue".to_owned()]);
    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.pass(LONGEST_WAIT);
    bench.acts();
    bench.told(blue());
    bench.did(done(false, "Fixed."));
    assert_eq!(bench.acts(), [turn_ended(false, "Fixed.")], "it starts no turn");
    bench.message("more");
    bench.message("and more");
    let late = "The answer to your earlier question \"Which one?\": blue\n\nmore";
    assert_eq!(bench.acts(), [prompt(late)]);
    bench.did(done(false, "Blue, then."));
    assert_eq!(bench.acts(), [turn_ended(false, "Blue, then."), prompt("and more")], "it once");

    // Only so much is remembered. An answer to an older question does not name it.
    let mut bench = Bench::working();
    for number in 1..=REMEMBERED as u128 + 1 {
        bench.ask(number, "Which one?");
        bench.pass(LONGEST_WAIT);
    }
    for _ in 0..=REMEMBERED {
        bench.told(blue());
    }
    bench.did(done(false, "Never mind."));
    bench.acts();
    bench.message("more");
    let acts = bench.acts();
    let [Act::Command(WorkerCmd::Prompt { text })] = acts.as_slice() else { panic!("{acts:?}") };
    let late: Vec<_> = text.split("\n\n").collect();
    assert_eq!(late.len(), REMEMBERED + 1);
    assert_eq!(late[0], "The answer to your earlier question: blue");
}

#[test]
fn a_call_the_session_gave_up_on_closes_its_question() {
    let use_of = |id: &str, tool: &str, question: &str| WorkerEvent::ToolUse {
        tool_use_id: id.to_owned(),
        name: tool.to_owned(),
        input: Untrusted::new(json!({ "question": question })),
    };
    let result =
        |id: &str, ok| WorkerEvent::ToolResult { tool_use_id: id.to_owned(), ok, observed: None };
    let mut bench = Bench::working();
    bench.did(use_of("u1", ASK_USER_THERE, "Which one?"));
    bench.did(use_of("u2", ASK_USER_THERE, "And where?"));
    bench.did(use_of("u3", "Grep", "And where?"));
    bench.ask(1, "Which one?");
    bench.ask(2, "And where?");
    bench.did(result("u3", false));
    bench.acts();
    bench.did(result("u1", false));
    let gone = Act::Report(AgentEvent::ToolDone { id: words("u1"), ok: false });
    assert_eq!(bench.acts(), [refused(1, WITHDRAWN), unanswered(1), gone]);
    bench.did(result("u2", true));
    bench.acts();
    bench.told(Told::Answer(2, vec!["here".to_owned()]));
    assert_eq!(bench.acts(), [Act::Reply(call_id(2), "here".to_owned(), true)]);

    // A use of an earlier turn has nothing to do with a question of this one.
    bench.did(use_of("u4", ASK_USER_THERE, "And when?"));
    bench.did(done(false, "Never mind."));
    bench.message("more");
    bench.ask(3, "And when?");
    bench.did(result("u4", false));
    bench.acts();
    bench.told(Told::Answer(3, vec!["now".to_owned()]));
    assert_eq!(bench.acts(), [Act::Reply(call_id(3), "now".to_owned(), true)]);

    // Only so many uses are remembered. The question of one more stays open until its turn ends.
    let mut bench = Bench::working();
    for number in 0..MAX_HELD {
        bench.did(use_of(&number.to_string(), ASK_USER_THERE, "And?"));
    }
    bench.did(use_of("u5", ASK_USER_THERE, "Which one?"));
    bench.ask(1, "Which one?");
    bench.did(result("u5", false));
    bench.acts();
    bench.told(Told::Answer(1, vec!["blue".to_owned()]));
    assert_eq!(bench.acts(), [Act::Reply(call_id(1), "blue".to_owned(), true)]);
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
    let mut bench = Bench::working();
    bench.did(WorkerEvent::AuthFailed { message: words("Please run /login") });
    let mut acts = bench.acts();
    assert_eq!(acts.pop(), Some(Act::Command(WorkerCmd::Cancel)));
    assert!(failure(&acts).starts_with("Claude is not signed in on the agent's computer"));
    bench.did(done(true, "Please run /login"));
    assert_eq!((bench.acts(), bench.agent.over()), (vec![], None));
    bench.did(WorkerEvent::Exited { code: None });
    assert_eq!((bench.acts(), bench.agent.over()), (vec![], Some(AgentEnd::SignIn)));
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
    bench.ask(3, "Really?");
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
