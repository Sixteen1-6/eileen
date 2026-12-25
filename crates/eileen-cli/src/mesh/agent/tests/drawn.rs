//! Draws what an agent's session and its home do, in any order, and checks what must hold in every
//! one. The home is the real book of a node, so this also says that the two agree.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use eileen_contracts::ids::{AgentId, WallTime};
use eileen_contracts::mesh::{
    AgentEntry, AgentPage, AgentState, AnswerAgent, OneAgent, PermitAgent, PermitAnswer, PermitBy,
    ReadAgent, RouteOffer, StartAgent, TellAgent, WantNeed, name,
};
use eileen_mesh::agents::{Agents, Order};
use eileen_mesh::node::MachineId;
use eileen_mesh::permit::digest;
use proptest::prelude::*;
use serde_json::to_value;

use super::permits::{asks_for, permission, shell_use};
use super::*;

/// What the session runs in its shell: a line that needs nobody's yes, a build, one that needs a yes
/// each time, and one that only the bypass mode allows.
const LINES: [&str; 4] = [FREE, BUILD, "frobnicate all", "sudo ls"];
const FREE: &str = "ls";
const BUILD: &str = "cargo test";

#[derive(Debug, Clone, Copy)]
enum Step {
    /// The session goes on: it gets ready, begins a turn, shows its first init, or is gone once it
    /// was cancelled.
    Go,
    /// It uses a tool of its own, one of [`LINES`], or `ask_user`. It asks about each use first.
    Write,
    Run(usize),
    Ask,
    /// Somebody asks for a permission in the name of the last line, but for something else.
    Forge,
    /// It gives up on one of the uses it waits for.
    GiveUp(usize),
    /// It ends its turn.
    Done,
    /// Its turn fails, before its first init perhaps, or since it is signed out.
    Fail,
    SignedOut,
    /// It gives a result that no message began.
    Stray,
    /// It is gone.
    Crash,
    /// The agent reads the next thing its session wrote.
    Read,
    /// The next hook or call arrives, which may overtake what the session wrote before it, or come
    /// long after its turn.
    Arrive,
    /// The home sends a message, an answer to one of its open questions, a yes or a no to one of
    /// the open requests, or an interrupt.
    Tell,
    Answer(usize),
    Permit(usize, bool),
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
        14 => Just(Step::Arrive),
        14 => Just(Step::Hear),
        2 => Just(Step::Write),
        8 => (0_usize..4).prop_map(Step::Run),
        5 => Just(Step::Ask),
        1 => Just(Step::Forge),
        3 => (0_usize..4).prop_map(Step::GiveUp),
        6 => Just(Step::Done),
        2 => Just(Step::Fail),
        6 => Just(Step::Tell),
        5 => (0_usize..4).prop_map(Step::Answer),
        6 => (0_usize..4, prop::bool::weighted(0.7))
            .prop_map(|(which, yes)| Step::Permit(which, yes)),
        4 => Just(Step::Interrupt),
        2 => prop_oneof![1_u32..12, 40_000_u32..50_000].prop_map(Step::Wait),
        1 => prop_oneof![
            4 => Just(Step::Stray),
            1 => Just(Step::SignedOut),
            1 => Just(Step::Crash),
            1 => Just(Step::End),
        ],
    ]
}

const AGENT: AgentId = AgentId::from_parts(1, 9);

fn home() -> MachineId {
    MachineId::from_random([7; 16])
}

/// The agent's session and its home.
#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts about one session")]
struct World {
    /// What the session wrote and the agent has not read.
    written: VecDeque<WorkerEvent>,
    /// What it asked, which goes another way and has not arrived.
    flight: VecDeque<Heard>,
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
    /// It never shows its first init.
    mute: bool,
    /// The uses its turn waits for, and whether each is one of `ask_user`.
    uses: BTreeMap<u64, bool>,
    /// The turn that each use belongs to.
    used_in: BTreeMap<u64, usize>,
    /// The line of each use of the shell.
    ran: BTreeMap<u64, &'static str>,
    /// The calls for a permission that no use of the session's makes.
    forged: BTreeSet<u64>,
    /// The hooks and calls that have no answer yet.
    hooks: BTreeSet<u64>,
    calls: BTreeMap<CallId, u64>,
    /// What the model was given: what began each turn, and the answers to its calls.
    turns: Vec<String>,
    replies: Vec<String>,

