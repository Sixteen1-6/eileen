//! One agent that works for another computer (BUILD.md section 6.13, stage S2), as a state machine
//! without IO. What its session, its home and the clock do goes in, and what follows goes out
//! through [`Out`]. Time is a [`Duration`] since its start, never read here (rule 9).
//!
//! - **Each message has a turn of its own**, in order, the first task too, and exactly one
//!   [`AgentEvent::TurnEnded`], unless the agent ends first. The home counts them to know when the
//!   agent is idle. The CLI gives no such promise: what it is given during a turn can join that
//!   turn, with one result for both. So a message goes to the session only once the turn before it
//!   is over. Its one result ends it, failed or not, and one with no turn under way is nobody's. A
//!   result does not say whose it is. The harness lets nobody but Eileen begin a turn, so one that
//!   comes during a message's turn counts as that message's. One message too many is not read, and
//!   has a failed end at once.
//! - **An interrupted turn ends.** The CLI passes over an interrupt for a message that it had not
//!   begun with, so another comes while the turn goes on ([`AGAIN_AFTER`]). After a few of them
//!   the agent is ended, since a result that came later would be taken for the next message's.
//! - **Nothing passes unchecked.** A session that does not show its first init in time is ended
//!   ([`INIT_WITHIN`]). What it asks before that waits for it, at most [`HOLD`]. After that a tool
//!   runs only in a turn that goes on, and only by the one rule for the calls of all workers,
//!   [`eileen_core::tiers`]. What that lets nobody but a person allow waits while the agent's home
//!   asks them (`agent/permits.rs`). `ask_user` touches nothing and needs no yes. An agent whose
//!   tool ran all the same is ended at once (`agent/uses.rs`).
//! - **The bypass mode holds from its first moment.** A session that starts under it is in the CLI's
//!   own bypass for as long as the mode covers the agent, and the model hears when it begins and when
//!   it is over (`agent/permits/mode.rs`). Every yes still comes from the home.
//! - **A question is open only while a call waits for it.** It belongs to one use of `ask_user`, by
//!   the vendor's id for that use, and only the turn that let the use through can open it. So a
//!   call that an earlier turn left behind opens nothing. The use's result, the question's time,
//!   the turn's end and an interrupt close it for the home too. An answer that crosses with that
//!   reaches the model with the next message.
//! - **Every hook and every call gets one answer**, whatever becomes of the agent.
//!
//! # Prior art
//!
//! Paseo (bc15df2) keeps an agent's questions until they are answered or the turn ends, as here,
//! but gives the CLI a message at once and then has to tell stale results from new ones. Codex
//! (1c48bf80c5) drops a late answer, and vibe-kanban (09576b3e65) reads nothing while it asks.

mod permits;
#[cfg(test)]
mod tests;
mod uses;

use std::collections::{BTreeMap, VecDeque};
use std::mem;
use std::time::Duration;

use eileen_contracts::core_io::{Caller, Content, Effect, ToolCallRequest, ToolResult};
use eileen_contracts::harness::{
    HookDecision, HookReply, HookRequest, JobBinding, SessionSpec, WorkerCmd, WorkerEvent,
};
use eileen_contracts::ids::{CallId, JobId, Untrusted, WorkerSessionId};
use eileen_contracts::jobs::{JobKind, Route};
use eileen_contracts::mesh::{AgentEnd, AgentEvent, PermitEnd, QuestionPart, Want};
use eileen_core::worker_policy::{permission_answer, refusal};
use eileen_mesh::host::{CannotAsk, Covered, Told};
use eileen_stdx::num::millis_u32;
use serde_json::Value;

pub(super) use self::permits::{ANSWER_WITHIN_S, LEAVES_LINES};
use self::permits::{Answer, Judged, Permits};
use self::uses::{Unasked, Uses};
use super::question::Question;

/// The one tool of Eileen's that an agent has.
pub const ASK_USER: &str = "ask_user";
/// What the session calls it.
const ASK_USER_THERE: &str = "mcp__eileen__ask_user";
/// The tool with which the CLI itself asks for a permission. No model is told of it, and a CLI that
/// finds it missing ends.
pub const APPROVE: &str = "approve";

