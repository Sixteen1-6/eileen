//! Draws what an agent's session and its home do, in any order, and checks what must hold in every
//! one. The home is the real book of a node, so this also says that the two agree.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use eileen_contracts::ids::{AgentId, WallTime};
use eileen_contracts::mesh::{
    AgentEntry, AgentPage, AgentState, AnswerAgent, OneAgent, ReadAgent, RouteOffer, StartAgent,
    TellAgent, name,
};
use eileen_mesh::agents::{Agents, Order};
use proptest::prelude::*;
use serde_json::to_value;

use super::*;

#[derive(Debug, Clone, Copy)]
enum Step {
    /// The session goes on: it gets ready, begins a turn, shows its first init, or is gone once it
    /// was cancelled.
    Go,
    /// It asks whether a tool may run. That overtakes what it wrote and nobody read yet.
    Hook,
    /// It calls `ask_user`, which does too.
    Ask,
    /// It gives up on such a call.
    GiveUp,
    /// It ends its turn.
    Done,
    /// It is gone.
    Crash,
    /// The agent reads the next thing its session wrote.
    Read,
    /// The home sends a message, an answer to its oldest open question, or an interrupt.
    Tell,
    Answer,
    Interrupt,
    /// The agent reads the next thing its home said.
    Hear,
    /// Time passes, in seconds.
    Wait(u32),
    /// The agent has to end.
    End,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        12 => Just(Step::Go),
        20 => Just(Step::Read),
        4 => Just(Step::Hook),
        6 => Just(Step::Ask),
        2 => Just(Step::GiveUp),
        8 => Just(Step::Done),
        6 => Just(Step::Tell),
        6 => Just(Step::Answer),
        4 => Just(Step::Interrupt),
        14 => Just(Step::Hear),
        2 => prop_oneof![1_u32..12, 40_000_u32..50_000].prop_map(Step::Wait),
        1 => prop_oneof![8 => Just(Step::Go), 1 => Just(Step::Crash), 1 => Just(Step::End)],
    ]
}

const AGENT: AgentId = AgentId::from_parts(1, 9);

/// The agent's session and its home.
#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts about one session")]
struct World {
    /// What the session wrote and the agent has not read.
    written: VecDeque<WorkerEvent>,
    ready: bool,
    /// Whether it wrote its first init, and whether the agent read it.
    shown: bool,
    seen: bool,
    cancelled: bool,
    gone: bool,
    /// What it was given and has not begun.
    lines: VecDeque<String>,
    in_turn: bool,
    interrupted: bool,
    /// It never does what an interrupt says.
    deaf: bool,
    hooks: BTreeSet<u64>,
    calls: BTreeMap<CallId, String>,
    /// What the model was given: what began each turn, and the answers to its calls.
    turns: Vec<String>,
    replies: Vec<String>,

    book: Agents,
    /// The questions the home may answer, and the turns it saw end.
    open: BTreeSet<u64>,
    ended: usize,
    /// What the home said and the agent has not read.
    orders: VecDeque<Told>,
    messages: Vec<String>,
    answers: Vec<String>,
    made: u64,
}

impl Out for World {
    fn effect(&mut self, effect: Effect) {
        match read(effect) {
            Act::Command(WorkerCmd::Start(_)) => {}
            Act::Command(WorkerCmd::Bind(task)) => self.line(task.task),
            Act::Command(WorkerCmd::Prompt { text }) => self.line(text),
            Act::Command(WorkerCmd::Interrupt) => {
                assert!(self.shown, "the harness takes no interrupt before the first init");
                // It passes over one for a message that it has not begun with.
                self.interrupted = self.in_turn;
            }
            Act::Command(WorkerCmd::Cancel) => self.cancelled = true,
            Act::Hook(request, passes) => {
                assert!(self.hooks.remove(&request), "hook {request} was answered before");
                let checked = self.seen && (self.in_turn || self.gone);
                assert!(!passes || checked, "a tool passed unchecked");
            }
            Act::Reply(call, text, answered) => {
                assert!(self.calls.remove(&call).is_some(), "call {call} was answered before");
                if answered {
                    self.replies.push(text);
                }
            }
            Act::Command(
                WorkerCmd::Recycle | WorkerCmd::RemoveWorktree | WorkerCmd::RestoreSnapshot { .. },
            )
            | Act::Report(_)
            | Act::Ask(..) => panic!("an agent has no use for it"),
        }
    }

    fn report(&mut self, event: AgentEvent) {
        let news = self.book.record(AGENT, event, WallTime(0));
        self.see(&news);
    }

    fn ask(&mut self, parts: Vec<QuestionPart>) -> Option<u64> {
        let news = self.book.record(AGENT, AgentEvent::Asked { parts }, WallTime(0));
        self.see(&news);
        news.last().map(|entry| entry.seq)
    }
}

