//! Draws what an agent's session and its home do, in any order, and checks what must hold in every
//! one. The home is the real book of a node, so this also says that the two agree.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use eileen_contracts::ids::{AgentId, WallTime};
use eileen_contracts::mesh::{
    AgentEntry, AgentPage, AgentState, AnswerAgent, InterruptAgent, PermitAgent, PermitAnswer,
    PermitBy, PermitEnd, ReadAgent, RouteOffer, StartAgent, TellAgent, WantCovers, WantNeed, name,
};
use eileen_mesh::agents::{Agents, Order};
use eileen_mesh::node::{BAD_REQUEST, MachineId};
use eileen_mesh::permit::digest;
use proptest::prelude::*;
use serde_json::to_value;

use self::run::Run;
use super::permits::{asks_for, permission, shell_use};
use super::*;

mod run;

/// What the session runs in its shell: a line that needs nobody's yes, a build, one that needs a yes
/// each time, and one that only the bypass mode allows.
const LINES: [&str; 4] = [FREE, BUILD, "frobnicate all", "sudo ls"];
const FREE: &str = "ls";
const BUILD: &str = "cargo test";
/// Reads the settings of the programs that builds use. That needs nobody's yes, but may be private.
const LOOK: &str = "Read";

#[derive(Debug, Clone, Copy)]
enum Step {
    /// The session goes on: it gets ready, begins a turn, shows its first init, or is gone once it
    /// was cancelled.
    Go,
    /// It uses a tool of its own, one of [`LINES`], or `ask_user`. It asks about each use first.
    Write,
    Run(usize),
    Ask,
    Look,
    /// A tool runs without that. The CLI on this computer asks no hook.
    Unasked,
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
    /// The home sends a message, an answer to one of its open questions, or an interrupt. To one of
    /// the open requests the person says this, or the bypass mode does.
    Tell,
    Answer(usize),
    Permit(usize, PermitAnswer, PermitBy),
    Interrupt,
    /// The agent reads the next thing its home said.
    Hear,
    /// Time passes, in seconds.
    Wait(u32),
    /// The home turns the bypass mode on, or off again.
    Mode,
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
        2 => Just(Step::Look),
        1 => Just(Step::Forge),
        3 => (0_usize..4).prop_map(Step::GiveUp),
        6 => Just(Step::Done),
        2 => Just(Step::Fail),
        6 => Just(Step::Tell),
        5 => (0_usize..4).prop_map(Step::Answer),
        6 => permit(),
        4 => Just(Step::Interrupt),
        3 => Just(Step::Mode),
        2 => prop_oneof![1_u32..12, 40_000_u32..50_000].prop_map(Step::Wait),
        1 => prop_oneof![
            4 => Just(Step::Stray),
            1 => Just(Step::Unasked),
            1 => Just(Step::SignedOut),
            1 => Just(Step::Crash),
            1 => Just(Step::End),
        ],
    ]
}

fn permit() -> impl Strategy<Value = Step> {
    let answer = prop_oneof![
        3 => Just(PermitAnswer::Deny),
        3 => Just(PermitAnswer::AllowOnce),
        4 => Just(PermitAnswer::AllowSame),
    ];
    let by = prop_oneof![3 => Just(PermitBy::Person), 1 => Just(PermitBy::Bypass)];
    (0_usize..4, answer, by).prop_map(|(which, answer, by)| Step::Permit(which, answer, by))
}

/// The input of the use `number` that runs `line`. The agent says something else of it each time.
fn input(number: u64, line: &str) -> Value {
    json!({ "command": line, "description": says(number) })
}