/// How long a session may take to show its first init once it was given a message. The init comes
/// before the model's first word.
pub const INIT_WITHIN: Duration = Duration::from_mins(1);
/// How long a hook waits for the session's first init.
pub const HOLD: Duration = Duration::from_secs(10);
/// How long after an interrupt the next one comes, if the turn goes on.
pub const AGAIN_AFTER: Duration = Duration::from_secs(10);
/// How many interrupts a turn may go on after.
const MAX_INTERRUPTS: u32 = 6;
/// How long a session may take to be gone once it was cancelled. The harness kills it well before.
pub const GONE_WITHIN: Duration = Duration::from_secs(30);
/// The most hooks that wait for the first init, and the most uses of `ask_user` that wait for their
/// call.
const MAX_HELD: usize = 64;
/// The most messages that wait for their turn.
const MAX_WAITING: usize = 64;
/// The most questions open at once.
const MAX_OPEN: usize = 8;
/// How many of the latest questions that closed without an answer are remembered, and how many
/// answers that came too late for theirs.
const REMEMBERED: usize = 16;

const NO_TOOL: &str = "An agent for another computer has no such tool. Do not retry this call.";
const NO_TURN: &str = "Nothing runs before the session is ready, nor once its turn is over or was \
                       interrupted. Do not retry this call.";
const NOT_NOW: &str = "Nobody will answer. Do not retry this call. Go on without the answer if you \
                       can. If not, end your turn with what you need to know.";
const TOO_MANY: &str = "Too many of your questions are open. Wait for their answers first.";
const UNANSWERED: &str = "Nobody answered in time. Go on without the answer if you can. If not, end \
                          your turn with what you need to know: it can still come as a message.";
const WITHDRAWN: &str = "The question was withdrawn before anybody answered it.";
/// What the home hears of an agent whose tool ran unasked, after its name. Somebody who set up that
/// computer has to change this, so it says where to look.
const UNASKED: &str = "ran a tool that Eileen had not allowed, so it was ended. The settings of its \
                       CLI on the agent's computer may keep Eileen from seeing what an agent does \
                       before it does it. Look there for disableAllHooks, allowManagedHooksOnly and \
                       allowedHttpHookUrls.";

/// Where what an agent does goes.
pub trait Out {
    /// To Eileen's own drivers: a command to the session, or the answer to its hook or call.
    fn effect(&mut self, effect: Effect);

    /// To the home: what the agent did.
    fn report(&mut self, event: AgentEvent);

    /// To the home: a question. Gives the number its answer comes under, or `None` when nobody
    /// takes questions any more.
    fn ask(&mut self, parts: Vec<QuestionPart>) -> Option<u64>;

    /// To the home: a call that only a person can allow. Gives the number the answer comes under,
    /// or why nobody can be asked.
    fn want(&mut self, want: Want) -> Result<u64, CannotAsk>;

    /// To the home: the request of this number is given up, since its time is over or nothing waits
    /// for it any more. Says whether that counted. If not, somebody answered just before, and the
    /// answer is on its way.
    fn give_up(&mut self, request: u64, how: PermitEnd) -> bool;

    /// Whether the bypass mode covers the agent now, and for how long yet. [`Told::Mode`] says when
    /// it begins or is over after the last look.
    fn covered(&mut self) -> Covered;
}

/// What an agent begins with.
#[derive(Debug)]
pub struct Begin {
    /// Its session.
    pub spec: SessionSpec,
    /// The whole path of the folder it works in.
    pub folder: String,
    /// The job its session works on.
    pub job: JobId,
    /// What it is to do first.
    pub task: String,
    /// Whether its CLI may answer a shell line itself, as it reads the line and not as a shell does.
    pub reads_lines: bool,
}

/// What an agent hears from its session.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// What its program did.
    Did(WorkerEvent),
    /// What it asks around a tool of its own.
    Hook(HookRequest),
    /// Its call of one of Eileen's tools.
    Call(CallId, ToolCallRequest),
}

/// A call that waits for its answer.
#[derive(Debug)]
struct Call {
    caller: Caller,
    id: CallId,
    since: Duration,
}

impl Call {
    fn answer(self, text: String, is_error: bool, now: Duration, out: &mut impl Out) {
        let result = ToolResult {
            content: vec![Content::Text(Untrusted::new(text))],
            is_error,
            verification: None,
            output: None,
            duration_ms: millis_u32(now.saturating_sub(self.since)),
            rung: None,
        };
        out.effect(Effect::ToolReply { caller: self.caller, call: self.id, result });
    }