impl World {
    fn line(&mut self, text: String) {
        assert!(self.ready && !self.in_turn && self.lines.is_empty(), "one turn at a time");
        self.turns.push(text.clone());
        self.lines.push_back(text);
    }

    fn new_number(&mut self) -> u64 {
        self.made += 1;
        self.made
    }

    /// The session goes on by itself.
    fn go(&mut self) {
        if self.gone {
        } else if self.cancelled {
            self.exit(None);
        } else if !self.ready {
            self.ready = true;
            self.written.push_back(WorkerEvent::Ready { pid: 1 });
        } else if self.in_turn && !self.shown {
            self.shown = true;
            self.written.push_back(init());
        } else {
            self.in_turn |= self.lines.pop_front().is_some();
        }
    }

    fn exit(&mut self, code: Option<i32>) {
        if !self.gone {
            self.gone = true;
            self.in_turn = false;
            self.written.push_back(WorkerEvent::Exited { code });
        }
    }

    /// Ends the turn, unless a hook or a call holds it.
    fn done(&mut self) {
        let held = !self.hooks.is_empty() || !self.calls.is_empty();
        let ends = if self.interrupted { !self.deaf } else { !held };
        if self.in_turn && self.shown && ends {
            self.in_turn = false;
            self.written.push_back(done(mem::take(&mut self.interrupted), "Done."));
        }
    }

    /// Asks the book, and passes on what it orders. Whether it did.
    fn order(&mut self, asked: &str, with: Value) -> bool {
        let Value::Object(with) = with else { panic!("a request is an object") };
        let offers = [RouteOffer { route: Route::CLAUDE, version: None }];
        let Ok(settled) = self.book.ask(asked, with, &offers, WallTime(0)) else { return false };
        self.see(&settled.news);
        let told = match settled.order {
            Some(Order::Tell(tell)) => Told::Message(tell.input, tell.text),
            Some(Order::Answer(answer)) => Told::Answer(answer.question, answer.answers),
            Some(Order::Interrupt(_)) => Told::Interrupt,
            Some(Order::Start(_) | Order::Stop(_)) | None => return false,
        };
        self.orders.push_back(told);
        true
    }

    /// Reads what the book has new, as the home does.
    fn see(&mut self, news: &[AgentEntry]) {
        for entry in news {
            match entry.event {
                AgentEvent::Asked { .. } => assert!(self.open.insert(entry.seq)),
                AgentEvent::Settled { question, .. } => assert!(self.open.remove(&question)),
                AgentEvent::TurnEnded { .. } => self.ended += 1,
                AgentEvent::Started { .. }
                | AgentEvent::Told { .. }
                | AgentEvent::Said { .. }
                | AgentEvent::ToolUsed { .. }
                | AgentEvent::ToolDone { .. }
                | AgentEvent::Ended { .. }
                | AgentEvent::Other => {}
            }
        }
    }

    fn state(&mut self) -> AgentState {
        let read = to_value(ReadAgent { agent: AGENT, after: u64::MAX, limit: 1 }).unwrap();
        let Value::Object(read) = read else { panic!("a request is an object") };
        let page = self.book.ask(name::READ, read, &[], WallTime(0)).unwrap().answer;
        serde_json::from_value::<AgentPage>(Value::Object(page)).unwrap().agent.state
    }
}

struct Run {
    agent: Agent,
    world: World,
    now: Duration,
}

impl Run {
    fn new(deaf: bool) -> Self {
        let mut world = World { deaf, ..World::default() };
        let task = "the task".to_owned();
        let start = StartAgent {
            agent: AGENT,
            route: Route::CLAUDE,
            label: "fixer".to_owned(),
            folder: String::new(),
            model: None,
            task: task.clone(),
        };
        world.order(name::START, to_value(start).unwrap());
        world.messages.push(task.clone());
        let agent = Agent::begin(spec(), String::new(), job(), task, &mut world);
        Self { agent, world, now: Duration::ZERO }
    }

