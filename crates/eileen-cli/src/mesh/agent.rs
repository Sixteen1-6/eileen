//! One agent that works for another computer (BUILD.md section 6.13, stage S2), as a state machine
//! without IO. What its session, its home and the clock do goes in, and what follows goes out
//! through [`Out`]. Time is a [`Duration`] since its start, never read here (rule 9).
//!
//! - **Each message has a turn of its own**, in order, the first task too, and exactly one
//!   [`AgentEvent::TurnEnded`], unless the agent ends first. The home counts them to know when the
//!   agent is idle. The CLI gives no such promise: what it is given during a turn can join that
//!   turn, with one result for both. So a message goes to the session only once the turn before it
//!   is over. Its one result ends it, failed or not, and one with no turn under way is nobody's.
//!   One message too many is not read, and has a failed end at once.
//! - **An interrupted turn ends.** The CLI passes over an interrupt for a message that it had not
//!   begun with, so another comes while the turn goes on ([`AGAIN_AFTER`]). After a few of them
//!   the agent is ended, since a result that came later would be taken for the next message's.
//! - **Nothing passes unchecked.** What the session asks before its first init waits for it, at
//!   most [`HOLD`]. After that a tool passes only in a turn, and only by the rule for the core's
//!   own workers, [`eileen_core::worker_policy`]. The one free tool it is told of is `ask_user`,
//!   which touches nothing.
//! - **A question is open only while a call waits for it.** Its time, the turn's end, an interrupt
//!   and a call the session gave up on close it for the home too. An answer that crosses with that
//!   reaches the model with the next message.
//! - **Every hook and every call gets one answer**, whatever becomes of the agent.
//!
//! # Prior art
//!
//! Paseo (bc15df2) keeps an agent's questions until they are answered or the turn ends, as here,
//! but gives the CLI a message at once and then has to tell stale results from new ones. Codex
//! (1c48bf80c5) drops a late answer, and vibe-kanban (09576b3e65) reads nothing while it asks.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::mem;
use std::time::Duration;

use eileen_contracts::core_io::{Caller, Content, Effect, ToolCallRequest, ToolResult};
use eileen_contracts::harness::{HookRequest, JobBinding, SessionSpec, WorkerCmd, WorkerEvent};
use eileen_contracts::ids::{CallId, JobId, Untrusted, WorkerSessionId};
use eileen_contracts::jobs::{JobKind, Route};
use eileen_contracts::mesh::{AgentEnd, AgentEvent, QuestionPart};
use eileen_core::worker_policy::{passes, permission_answer, refusal, tool_answer};
use eileen_mesh::host::Told;
use eileen_stdx::num::millis_u32;
use serde_json::Value;

use super::question::Question;

/// The one tool of Eileen's that an agent has.
pub const ASK_USER: &str = "ask_user";
/// What the session calls it.
const ASK_USER_THERE: &str = "mcp__eileen__ask_user";

/// How long a hook or a call waits for the session's first init.
pub const HOLD: Duration = Duration::from_secs(10);
/// How long after an interrupt the next one comes, if the turn goes on.
pub const AGAIN_AFTER: Duration = Duration::from_secs(10);
/// How many interrupts a turn may go on after.
const MAX_INTERRUPTS: u32 = 6;
/// How long a session may take to be gone once it was cancelled. The harness kills it well before.
pub const GONE_WITHIN: Duration = Duration::from_secs(30);
/// The most hooks and calls that wait for the first init.
const MAX_HELD: usize = 64;
/// The most messages that wait for their turn.
const MAX_WAITING: usize = 64;
/// The most questions open at once.
const MAX_OPEN: usize = 8;
/// How many of the latest questions that closed without an answer are remembered, and how many
/// answers that came too late for theirs.
const REMEMBERED: usize = 16;

const NO_TOOL: &str = "An agent for another computer has no such tool. Do not retry this call.";
const NOT_NOW: &str = "Nobody will answer. Do not retry this call. Go on without the answer if you \
                       can. If not, end your turn with what you need to know.";
const TOO_MANY: &str = "Too many of your questions are open. Wait for their answers first.";
const UNANSWERED: &str = "Nobody answered in time. Go on without the answer if you can. If not, end \
                          your turn with what you need to know: it can still come as a message.";
const WITHDRAWN: &str = "The question was withdrawn before anybody answered it.";

/// Where what an agent does goes.
pub trait Out {
    /// To Eileen's own drivers: a command to the session, or the answer to its hook or call.
    fn effect(&mut self, effect: Effect);

    /// To the home: what the agent did.
    fn report(&mut self, event: AgentEvent);