    fn refuse(self, why: &str, now: Duration, out: &mut impl Out) {
        self.answer(why.to_owned(), true, now, out);
    }
}

/// A use of a tool, which the session asks about first. It is small, whatever the session sent.
#[derive(Debug)]
struct Use {
    request: u64,
    /// The vendor's id for it.
    id: String,
    /// What becomes of it in a turn that goes on.
    judged: Judged,
    /// Whether it is one of `ask_user`.
    asks: bool,
}

/// An open question.
#[derive(Debug)]
struct Open {
    call: Call,
    /// The vendor's id for the use it belongs to.
    used: String,
    text: String,
    until: Duration,
}

/// The turn under way.
#[derive(Debug, Default)]
struct Turn {
    /// When the session's first init has to have come, while the message waits for that.
    init_by: Option<Duration>,
    /// How many interrupts it had, and when the next one is due.
    interrupted: Option<(u32, Duration)>,
    /// The uses of `ask_user` that it let through and whose call has not come, the oldest first.
    asks: VecDeque<String>,
}

/// One agent, from the start of its session to its end.
#[derive(Debug)]
pub struct Agent {
    session: WorkerSessionId,
    kind: JobKind,
    route: Route,
    /// The whole path of the folder it works in.
    folder: String,
    /// Its task, until the session is ready for it.
    task: Option<JobBinding>,
    /// Whether the session's first init came, which the harness has checked.
    checked: bool,
    turn: Option<Turn>,
    /// The messages that wait for theirs.
    waiting: VecDeque<String>,
    /// What waits for the first init, and until when. The oldest is first.
    held: VecDeque<(Duration, Use)>,
    /// By the number its answer comes under.
    open: BTreeMap<u64, Open>,
    /// The latest questions that closed without an answer.
    closed: BTreeMap<u64, String>,
    /// What came too late for its question, for the next message to bring.
    late: Vec<String>,
    permits: Permits,
    uses: Uses,
    /// What the session's exit will come from, once that is known.
    trouble: Option<String>,
    /// Why it ends, and when it counts as gone without an exit.
    ending: Option<(AgentEnd, Duration)>,
    over: Option<AgentEnd>,
}

impl Agent {
    /// Starts its session, which gets its task once it is ready. Under the bypass mode it starts so
    /// that it is in the CLI's own bypass by then.
    pub fn begin(begin: Begin, out: &mut impl Out) -> Self {
        let Begin { mut spec, folder, job, task, reads_lines } = begin;
        let permits = Permits::new(spec.session, reads_lines, out.covered());
        spec.bypass = permits.mode.can_enter();
        let task = JobBinding {
            job,
            kind: spec.kind,
            task,
            skill: None,
            inline_skill: None,
            facts: Vec::new(),
            trace: spec.trace,
        };
        let agent = Self {
            session: spec.session,
            kind: spec.kind,
            route: spec.route,
            folder,
            task: Some(task),
            checked: false,
            turn: Some(Turn::default()),
            waiting: VecDeque::new(),
            held: VecDeque::new(),
            open: BTreeMap::new(),
            closed: BTreeMap::new(),
            late: Vec::new(),
            permits,
            uses: Uses::default(),
            trouble: None,
            ending: None,
            over: None,
        };
        agent.command(WorkerCmd::Start(Box::new(spec)), out);
        agent
    }

    /// Why it is gone, once it is. Nothing is done after that.
    #[must_use]
    pub const fn over(&self) -> Option<AgentEnd> {
        self.over
    }

    /// When to call [`Agent::tick`] at the latest.
    #[must_use]
    pub fn due(&self) -> Option<Duration> {
        let held = self.held.front().map(|(until, _)| *until);
        let open = self.open.values().map(|open| open.until).min();
        let again = self.interrupted().map(|(_, again)| again);
        let ending = self.ending.map(|(_, until)| until);
        let all = [self.init_by(), held, open, self.permits.due(), again, ending];
        all.into_iter().flatten().min()
    }