    /// The use whose call the agent takes right now, and the uses it read a result of.
    taking: Option<u64>,
    settled: BTreeSet<String>,
    /// The uses for which it asked its home for a permission.
    wanted: BTreeSet<u64>,
    /// Whether it let a build run with a yes.
    built: bool,
    /// The uses whose question or request the agent withdrew since the last check.
    withdrawn: Vec<u64>,
    /// Whether the agent heard an interrupt for the turn under way.
    told_to_stop: bool,

    book: Agents,
    /// The questions the home may answer, and the turns it saw end.
    open: BTreeSet<u64>,
    ended: usize,
    /// The use that each question belongs to, and each answer.
    questions: BTreeMap<u64, u64>,
    answers: BTreeMap<String, u64>,
    /// The requests that the home may answer, each with its use, and the uses it said yes to.
    wants: BTreeMap<u64, (Want, u64)>,
    allowed: BTreeSet<u64>,
    /// Whether it knows the bypass mode.
    knows_mode: bool,
    /// What the home said and the agent has not read.
    orders: VecDeque<Told>,
    messages: Vec<String>,
    /// Whether the agent was told to end from outside.
    stopped: bool,
    /// Whether the session crashed or was signed out.
    broke: bool,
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
            Act::Hook(number, passes) => {
                assert!(self.hooks.remove(&number), "hook {number} was answered before");
                assert!(!passes || (self.seen && self.is_at_work()), "a tool passed unchecked");
                if let Some(line) = self.ran.get(&number).filter(|_| passes) {
                    let may = *line == FREE || (*line == BUILD && self.built);
                    assert!(may, "nobody allowed {line:?}");
                }
                if passes && self.uses.get(&number) == Some(&true) {
                    // Many of them ask in the same words.
                    let args = json!({ "question": format!("Shall I do {}?", number % 2) });
                    self.calls.insert(call_id(number), number);
                    self.flight.push_back(call(number, ASK_USER, args));
                } else {
                    self.result(number, passes);
                }
            }
            Act::Asks(number) => {
                assert!(self.hooks.remove(&number), "hook {number} was answered before");
                assert!(self.seen && self.is_at_work(), "nobody would hear the answer");
                let line = self.ran[&number];
                assert!(line != FREE && (line != BUILD || !self.built), "{line:?} needs no yes");
                // It asks for nothing that it gave up on meanwhile.
                if self.uses.contains_key(&number) {
                    let asks = asks_for(number, "Bash", &json!({ "command": line }));
                    self.calls.insert(call_id(number), number);
                    self.flight.push_back(call(number, APPROVE, asks));
                }
            }
            Act::Reply(call, text, answered) if self.is_for_a_permission(call) => {
                assert!(answered, "an error is a broken tool to the CLI and no denial");
                let number = self.calls.remove(&call).expect("it was looked up");
                let allowed = permission(&text);
                match &allowed {
                    Ok(input) => {
                        assert!(self.allowed.contains(&number), "nobody said yes to use {number}");
                        let line = self.ran[&number];
                        assert_eq!(*input, json!({ "command": line }), "that was not shown");
                        self.built |= line == BUILD;
                    }
                    Err(why) if why.starts_with("This was withdrawn") => {
                        self.withdrawn.push(number);
                    }
                    Err(_) => {}
                }
                self.result(number, allowed.is_ok());
            }
            Act::Reply(call, text, answered) => {
                let number = self.calls.remove(&call).expect("a call was answered before");
                if text == WITHDRAWN {
                    self.withdrawn.push(number);
                }
                if answered {
                    assert_eq!(self.answers.get(&text), Some(&number), "whose answer is it?");
                    self.replies.push(text);
                }
                self.result(number, answered);
            }
            Act::Command(
                WorkerCmd::Recycle | WorkerCmd::RemoveWorktree | WorkerCmd::RestoreSnapshot { .. },
            )
            | Act::Report(_)
            | Act::Ask(..)
            | Act::Want(..) => panic!("an agent has no use for it"),
        }
    }

    fn report(&mut self, event: AgentEvent) {
        let news = self.book.record(AGENT, event, WallTime(0));
        self.see(&news);
    }

    fn ask(&mut self, parts: Vec<QuestionPart>) -> Option<u64> {
        let number = self.taking.expect("only a call asks");
        assert!(self.is_at_work(), "nobody waits for this answer");
        assert_eq!(self.used_in[&number], self.turns.len(), "this call is an earlier turn's");
        let news = self.book.record(AGENT, AgentEvent::Asked { parts }, WallTime(0));
        self.see(&news);
        let question = news.last()?.seq;
        self.questions.insert(question, number);
        Some(question)
    }

    fn want(&mut self, want: Want) -> Result<u64, CannotAsk> {
        let number = self.taking.expect("only a call asks");
        assert!(!self.forged.contains(&number), "the rule judged something else");
        assert!(self.is_at_work(), "nobody waits for this answer");
        assert_eq!(self.used_in[&number], self.turns.len(), "this call is an earlier turn's");
        assert!(self.wanted.insert(number), "a use asks once");
        assert_eq!(want.shows[0].text.get(), self.ran[&number], "what is shown is what may run");
        if want.needs.contains(&WantNeed::Bypass) && !self.knows_mode {
            return Err(CannotAsk::NoBypass);
        }
        let news = self.book.record(AGENT, AgentEvent::Wants(want), WallTime(0));
        self.see(&news);
        news.last().map(|entry| entry.seq).ok_or(CannotAsk::TooMany)
    }
}