    /// To the home: a question. Gives the number its answer comes under, or `None` when nobody
    /// takes questions any more.
    fn ask(&mut self, parts: Vec<QuestionPart>) -> Option<u64>;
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

/// What the session asks. It is small, whatever the session sent.
#[derive(Debug)]
enum Request {
    /// May this tool run?
    Tool { request: u64, passes: bool },
    /// Ask somebody this.
    Ask { call: Call, question: Question },
}

/// An open question.
#[derive(Debug)]
struct Open {
    call: Call,
    text: String,
    until: Duration,
}

/// The turn under way.
#[derive(Debug, Clone, Copy, Default)]
struct Turn {
    /// How many interrupts it had, and when the next one is due.
    interrupted: Option<(u32, Duration)>,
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
    held: VecDeque<(Duration, Request)>,
    /// By the number its answer comes under.
    open: BTreeMap<u64, Open>,
    /// The latest questions that closed without an answer.
    closed: BTreeMap<u64, String>,
    /// What came too late for its question, for the next message to bring.
    late: Vec<String>,
    /// The question of each `ask_user` the session waits for, by the vendor's id for the use.
    asking: BTreeMap<String, String>,
    /// What the session's exit will come from, once that is known.
    trouble: Option<String>,
    /// Why it ends, and when it counts as gone without an exit.
    ending: Option<(AgentEnd, Duration)>,
    over: Option<AgentEnd>,
}

impl Agent {
    /// Starts the session of `spec`, which gets `task` once it is ready. `folder` is the whole path
    /// of the folder it works in.
    pub fn begin(
        spec: SessionSpec,
        folder: String,
        job: JobId,
        task: String,
        out: &mut impl Out,
    ) -> Self {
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
            asking: BTreeMap::new(),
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
        let again = self.turn.and_then(|turn| turn.interrupted).map(|(_, again)| again);
        let ending = self.ending.map(|(_, until)| until);
        [held, open, again, ending].into_iter().flatten().min()
    }