    /// Does what is due. An answer or an init that comes before this was called still counts.
    pub fn tick(&mut self, now: Duration, out: &mut impl Out) {
        while let Some((_, late)) = self.held.pop_front_if(|(until, _)| *until <= now) {
            self.settle(late, false, out);
        }
        while let Some(number) = self.first_open(|open| open.until <= now) {
            self.close(number, UNANSWERED, now, out);
        }
        self.permits.tick(now, out);
        if let Some((times, again)) = self.interrupted()
            && again <= now
        {
            self.goes_on(times, now, out);
        }
        if self.init_by().is_some_and(|by| by <= now) {
            let name = self.route.display_name();
            self.fail(format!("{name} did not begin in time, so it was ended."), now, out);
            self.end(AgentEnd::NotStarted, now, out);
        }
        if let Some((reason, until)) = self.ending
            && until <= now
        {
            self.over = Some(reason);
        }
    }

    /// Takes what the session sends.
    pub fn heard(&mut self, heard: Heard, now: Duration, out: &mut impl Out) {
        match heard {
            Heard::Did(event) => self.did(event, now, out),
            Heard::Hook(hook) => self.hook(&hook, now, out),
            Heard::Call(id, ToolCallRequest { caller, tool, args, tool_use_id, .. }) => {
                let call = Call { caller, id, since: now };
                match tool.as_str() {
                    ASK_USER => self.asked(call, tool_use_id.as_deref(), args.get(), now, out),
                    APPROVE => {
                        let in_turn = self.at_work().is_some();
                        self.permits.asked(call, args.get(), in_turn, now, out);
                    }
                    _ => call.refuse(NO_TOOL, now, out),
                }
            }
        }
    }

    /// Takes what the home says.
    pub fn told(&mut self, told: Told, now: Duration, out: &mut impl Out) {
        if self.ending.is_some() {
            return;
        }
        match told {
            Told::Message(_, _) if self.waiting.len() >= MAX_WAITING => {
                let why = "This message was not read, since too many wait. Send it again later.";
                self.end_turn(true, Untrusted::new(why.to_owned()), now, out);
            }
            Told::Message(_, text) if self.turn.is_some() => self.waiting.push_back(text),
            Told::Message(_, text) => self.give(text, now, out),
            Told::Answer(number, answers) => self.answered(number, &answers.join("\n"), now, out),
            Told::Permit { request, allowed, by, words } => {
                let answer = Answer { allowed, by, words };
                if let Some(id) = self.permits.answered(request, answer, now, out) {
                    self.uses.may_run(id);
                }
            }
            Told::Mode(covered) => self.covered(covered, out),
            Told::Interrupt => {
                let Some(turn) = &mut self.turn else { return };
                turn.interrupted.get_or_insert_with(|| (1, now.saturating_add(AGAIN_AFTER)));
                self.permits.mode.lose();
                self.close_all(now, out);
                self.interrupt(out);
            }
        }
    }

    /// Ends it for `reason`. It is [over](Agent::over) once the session is gone.
    pub fn end(&mut self, reason: AgentEnd, now: Duration, out: &mut impl Out) {
        if self.ending.is_some() {
            return;
        }
        self.command(WorkerCmd::Cancel, out);
        self.turn = None;
        self.ending = Some((reason, now.saturating_add(GONE_WITHIN)));
        self.let_go(now, out);
    }

    fn did(&mut self, event: WorkerEvent, now: Duration, out: &mut impl Out) {
        if let WorkerEvent::Exited { code } = event {
            self.exited(code, now, out);
            return;
        }
        if self.ending.is_some() {
            return;
        }
        match event {
            WorkerEvent::Ready { .. } => {
                if let Some(mut task) = self.task.take() {
                    self.given(now);
                    task.task = self.with_news(task.task, out);
                    self.command(WorkerCmd::Bind(task), out);
                }
            }
            WorkerEvent::Init { model, .. } => self.checked(model, out),
            WorkerEvent::Text { delta: text } | WorkerEvent::Narration { line: text } => {
                out.report(AgentEvent::Said { text });
            }
            WorkerEvent::ToolUse { tool_use_id: id, name: tool, input } => {
                self.uses.told(&id, &tool);
                let [id, tool] = [id, tool].map(Untrusted::new);
                out.report(AgentEvent::ToolUsed { id, tool, input });
            }
            WorkerEvent::ToolResult { tool_use_id: id, ok, observed: _ } => {
                // The session waits for it no more, whether its call has come or not.
                drop(self.take_use(Some(&id)));
                while let Some(number) = self.first_open(|open| open.used == id) {
                    self.close(number, WITHDRAWN, now, out);
                }
                self.permits.done(&id, now, out);
                let unasked = self.uses.done(&id, ok);
                out.report(AgentEvent::ToolDone { id: Untrusted::new(id), ok });
                if let Some(unasked) = unasked {
                    self.ran_unasked(&unasked, now, out);
                }
            }
            WorkerEvent::TurnDone { is_error, summary, cost: _ } => {
                self.turn_done(is_error, summary, now, out);
            }
            WorkerEvent::AuthFailed { message: _ } => {
                let name = self.route.display_name();
                let why = format!(
                    "{name} is not signed in on the agent's computer, or its sign-in ran out. Sign \
                     in to it there, then start the agent again."
                );
                self.fail(why, now, out);
                self.end(AgentEnd::SignIn, now, out);
            }
            WorkerEvent::Refused { reason } => self.trouble = Some(refusal(reason).to_owned()),
            WorkerEvent::MemoryLimit { limit_mb } => {
                self.trouble = Some(format!("it reached its memory limit of {limit_mb} MB"));
            }
            // The harness has logged it if the CLI stays out of its bypass, and what that then
            // refuses it says itself.
            WorkerEvent::Bypass { .. }
            | WorkerEvent::SkillInvoked { .. }
            | WorkerEvent::RateLimit(_)
            | WorkerEvent::Malformed { .. }
            // Taken above.
            | WorkerEvent::Exited { .. } => {}
        }
    }