fn says(number: u64) -> String {
    format!("Step {number}")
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
    /// Its CLI may read a shell line in its own way.
    old: bool,
    /// Its CLI is in its own bypass, and whether it still asks about each line there by itself.
    in_bypass: bool,
    strict: bool,
    /// How often its model was told of the bypass mode, what it was told beside each use, and what
    /// it read last: the number of that, and whether the mode is on.
    told: usize,
    beside: BTreeMap<u64, (usize, bool)>,
    knows: (usize, bool),
    /// The uses its turn waits for, and whether each is one of `ask_user`.
    uses: BTreeMap<u64, bool>,
    /// The turn that each use belongs to.
    used_in: BTreeMap<u64, usize>,
    /// The line of each use of the shell, those that read what may be private, and the vendor's ids
    /// of those that ran unasked.
    ran: BTreeMap<u64, &'static str>,
    looks: BTreeSet<u64>,
    unasked: BTreeSet<String>,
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
    /// Whether it heard that a build may run again.
    built: bool,
    /// Whether it may have read something private, now and when it judged each use.
    has_read: bool,
    judged: BTreeMap<u64, bool>,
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
    /// The requests that the home may answer, each with its use, how the one of each use ended, the
    /// uses it said yes to, and those of them that may run again.
    wants: BTreeMap<u64, (Want, u64)>,
    ends: BTreeMap<u64, PermitEnd>,
    allowed: BTreeSet<u64>,
    lasting: BTreeSet<u64>,
    /// Whether it knows the bypass mode, whether that is on, and whether the agent has heard so.
    knows_mode: bool,
    mode: bool,
    heard_mode: bool,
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
        if let Effect::Hook(_, HookReply::PreToolUse { request, decision }) = &effect {
            self.hears_beside(*request, decision);
        }
        match read(effect) {
            Act::Command(WorkerCmd::Start(spec)) => self.in_bypass = spec.bypass,
            Act::Command(WorkerCmd::SetBypass { on }) => {
                assert_ne!(self.in_bypass, on, "it is told of a change");
                self.in_bypass = on;
                self.written.push_back(WorkerEvent::Bypass { on });
            }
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
                    assert!(self.is_free(line), "nobody allowed {line:?}");
                }
                if passes && self.looks.contains(&number) {
                    self.reads();
                }
                if passes && self.uses.get(&number) == Some(&true) {
                    // Many of them ask in the same words.
                    let args = json!({ "question": format!("Shall I do {}?", number % 2) });
                    self.calls.insert(call_id(number), number);
                    self.flight.push_back(call(number, ASK_USER, args));
                } else if passes && self.asks_by_itself(number) {
                    self.asks_about(number);
                } else {
                    self.result(number, passes);
                }
            }
            Act::Asks(number) => {
                assert!(self.hooks.remove(&number), "hook {number} was answered before");
                assert!(self.seen && self.is_at_work(), "nobody would hear the answer");
                let line = self.ran[&number];
                assert!(!self.is_free(line), "{line:?} needs no yes");
                // It asks for nothing that it gave up on meanwhile.
                if self.uses.contains_key(&number) {
                    self.asks_about(number);
                }
            }
            Act::Reply(call, text, answered) if self.is_for_a_permission(call) => {
                assert!(answered, "an error is a broken tool to the CLI and no denial");
                let number = self.calls.remove(&call).expect("it was looked up");
                let allowed = permission(&text);
                self.hears_of(number, &allowed);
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
            | Act::Want(..)
            | Act::GivesUp(..) => panic!("an agent has no use for it"),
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
        let shown: Vec<_> = want.shows.iter().map(|part| part.text.get().as_str()).collect();
        assert_eq!(shown, [self.ran[&number], &says(number)], "what is shown is what may run");
        let says = |rule| want.why.iter().any(|why| why.rule.get() == rule);
        let has_read = self.judged[&number] && !says("cli_asks");
        assert_eq!(says("has_read"), has_read, "whoever says yes has to know what it read");
        if want.needs.contains(&WantNeed::Bypass) && !self.knows_mode {
            return Err(CannotAsk::NoBypass);
        }
        let news = self.book.record(AGENT, AgentEvent::Wants(want), WallTime(0));
        self.see(&news);
        news.last().map(|entry| entry.seq).ok_or(CannotAsk::TooMany)
    }

    fn give_up(&mut self, request: u64, how: PermitEnd) -> bool {
        assert!([PermitEnd::Expired, PermitEnd::Withdrawn].contains(&how), "{how:?} is the home's");
        let news = self.book.record(AGENT, AgentEvent::Permitted { request, how }, WallTime(0));
        self.see(&news);
        !news.is_empty()
    }

    fn covered(&mut self) -> Covered {
        self.heard_mode = self.mode;
        if self.mode { Covered::UntilOff } else { Covered::No }
    }
}