impl World {
    /// Whether the agent has a turn under way that it was not told to end.
    fn is_at_work(&self) -> bool {
        self.ended < self.turns.len() && !self.told_to_stop
    }

    /// Whether the session still waits for what the agent says about use `number`, as far as the
    /// agent can know.
    fn waits_for(&self, number: u64) -> bool {
        self.is_at_work()
            && self.used_in[&number] == self.turns.len()
            && !self.settled.contains(&used(number))
    }

    /// Whether the agent has something to read of it, its first init or how its turn failed.
    fn has_more(&self) -> bool {
        let begins = self.in_turn || !self.lines.is_empty();
        !self.written.is_empty() || (begins && !self.shown && !self.mute && !self.gone)
    }

    fn line(&mut self, text: String) {
        assert!(self.ready && !self.in_turn && self.lines.is_empty(), "one turn at a time");
        self.turns.push(text.clone());
        self.lines.push_back(text);
    }

    /// Whether this is one that the CLI makes with `approve`, or whoever plays it.
    fn is_for_a_permission(&self, call: CallId) -> bool {
        let number = self.calls.get(&call).expect("a call was answered before");
        self.ran.contains_key(number) || self.forged.contains(number)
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
        } else if self.in_turn && !self.shown && !self.mute {
            self.shown = true;
            self.written.push_back(init());
        } else {
            self.in_turn |= self.lines.pop_front().is_some();
        }
    }

    fn exit(&mut self, code: Option<i32>) {
        if !self.gone {
            self.gone = true;
            self.leave_turn();
            self.written.push_back(WorkerEvent::Exited { code });
        }
    }

    fn leave_turn(&mut self) {
        self.in_turn = false;
        self.interrupted = false;
        self.uses.clear();
    }

    /// It asks about a use of a tool in its turn: `line` in its shell, or `tool`.
    fn uses(&mut self, tool: &str, line: Option<&'static str>) {
        if self.in_turn && self.shown {
            let number = self.new_number();
            let asks = tool == ASK_USER_THERE;
            self.uses.insert(number, asks);
            self.used_in.insert(number, self.turns.len());
            self.hooks.insert(number);
            self.written.push_back(WorkerEvent::ToolUse {
                tool_use_id: used(number),
                name: tool.to_owned(),
                input: Untrusted::new(json!({})),
            });
            let hook = if let Some(line) = line {
                self.ran.insert(number, line);
                shell_use(number, json!({ "command": line }))
            } else {
                hook(number, tool, PathClass::JobFolder)
            };
            self.flight.push_back(Heard::Hook(hook));
        }
    }

    /// A call for a permission arrives that fits no use: the last one's with another line.
    fn forge(&mut self) {
        let of = self.ran.keys().next_back().copied().unwrap_or_default();
        let number = self.new_number();
        self.forged.insert(number);
        self.calls.insert(call_id(number), number);
        let asks = asks_for(of, "Bash", &json!({ "command": "frobnicate it" }));
        self.flight.push_back(call(number, APPROVE, asks));
    }

    /// A use is over, if its turn still waits for it.
    fn result(&mut self, number: u64, ok: bool) {
        if self.uses.remove(&number).is_some() {
            let tool_use_id = used(number);
            self.written.push_back(WorkerEvent::ToolResult { tool_use_id, ok, observed: None });
        }
    }

    /// Ends the turn, unless one of its uses holds it.
    fn done(&mut self) {
        let ends = if self.interrupted { !self.deaf } else { self.uses.is_empty() };
        if self.in_turn && self.shown && ends {
            let interrupted = self.interrupted;
            self.leave_turn();
            self.written.push_back(done(interrupted, "Done."));
        }
    }

    /// Ends the turn with an error, whatever holds it.
    fn fail(&mut self, signed_out: bool) {
        if self.in_turn {
            self.leave_turn();
            if signed_out {
                self.broke = true;
                self.written.push_back(WorkerEvent::AuthFailed { message: words("Sign in.") });
            }
            self.written.push_back(done(true, "It broke."));
        }
    }

    /// Asks the book, and passes on what it orders. Whether it did.
    fn order(&mut self, asked: &str, with: Value) -> bool {
        let Value::Object(with) = with else { panic!("a request is an object") };
        let offers = [RouteOffer { route: Route::CLAUDE, version: None }];
        let settled = self.book.ask(Some(&home()), asked, with, &offers, WallTime(0));
        let Ok(settled) = settled else { return false };
        self.see(&settled.news);
        let told = match settled.order {
            Some(Order::Tell(tell)) => Told::Message(tell.input, tell.text),
            Some(Order::Answer(answer)) => Told::Answer(answer.question, answer.answers),
            Some(Order::Interrupt(_)) => Told::Interrupt,
            Some(Order::Permit(PermitAgent { request, answer, by, words, .. })) => {
                Told::Permit { request, allowed: answer == PermitAnswer::Allow, by, words }
            }
            Some(Order::Start(_) | Order::Stop(_)) | None => return false,
        };
        self.orders.push_back(told);
        true
    }

    /// Reads what the book has new, as the home does.
    fn see(&mut self, news: &[AgentEntry]) {
        for entry in news {
            match &entry.event {
                AgentEvent::Asked { .. } => assert!(self.open.insert(entry.seq)),
                AgentEvent::Settled { question, .. } => assert!(self.open.remove(question)),
                AgentEvent::Wants(want) => {
                    let number = self.taking.expect("only a call asks");
                    self.wants.insert(entry.seq, (want.clone(), number));
                }
                AgentEvent::Permitted { request, .. } => {
                    assert!(self.wants.remove(request).is_some());
                }
                AgentEvent::TurnEnded { .. } => {
                    self.ended += 1;
                    self.told_to_stop = false;
                }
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
        let page = self.book.ask(None, name::READ, read, &[], WallTime(0)).unwrap().answer;
        serde_json::from_value::<AgentPage>(Value::Object(page)).unwrap().agent.state
    }
}

struct Run {
    agent: Agent,
    world: World,
    now: Duration,
}

impl Run {
    fn new(deaf: bool, mute: bool, knows_mode: bool) -> Self {
        let mut world = World { deaf, mute, knows_mode, ..World::default() };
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
            Step::Write => self.world.uses("Write", None),
            Step::Run(which) => self.world.uses("Bash", LINES.get(which).copied()),
            Step::Ask => self.world.uses(ASK_USER_THERE, None),
            Step::Forge => self.world.forge(),
            Step::GiveUp(which) => {
                let number = self.world.uses.keys().cycle().nth(which).copied();
                if let Some(number) = number {
                    self.world.result(number, false);
                }
            }
            Step::Done => self.world.done(),
            Step::Fail => self.world.fail(false),
            Step::SignedOut => self.world.fail(true),
            Step::Stray => self.stray(),
            Step::Crash => {
                self.world.broke = true;
                self.world.exit(Some(1));
            }
            Step::Read => self.read(),
            Step::Arrive => self.arrive(),
            Step::Tell => {
                let number = self.world.new_number();
                let input = AgentInputId::from_parts(1, number.into());
                let text = format!("message {number};");
                let tell = TellAgent { agent: AGENT, input, text: text.clone() };
                if self.world.order(name::TELL, to_value(tell).unwrap()) {
                    self.world.messages.push(text);
                }
            }
            Step::Answer(which) => {
                let Some(question) = self.world.open.iter().cycle().nth(which).copied() else {
                    return;
                };
                let text = format!("answer {};", self.world.new_number());
                let answers = vec![text.clone()];
                let answer = AnswerAgent { agent: AGENT, question, answers };
                let answer = to_value(answer).unwrap();
                assert!(self.world.order(name::ANSWER, answer), "it was open");
                self.world.answers.insert(text, self.world.questions[&question]);
            }
            Step::Permit(which, yes) => self.permit(which, yes),
            Step::Interrupt => {
                self.world.order(name::INTERRUPT, to_value(OneAgent { agent: AGENT }).unwrap());
            }
            Step::Hear => {
                if let Some(told) = self.world.orders.pop_front() {
                    let stops = matches!(told, Told::Interrupt) && self.agent.turn.is_some();
                    self.world.told_to_stop |= stops;
                    self.agent.told(told, self.now, &mut self.world);
                }
            }
            Step::Wait(seconds) => self.wait(Duration::from_secs(seconds.into())),
            Step::End => {
                self.world.stopped = true;
                self.agent.end(AgentEnd::Stopped, self.now, &mut self.world);
            }
        }
    }

    /// The home answers one of the open requests.
    fn permit(&mut self, which: usize, yes: bool) {
        let Some((request, (want, number))) = self.world.wants.iter().cycle().nth(which) else {
            return;
        };
        let (number, needs_mode) = (*number, want.needs.contains(&WantNeed::Bypass));
        let permit = PermitAgent {
            agent: AGENT,
            request: *request,
            shown: digest(want).unwrap(),
            answer: if yes { PermitAnswer::Allow } else { PermitAnswer::Deny },
            by: if needs_mode { PermitBy::Bypass } else { PermitBy::Person },
            words: None,
        };
        assert!(self.world.order(name::PERMIT, to_value(permit).unwrap()), "it was open");
        if yes {
            self.world.allowed.insert(number);
        }
    }

    fn read(&mut self) {
        if let Some(event) = self.world.written.pop_front() {
            self.world.seen |= matches!(event, WorkerEvent::Init { .. });
            if let WorkerEvent::ToolResult { tool_use_id, .. } = &event {
                self.world.settled.insert(tool_use_id.clone());
            }
            self.heard(Heard::Did(event));
        }
    }

    fn arrive(&mut self) {
        if let Some(heard) = self.world.flight.pop_front() {
            if let Heard::Call(id, _) = &heard {
                self.world.taking = self.world.calls.get(id).copied();
            }
            self.heard(heard);
            if let Some(number) = self.world.taking.take()
                && self.world.ran.contains_key(&number)
            {
                let asked = self.world.wanted.contains(&number) || self.agent.ending.is_some();
                assert!(asked || !self.world.waits_for(number), "nobody asked for use {number}");
            }
        }
    }

    /// The agent reads it while it is idle. In a turn it could not tell it from the turn's own.
    fn stray(&mut self) {
        let world = &self.world;
        let at_rest = world.lines.is_empty() && world.written.is_empty() && !world.in_turn;
        if at_rest && world.shown && !world.gone {
            self.heard(Heard::Did(done(false, "Nobody asked for this.")));
        }
    }

    fn wait(&mut self, time: Duration) {
        let until = self.now + time;
        while let Some(due) = self.agent.due().filter(|due| *due <= until) {
            if self.agent.init_by() == Some(due) && self.world.has_more() {
                // The agent would have read that long before.
                self.world.go();
                self.read();
                continue;
            }
            self.now = due;
            self.agent.tick(due, &mut self.world);
            self.heed();
            if self.is_over() {
                return;
            }
        }
        self.now = until;
    }

    /// Before the next interrupt is due, the session has long begun with the message it is for, or
    /// done what the last one said.
    fn heed(&mut self) {
        if self.agent.interrupted().is_some() {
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
        let steps =
            [Step::Hear, Step::Go, Step::Arrive, Step::Read, Step::Wait(50_000), Step::Done];
        for step in steps.into_iter().cycle().take(3000) {
            let idle = self.agent.turn.is_none() && self.world.orders.is_empty();
            let rests = self.is_over() || (idle && self.agent.ending.is_none() && !self.world.gone);
            if rests && self.world.flight.is_empty() {
                break;
            }
            self.step(step);
            self.check();
        }
    }

    /// What holds between any two steps.
    fn check(&mut self) {
        let withdrawn = mem::take(&mut self.world.withdrawn);
        // One that ends is the host's to record.
        if self.agent.ending.is_some() || self.is_over() {
            return;
        }
        for number in withdrawn {
            let waits = self.world.waits_for(number);
            assert!(!waits, "the session still waits for the answer to use {number}");
        }
        if !self.world.orders.is_empty() {
            return;
        }
        let open: BTreeSet<_> = self.agent.open.keys().copied().collect();
        assert_eq!(self.world.open, open, "the home may answer what a call waits for");
        let left =
            open.iter().find(|open| self.world.settled.contains(&used(self.world.questions[open])));
        assert_eq!(left, None, "the session waits for this answer no more");
        let wants: Vec<_> = self.world.wants.keys().collect();
        let open: Vec<_> = self.agent.permits.open.keys().collect();
        assert_eq!(wants, open, "the home may answer what a call waits for");
        let left = self.world.wants.values().find(|(_, number)| !self.world.waits_for(*number));
        assert_eq!(left, None, "the session waits for this permission no more");
        let state = self.world.state();
        assert_eq!(state == AgentState::Idle, self.agent.turn.is_none(), "{state:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    #[test]
    fn whatever_happens_the_home_and_the_session_agree(
        steps in prop::collection::vec(step(), 0..120),
        begun in prop::bool::weighted(0.8),
        deaf in prop::bool::weighted(0.1),
        mute in prop::bool::weighted(0.05),
        knows_mode in prop::bool::ANY,
    ) {
        let mut run = Run::new(deaf, mute, knows_mode);
        if begun {
            // It is at work on its task, so that more of the steps are about what comes then.
            for step in [Step::Go, Step::Read, Step::Go, Step::Go, Step::Read] {
                run.step(step);
            }
        }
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
            let why = world.stopped || world.broke || world.deaf || world.mute;
            prop_assert!(why, "it is gone for no reason");
            let ends = world.stopped || world.ended >= world.turns.len();
            prop_assert!(ends, "the message it was gone in has no end");
            return Ok(());
        }
        prop_assert_eq!(world.state(), AgentState::Idle);
        prop_assert_eq!(world.ended, world.messages.len(), "one end for each message");
        prop_assert_eq!(world.turns.len(), world.messages.len(), "one turn for each message");
        for (turn, message) in world.turns.iter().zip(&world.messages) {
            prop_assert!(turn.ends_with(message), "in order: {turn} is the turn of {message}");
        }
        for answer in world.answers.keys() {
            let given = world.turns.iter().chain(&world.replies);
            let given = given.filter(|text| text.contains(answer));
            prop_assert_eq!(given.count(), 1, "{} reaches the model once", answer);
        }
    }
}