    /// The first init came: the agent works, and what waited for it is settled.
    fn checked(&mut self, model: String, out: &mut impl Out) {
        self.checked = true;
        if let Some(turn) = &mut self.turn {
            turn.init_by = None;
        }
        let [model, folder] = [model, self.folder.clone()].map(|text| Some(Untrusted::new(text)));
        out.report(AgentEvent::Started { model, folder });
        if self.interrupted().is_some() {
            self.interrupt(out);
        }
        for (_, held) in mem::take(&mut self.held) {
            self.settle(held, true, out);
        }
    }

    /// Settles what the session asks around a tool of its own: a use of it now, or once the session
    /// was checked.
    fn hook(&mut self, hook: &HookRequest, now: Duration, out: &mut impl Out) {
        match hook {
            HookRequest::PreToolUse { request, tool_name, tool_use_id, .. } => {
                let used = Use {
                    request: *request,
                    id: tool_use_id.clone(),
                    judged: self.permits.judge(self.kind, &self.folder, hook),
                    asks: tool_name == ASK_USER_THERE,
                };
                if !self.checked && self.ending.is_none() && self.held.len() < MAX_HELD {
                    self.held.push_back((now.saturating_add(HOLD), used));
                } else {
                    self.settle(used, self.checked, out);
                }
            }
            HookRequest::PermissionRequest { request, .. } => {
                out.effect(Effect::Hook(self.session, permission_answer(*request)));
            }
            HookRequest::Notification { .. }
            | HookRequest::PermissionDenied { .. }
            | HookRequest::PostToolUseFailure { .. }
            | HookRequest::SubagentStart
            | HookRequest::SubagentStop
            | HookRequest::Stop { .. }
            | HookRequest::StopFailure { .. } => {}
        }
    }

    /// Answers for a use as it was judged, when it `may` and the session is in a turn that goes on.
    fn settle(&mut self, used: Use, may: bool, out: &mut impl Out) {
        let Use { request, id, judged, asks } = used;
        let decision = if let Some(turn) = self.at_work().filter(|_| may) {
            if asks && turn.asks.len() < MAX_HELD && !turn.asks.contains(&id) {
                turn.asks.push_back(id.clone());
            }
            let decision = self.permits.decide(judged);
            self.look(out);
            self.permits.mode.beside(decision, &id)
        } else {
            HookDecision::Deny { reason: NO_TURN.to_owned() }
        };
        let runs = match decision {
            HookDecision::None | HookDecision::Tell { .. } => true,
            HookDecision::Ask { .. } | HookDecision::Deny { .. } => false,
        };
        if runs {
            self.uses.may_run(id);
        }
        out.effect(Effect::Hook(self.session, HookReply::PreToolUse { request, decision }));
    }

    /// The bypass mode has it `covered` now.
    fn covered(&mut self, covered: Covered, out: &mut impl Out) {
        if let Some(command) = self.permits.mode.turned(covered) {
            self.command(command, out);
        }
    }

    /// Looks how long the bypass mode lasts yet, when the model has still to hear of it. The host
    /// says when it begins or is over, and not when it was given more time.
    fn look(&mut self, out: &mut impl Out) {
        if self.permits.mode.is_news() {
            let covered = out.covered();
            self.covered(covered, out);
        }
    }