impl World {
    /// Whether the agent has a turn under way that it was not told to end.
    fn is_at_work(&self) -> bool {
        self.ended < self.turns.len() && !self.told_to_stop
    }

    /// Whether `line` runs without a question.
    fn is_free(&self, line: &str) -> bool {
        (line == FREE && !self.old) || (line == BUILD && self.built)
    }

    /// A call runs that may read something private. Whoever allowed the build did not know of it.
    fn reads(&mut self) {
        self.built &= mem::replace(&mut self.has_read, true);
    }

    /// The CLI hears whether use `number` may run, and with which input.
    fn hears_of(&mut self, number: u64, allowed: &Result<Value, String>) {
        match allowed {
            Ok(runs) => {
                assert!(self.allowed.contains(&number), "nobody said yes to use {number}");
                assert_eq!(*runs, input(number, self.ran[&number]), "that was not shown");
                // One that Eileen does not know may read anything, and so may each that an old CLI
                // reads in its own way.
                if self.old || ![FREE, BUILD].contains(&self.ran[&number]) {
                    self.reads();
                }
                let knew = self.judged[&number] == self.has_read;
                self.built |= knew && self.lasting.contains(&number);
            }
            Err(why) if why.starts_with("This was withdrawn") => {
                self.withdrawn.push(number);
            }
            Err(why) => {
                // Its home does not hear of this one.
                if why.starts_with("Too many") {
                    self.wanted.insert(number);
                }
                // What the agent hears is what the home has of it.
                let end = self.ends.get(&number);
                assert_ne!(end, Some(&PermitEnd::Allowed), "somebody said yes: {why}");
                let late = ["The person did not answer in time", "The bypass mode allows"]
                    .iter()
                    .any(|words| why.starts_with(words));
                assert!(!late || end == Some(&PermitEnd::Expired), "{end:?}: {why}");
            }
        }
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

    /// What these `words` for the model say of the bypass mode, if anything.
    fn news(&mut self, words: &str) -> Option<(usize, bool)> {
        let on = words.contains("has turned on the bypass mode");
        let over = words.contains("the bypass mode is over");
        assert!(!(on && over), "{words}");
        self.told += usize::from(on || over);
        (on || over).then_some((self.told, on))
    }

    /// What the model is to read beside its use `number` of a tool.
    fn hears_beside(&mut self, number: u64, decision: &HookDecision) {
        let (HookDecision::Tell { words }
        | HookDecision::Ask { words: Some(words), .. }
        | HookDecision::Deny { reason: words }) = decision
        else {
            return;
        };
        let Some(news) = self.news(words) else { return };
        if self.uses.contains_key(&number) {
            self.beside.insert(number, news);
        } else {
            // The session gave up on this one meanwhile, which the agent cannot know.
            self.knows = news;
        }
    }

    fn line(&mut self, text: String) {
        assert!(self.ready && !self.in_turn && self.lines.is_empty(), "one turn at a time");
        self.knows = self.news(&text).unwrap_or(self.knows);
        assert_eq!(self.knows.1, self.heard_mode, "its model knows what holds");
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
        self.beside.clear();
    }

    /// It asks about a use of a tool in its turn: `line` in its shell, or `tool`.
    fn uses(&mut self, tool: &str, line: Option<&'static str>) {
        if self.in_turn && self.shown {
            let number = self.new_number();
            let asks = tool == ASK_USER_THERE;
            self.uses.insert(number, asks);
            self.used_in.insert(number, self.turns.len());
            self.hooks.insert(number);
            self.written.push_back(tool_use(number, tool, json!({})));
            let hook = if let Some(line) = line {
                self.ran.insert(number, line);
                shell_use(number, input(number, line))
            } else if tool == LOOK {
                self.looks.insert(number);
                hook(number, tool, PathClass::Toolchain)
            } else {
                hook(number, tool, PathClass::JobFolder)
            };
            self.flight.push_back(Heard::Hook(hook));
        }
    }

    /// Whether the CLI asks for a permission for its use `number` that Eileen lets run.
    fn asks_by_itself(&self, number: u64) -> bool {
        self.in_bypass
            && self.strict
            && self.ran.contains_key(&number)
            && self.uses.contains_key(&number)
    }

    /// The CLI asks for a permission for its use `number`, a line in its shell.
    fn asks_about(&mut self, number: u64) {
        let asks = asks_for(number, "Bash", &input(number, self.ran[&number]));
        self.calls.insert(call_id(number), number);
        self.flight.push_back(call(number, APPROVE, asks));
    }

    /// A tool runs in its turn, and nobody asked about it.
    fn runs_unasked(&mut self) {
        if self.in_turn && self.shown {
            let number = self.new_number();
            self.used_in.insert(number, self.turns.len());
            self.unasked.insert(used(number));
            self.written.extend([tool_use(number, "Bash", json!({})), result(number, true)]);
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
            // In a turn that was interrupted, the model may never read it.
            let news = self.beside.remove(&number).filter(|_| !self.interrupted);
            self.knows = self.knows.max(news.unwrap_or_default());
            self.written.push_back(result(number, ok));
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
        let settled = match self.book.ask(Some(&home()), asked, with, &offers, WallTime(0)) {
            Ok(settled) => settled,
            Err(refusal) => {
                assert_ne!(refusal.code, BAD_REQUEST, "no home asks that of {asked}: {refusal}");
                return false;
            }
        };
        self.see(&settled.news);
        let told = match settled.order {
            Some(Order::Tell(tell)) => Told::Message(tell.input, tell.text),
            Some(Order::Answer(answer)) => Told::Answer(answer.question, answer.answers),
            Some(Order::Interrupt(_)) => Told::Interrupt,
            Some(Order::Permit(PermitAgent { request, answer, by, words, .. })) => {
                let allowed = match answer {
                    PermitAnswer::AllowOnce => Some(WantCovers::ThisCall),
                    PermitAnswer::AllowSame => Some(WantCovers::SameCall),
                    PermitAnswer::Deny | PermitAnswer::Other => None,
                };
                Told::Permit { request, allowed, by, words }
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
                AgentEvent::Permitted { request, how } => {
                    let (_, number) = self.wants.remove(request).expect("it was open");
                    self.ends.insert(number, *how);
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

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    #[test]
    fn whatever_happens_the_home_and_the_session_agree(
        steps in prop::collection::vec(step(), 0..120),
        begun in prop::bool::weighted(0.8),
        deaf in prop::bool::weighted(0.1),
        mute in prop::bool::weighted(0.05),
        (knows_mode, mode, strict) in (prop::bool::ANY, prop::bool::ANY, prop::bool::ANY),
        old in prop::bool::weighted(0.2),
    ) {
        let mode = mode && knows_mode;
        let world = World { deaf, mute, old, strict, knows_mode, mode, ..World::default() };
        let mut run = Run::new(world);
        let under = run.world.in_bypass;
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
            let unasked = !world.unasked.is_empty();
            let why = world.stopped || world.broke || world.deaf || world.mute || unasked;
            prop_assert!(why, "it is gone for no reason");
            let ends = world.stopped || world.ended >= world.turns.len();
            prop_assert!(ends, "the message it was gone in has no end");
            return Ok(());
        }
        prop_assert_eq!(world.state(), AgentState::Idle);
        prop_assert_eq!(world.knows.1, world.mode, "the model knows whether the mode is on");
        prop_assert_eq!(world.in_bypass, world.mode && under, "and so does the CLI");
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