    /// Does what is due. An answer or an init that comes before this was called still counts.
    pub fn tick(&mut self, now: Duration, out: &mut impl Out) {
        while let Some((_, late)) = self.held.pop_front_if(|(until, _)| *until <= now) {
            self.settle(late, false, now, out);
        }
        while let Some(number) = self.first_open(|open| open.until <= now) {
            self.close(number, UNANSWERED, now, out);
        }
        if let Some(Turn { interrupted: Some((times, again)) }) = self.turn
            && again <= now
        {
            self.goes_on(times, now, out);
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
            Heard::Hook(HookRequest::PreToolUse { request, tool_name, paths, .. }) => {
                let passes = passes(self.kind, &tool_name, &paths, &[ASK_USER]);
                self.request(Request::Tool { request, passes }, now, out);
            }
            Heard::Hook(HookRequest::PermissionRequest { request, .. }) => {
                out.effect(Effect::Hook(self.session, permission_answer(request)));
            }
            Heard::Hook(
                HookRequest::Notification { .. }
                | HookRequest::PermissionDenied { .. }
                | HookRequest::PostToolUseFailure { .. }
                | HookRequest::SubagentStart
                | HookRequest::SubagentStop
                | HookRequest::Stop { .. }
                | HookRequest::StopFailure { .. },
            ) => {}
            Heard::Call(id, ToolCallRequest { caller, tool, args, .. }) => {
                let call = Call { caller, id, since: now };
                if tool.as_str() != ASK_USER {
                    call.refuse(NO_TOOL, now, out);
                    return;
                }
                match Question::read(args.get()) {
                    Ok(question) => self.request(Request::Ask { call, question }, now, out),
                    Err(why) => call.refuse(why, now, out),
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
            Told::Message(_, text) => self.give(text, out),
            Told::Answer(number, answers) => self.answered(number, &answers.join("\n"), now, out),
            Told::Interrupt => {
                let Some(turn) = &mut self.turn else { return };
                turn.interrupted.get_or_insert_with(|| (1, now.saturating_add(AGAIN_AFTER)));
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
                if let Some(task) = self.task.take() {
                    self.command(WorkerCmd::Bind(task), out);
                }
            }
            WorkerEvent::Init { model, .. } => self.checked(model, now, out),
            WorkerEvent::Text { delta: text } | WorkerEvent::Narration { line: text } => {
                out.report(AgentEvent::Said { text });
            }
            WorkerEvent::ToolUse { tool_use_id: id, name: tool, input } => {
                if tool == ASK_USER_THERE
                    && let Some(text) = input.get().get("question").and_then(Value::as_str)
                    && self.asking.len() < MAX_HELD
                {
                    self.asking.insert(id.clone(), text.to_owned());
                }
                let [id, tool] = [id, tool].map(Untrusted::new);
                out.report(AgentEvent::ToolUsed { id, tool, input });
            }
            WorkerEvent::ToolResult { tool_use_id: id, ok, observed: _ } => {
                if let Some(text) = self.asking.remove(&id)
                    && !ok
                    && let Some(number) = self.first_open(|open| open.text == text)
                {
                    self.close(number, WITHDRAWN, now, out);
                }
                out.report(AgentEvent::ToolDone { id: Untrusted::new(id), ok });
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
            WorkerEvent::SkillInvoked { .. }
            | WorkerEvent::RateLimit(_)
            | WorkerEvent::Malformed { .. }
            // Taken above.
            | WorkerEvent::Exited { .. } => {}
        }
    }

    /// The first init came: the agent works, and what waited for it is settled.
    fn checked(&mut self, model: String, now: Duration, out: &mut impl Out) {
        self.checked = true;
        let [model, folder] = [model, self.folder.clone()].map(|text| Some(Untrusted::new(text)));
        out.report(AgentEvent::Started { model, folder });
        if self.turn.is_some_and(|turn| turn.interrupted.is_some()) {
            self.interrupt(out);
        }
        for (_, request) in mem::take(&mut self.held) {
            self.settle(request, true, now, out);
        }
    }

    /// Settles a request now, or once the session was checked.
    fn request(&mut self, request: Request, now: Duration, out: &mut impl Out) {
        let waits = !self.checked && self.ending.is_none() && self.held.len() < MAX_HELD;
        if waits {
            self.held.push_back((now.saturating_add(HOLD), request));
        } else {
            self.settle(request, self.checked, now, out);
        }
    }

    /// Does what the session asks when it `may`, and it is in a turn that goes on.
    fn settle(&mut self, request: Request, may: bool, now: Duration, out: &mut impl Out) {
        let may = may && self.turn.is_some_and(|turn| turn.interrupted.is_none());
        match request {
            Request::Tool { request, passes } => {
                out.effect(Effect::Hook(self.session, tool_answer(request, passes && may)));
            }
            Request::Ask { call, .. } if !may => call.refuse(NOT_NOW, now, out),
            Request::Ask { call, .. } if self.open.len() >= MAX_OPEN => {
                call.refuse(TOO_MANY, now, out);
            }
            Request::Ask { call, question: Question { part, wait } } => {
                let text = part.text.get().clone();
                match out.ask(vec![part]) {
                    Some(number) => {
                        let until = now.saturating_add(wait);
                        self.open.insert(number, Open { call, text, until });
                    }
                    None => call.refuse(NOT_NOW, now, out),
                }
            }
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

    fn close_all(&mut self, now: Duration, out: &mut impl Out) {
        while let Some(number) = self.first_open(|_| true) {
            self.close(number, WITHDRAWN, now, out);
        }
    }

    /// Begins the turn of a message.
    fn give(&mut self, message: String, out: &mut impl Out) {
        self.turn = Some(Turn::default());
        self.late.push(message);
        let text = mem::take(&mut self.late).join("\n\n");
        self.command(WorkerCmd::Prompt { text }, out);
    }

    fn turn_done(
        &mut self,
        failed: bool,
        summary: Untrusted<String>,
        now: Duration,
        out: &mut impl Out,
    ) {
        let Some(turn) = self.turn.take() else { return };
        self.asking.clear();
        if failed && turn.interrupted.is_some() {
            // The CLI's own words for this are about itself, and it did what it was told.
            self.end_turn(false, Untrusted::new("Interrupted.".to_owned()), now, out);
        } else {
            self.end_turn(failed, summary, now, out);
        }
        if let Some(message) = self.waiting.pop_front() {
            self.give(message, out);
        }
    }

    /// Tells the home that a message had its turn. For the home that closes every question, so it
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

    /// The turn goes on, although it was interrupted so many `times`.
    fn goes_on(&mut self, times: u32, now: Duration, out: &mut impl Out) {
        if times < MAX_INTERRUPTS {
            let again = now.saturating_add(AGAIN_AFTER);
            self.turn = Some(Turn { interrupted: Some((times.saturating_add(1), again)) });
            self.interrupt(out);
        } else {
            let name = self.route.display_name();
            let why = format!("{name} did not stop when it was told to, so it was ended.");
            self.fail(why, now, out);
            self.end(AgentEnd::Stopped, now, out);
        }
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
        for (_, request) in mem::take(&mut self.held) {
            self.settle(request, false, now, out);
        }
    }

    fn command(&self, command: WorkerCmd, out: &mut impl Out) {
        out.effect(Effect::Worker(self.session, command));
    }
}