    /// `message` for the model, after what it has still to hear of the bypass mode.
    fn with_news(&mut self, message: String, out: &mut impl Out) -> String {
        self.look(out);
        self.permits.mode.before(message)
    }

    /// The turn under way, unless it was interrupted.
    fn at_work(&mut self) -> Option<&mut Turn> {
        self.turn.as_mut().filter(|turn| turn.interrupted.is_none())
    }

    /// Takes the use of `ask_user` with this id, if the turn under way let it through and its call
    /// has not come. The CLI may send no id with a call, which is then for the oldest.
    fn take_use(&mut self, id: Option<&str>) -> Option<String> {
        let asks = &mut self.at_work()?.asks;
        let at = id.map_or(Some(0), |id| asks.iter().position(|used| used == id))?;
        asks.remove(at)
    }

    /// Puts the question of a call to the home.
    fn asked(
        &mut self,
        call: Call,
        id: Option<&str>,
        args: &Value,
        now: Duration,
        out: &mut impl Out,
    ) {
        let Some(used) = self.take_use(id) else {
            // An interrupt can leave such a call behind. In a turn that goes on, the CLI's ids are
            // not what this takes them for, and then no question of an agent gets through.
            let in_turn = self.at_work().is_some();
            let with_id = id.is_some();
            tracing::info!(ws_id = %self.session, in_turn, with_id, "a call fits no use of ask_user");
            return call.refuse(NOT_NOW, now, out);
        };
        let Question { part, wait } = match Question::read(args) {
            Ok(question) => question,
            Err(why) => return call.refuse(why, now, out),
        };
        if self.open.len() >= MAX_OPEN {
            return call.refuse(TOO_MANY, now, out);
        }
        let text = part.text.get().clone();
        match out.ask(vec![part]) {
            Some(number) => {
                let until = now.saturating_add(wait);
                self.open.insert(number, Open { call, used, text, until });
            }
            None => call.refuse(NOT_NOW, now, out),
        }
    }

    fn answered(&mut self, number: u64, answer: &str, now: Duration, out: &mut impl Out) {
        if let Some(open) = self.open.remove(&number) {
            open.call.answer(answer.to_owned(), false, now, out);
            return;
        }
        // The question closed while its answer was on its way, and the home heard that it was
        // taken. It starts no turn: the home may have interrupted the agent, and counts the turns.
        if self.late.len() < REMEMBERED {
            let asked = self.closed.remove(&number);
            let asked = asked.map_or_else(String::new, |text| format!(" \"{text}\""));
            self.late.push(format!("The answer to your earlier question{asked}: {answer}"));
        }
    }

    fn first_open(&self, such: impl Fn(&Open) -> bool) -> Option<u64> {
        self.open.iter().find(|(_, open)| such(open)).map(|(number, _)| *number)
    }

    /// Closes a question that nobody answered, for the session and for the home.
    fn close(&mut self, number: u64, why: &str, now: Duration, out: &mut impl Out) {
        if let Some(open) = self.open.remove(&number) {
            open.call.refuse(why, now, out);
            out.report(AgentEvent::Settled { question: number, answered: false });
            if self.closed.len() >= REMEMBERED {
                self.closed.pop_first();
            }
            self.closed.insert(number, open.text);
        }
    }

    /// Closes every question and every request for a permission.
    fn close_all(&mut self, now: Duration, out: &mut impl Out) {
        while let Some(number) = self.first_open(|_| true) {
            self.close(number, WITHDRAWN, now, out);
        }
        self.permits.withdraw(now, out);
    }

    /// Begins the turn of a message.
    fn give(&mut self, message: String, now: Duration, out: &mut impl Out) {
        self.turn = Some(Turn::default());
        self.given(now);
        self.late.push(message);
        let text = mem::take(&mut self.late).join("\n\n");
        let text = self.with_news(text, out);
        self.command(WorkerCmd::Prompt { text }, out);
    }

    /// The session gets the message of the turn under way, so its first init is due.
    fn given(&mut self, now: Duration) {
        if let Some(turn) = self.turn.as_mut().filter(|_| !self.checked) {
            turn.init_by = Some(now.saturating_add(INIT_WITHIN));
        }
    }