    fn heard(&mut self, heard: Heard) {
        self.agent.heard(heard, self.now, &mut self.world);
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::Go => self.world.go(),
            Step::Done => self.world.done(),
            Step::Crash => self.world.exit(Some(1)),
            Step::Read => self.read(),
            Step::Hook if self.world.in_turn => {
                let request = self.world.new_number();
                self.world.hooks.insert(request);
                self.heard(Heard::Hook(hook(request, "Write", PathClass::JobFolder)));
            }
            Step::Ask if self.world.in_turn && self.world.shown => {
                let number = self.world.new_number();
                let args = json!({ "question": format!("Question {number}?") });
                self.world.calls.insert(call_id(number.into()), number.to_string());
                self.world.written.push_back(WorkerEvent::ToolUse {
                    tool_use_id: number.to_string(),
                    name: ASK_USER_THERE.to_owned(),
                    input: Untrusted::new(args.clone()),
                });
                self.heard(call(number.into(), ASK_USER, args));
            }
            Step::GiveUp if self.world.in_turn => {
                let Some(id) = self.world.calls.values().next().cloned() else { return };
                let gone = WorkerEvent::ToolResult { tool_use_id: id, ok: false, observed: None };
                self.world.written.push_back(gone);
            }
            Step::Hook | Step::Ask | Step::GiveUp => {}
            Step::Tell => {
                let number = self.world.new_number();
                let input = AgentInputId::from_parts(1, number.into());
                let text = format!("message {number};");
                let tell = TellAgent { agent: AGENT, input, text: text.clone() };
                if self.world.order(name::TELL, to_value(tell).unwrap()) {
                    self.world.messages.push(text);
                }
            }
            Step::Answer => {
                let Some(question) = self.world.open.first().copied() else { return };
                let text = format!("answer {};", self.world.new_number());
                let answers = vec![text.clone()];
                let answer = AnswerAgent { agent: AGENT, question, answers };
                let answer = to_value(answer).unwrap();
                assert!(self.world.order(name::ANSWER, answer), "it was open");
                self.world.answers.push(text);
            }
            Step::Interrupt => {
                self.world.order(name::INTERRUPT, to_value(OneAgent { agent: AGENT }).unwrap());
            }
            Step::Hear => {
                if let Some(told) = self.world.orders.pop_front() {
                    self.agent.told(told, self.now, &mut self.world);
                }
            }
            Step::Wait(seconds) => {
                let until = self.now + Duration::from_secs(seconds.into());
                while let Some(due) = self.agent.due().filter(|due| *due <= until) {
                    self.now = due;
                    self.agent.tick(due, &mut self.world);
                    self.heed();
                    if self.is_over() {
                        return;
                    }
                }
                self.now = until;
            }
            Step::End => self.agent.end(AgentEnd::Stopped, self.now, &mut self.world),
        }
    }

    fn read(&mut self) {
        if let Some(event) = self.world.written.pop_front() {
            self.world.seen |= matches!(event, WorkerEvent::Init { .. });
            self.heard(Heard::Did(event));
        }
    }

    /// Before the next interrupt is due, the session has long begun with the message it is for, or
    /// done what the last one said.
    fn heed(&mut self) {
        if self.agent.turn.is_some_and(|turn| turn.interrupted.is_some()) {
            self.world.go();
            if self.world.interrupted {
                self.world.done();
            }
            while !self.world.written.is_empty() {
                self.read();
            }
        }
    }

    const fn is_over(&self) -> bool {
        self.agent.over().is_some()
    }

    /// The session does all that it has to, and nobody asks or says anything more.
    fn rest(&mut self) {
        let steps = [Step::Hear, Step::Go, Step::Read, Step::Wait(50_000), Step::Done];
        for step in steps.into_iter().cycle().take(2000) {
            let idle = self.agent.turn.is_none() && self.world.orders.is_empty();
            if self.is_over() || (idle && self.agent.ending.is_none() && !self.world.gone) {
                break;
            }
            self.step(step);
            self.check();
        }
    }

    /// What holds between any two steps.
    fn check(&mut self) {
        // One that ends is the host's to record.
        if !self.world.orders.is_empty() || self.agent.ending.is_some() || self.is_over() {
            return;
        }
        let open: BTreeSet<_> = self.agent.open.keys().copied().collect();
        assert_eq!(self.world.open, open, "the home may answer what a call waits for");
        let state = self.world.state();
        assert_eq!(state == AgentState::Idle, self.agent.turn.is_none(), "{state:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    #[test]
    fn whatever_happens_the_home_and_the_session_agree(
        steps in prop::collection::vec(step(), 0..100),
        deaf in prop::bool::weighted(0.1),
    ) {
        let mut run = Run::new(deaf);
        for step in steps {
            run.step(step);
            run.check();
            if run.is_over() {
                break;
            }
        }
        // An answer that came too late comes with the last message.
        run.rest();
        run.step(Step::Tell);
        run.rest();
        let Run { agent, mut world, .. } = run;
        prop_assert!(world.hooks.is_empty(), "hooks without an answer: {:?}", world.hooks);
        prop_assert!(world.calls.is_empty(), "calls without an answer: {:?}", world.calls);
        prop_assert!(world.ended <= world.messages.len(), "no more than one end for each message");
        if agent.over().is_some() {
            return Ok(());
        }
        prop_assert_eq!(world.state(), AgentState::Idle);
        prop_assert_eq!(world.ended, world.messages.len(), "one end for each message");
        prop_assert_eq!(world.turns.len(), world.messages.len(), "one turn for each message");
        for (turn, message) in world.turns.iter().zip(&world.messages) {
            prop_assert!(turn.ends_with(message), "in order: {turn} is the turn of {message}");
        }
        for answer in &world.answers {
            let given = world.turns.iter().chain(&world.replies);
            let given = given.filter(|text| text.contains(answer));
            prop_assert_eq!(given.count(), 1, "{} reaches the model once", answer);
        }
    }
}