    fn turn_done(
        &mut self,
        failed: bool,
        summary: Untrusted<String>,
        now: Duration,
        out: &mut impl Out,
    ) {
        let Some(turn) = self.turn.take() else { return };
        self.permits.mode.lose();
        if failed && turn.interrupted.is_some() {
            // The CLI's own words for this are about itself, and it did what it was told.
            self.end_turn(false, Untrusted::new("Interrupted.".to_owned()), now, out);
        } else {
            self.end_turn(failed, summary, now, out);
        }
        if let Some(message) = self.waiting.pop_front() {
            self.give(message, now, out);
        }
    }

    /// Tells the home that a message had its turn. For the home that closes all that is open, so it
    /// does here too.
    fn end_turn(
        &mut self,
        failed: bool,
        summary: Untrusted<String>,
        now: Duration,
        out: &mut impl Out,
    ) {
        self.close_all(now, out);
        out.report(AgentEvent::TurnEnded { failed, summary });
    }

    /// Tells the session to end its turn. The harness takes that only after the first init, which
    /// then sends it.
    fn interrupt(&self, out: &mut impl Out) {
        if self.checked {
            self.command(WorkerCmd::Interrupt, out);
        }
    }

    /// When the session's first init has to have come, while a turn waits for that.
    fn init_by(&self) -> Option<Duration> {
        self.turn.as_ref().and_then(|turn| turn.init_by)
    }

    /// How many interrupts the turn under way had, if any, and when the next one is due.
    fn interrupted(&self) -> Option<(u32, Duration)> {
        self.turn.as_ref().and_then(|turn| turn.interrupted)
    }

    /// The turn goes on, although it was interrupted so many `times`.
    fn goes_on(&mut self, times: u32, now: Duration, out: &mut impl Out) {
        if let Some(turn) = self.turn.as_mut().filter(|_| times < MAX_INTERRUPTS) {
            turn.interrupted = Some((times.saturating_add(1), now.saturating_add(AGAIN_AFTER)));
            self.interrupt(out);
        } else {
            let name = self.route.display_name();
            let why = format!("{name} did not stop when it was told to, so it was ended.");
            self.fail(why, now, out);
            self.end(AgentEnd::Stopped, now, out);
        }
    }

    /// A tool ran that Eileen had not let run, so nobody knows what the agent does.
    // FIXME(BUILD.md 2.5): one call has run by then. Have a hook come with the first message, which
    // shows before anything runs that Eileen sees what the agent is about to do.
    fn ran_unasked(&mut self, unasked: &Unasked, now: Duration, out: &mut impl Out) {
        let tool = unasked.tool.as_deref();
        tracing::error!(ws_id = %self.session, tool, "an agent's tool ran that was not allowed");
        // The home hears why, also when no turn is under way.
        let why = format!("{} {UNASKED}", self.route.display_name());
        self.end_turn(true, Untrusted::new(why), now, out);
        self.end(AgentEnd::Stopped, now, out);
    }

    /// Ends the turn under way with why it cannot go on.
    fn fail(&mut self, why: String, now: Duration, out: &mut impl Out) {
        if self.turn.take().is_some() {
            self.end_turn(true, Untrusted::new(why), now, out);
        }
    }

    fn exited(&mut self, code: Option<i32>, now: Duration, out: &mut impl Out) {
        if let Some((reason, _)) = self.ending {
            self.over = Some(reason);
            return;
        }
        let name = self.route.display_name();
        let code = code.map_or_else(String::new, |code| format!(" (exit code {code})"));
        let why = match self.trouble.take() {
            Some(trouble) => format!("{name} could not go on: {trouble}."),
            None if self.checked => format!("{name} ended in the middle of its turn{code}."),
            None => format!(
                "{name} did not start{code}. Eileen's log on the agent's computer says why."
            ),
        };
        self.fail(why, now, out);
        let reason = if self.checked { AgentEnd::Exited } else { AgentEnd::NotStarted };
        self.ending = Some((reason, now));
        self.over = Some(reason);
        self.let_go(now, out);
    }

    /// Answers everything that still waits here.
    fn let_go(&mut self, now: Duration, out: &mut impl Out) {
        self.close_all(now, out);
        for (_, held) in mem::take(&mut self.held) {
            self.settle(held, false, out);
        }
    }

    fn command(&self, command: WorkerCmd, out: &mut impl Out) {
        out.effect(Effect::Worker(self.session, command));
    }
}
