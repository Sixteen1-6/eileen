//! Outside agents that use Eileen's tools (BUILD.md section 2.19, decision D105): who is
//! connected, what each may call, what becomes of its calls, and how a stop reaches it.
//!
//! [`Guests`] is pure, cloneable and hashable, as [`crate::turn::Turns`] is. It is given the
//! time, what the user commands and answers, and what the agents call, and what it wants done
//! comes out as [`Act`]s. `Core::step` does not use it yet: slice S1 comes first (section 6.17).
//!
//! An agent is a program Eileen did not start, so nothing it sends is believed:
//!
//! - It is known by its key. The name is the user's word for it, and no name, path or text the
//!   program gives changes what it may do.
//! - What only the user can do takes a [`User`]. An answer to a question has to come from where
//!   an approval can, and the core has checked it as section 2.5 says before it gets here.
//! - Each call is judged by the facts the core found for it, and a yes is for exactly what the
//!   question named: the same call on another target is asked about again.
//!
//! Every input first acts on the waits that are over, so an answer or a call that comes after its
//! deadline finds it passed, however late the core's timer runs. A result alone is taken before
//! them, since what is done is done. So acts can come out of any input, of one that is refused
//! too, and each of them has to be carried out, in their order. What a call can have is decided by
//! when it came, and not by when the core had found out what it is about.

use std::collections::BTreeMap;
use std::fmt;

use eileen_contracts::ids::{CallId, MonoTime, WallTime};
use eileen_contracts::jobs::Route;

mod call;
mod job;
mod level;
mod stop;
mod table;
mod user;

pub use call::{Call, Facts, MAX_CALLS, Need, NotYet, Refusal, Reply, Request};
use job::{Cx, Job};
pub use level::Level;
use stop::{Aloud, Tellings};
pub use stop::{Given, Stop, Told};
pub use table::{
    Agent, Closed, KeyDigest, MAX_AGENTS, MAX_ALLOWED, MAX_DENIALS, MAX_ENDED, Seen, Standing,
    Table,
};
pub use user::User;

/// The most connections open at once, all agents together.
pub const MAX_CONNECTIONS: usize = 8;

/// How long the machine waits, ns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Waits {
    /// For a call's errand, before the call is answered whatever has come of it. An agent's
    /// client gives up on a call after a while, and an answer that comes later is lost.
    pub answer: u64,
    /// For the user to answer a question.
    pub question: u64,
    /// For the agent to come back for a yes, a no or a result that no call was waiting for.
    pub keep: u64,
    /// For something an agent started to be over, before Eileen stops it.
    pub run: u64,
    /// For another call, before the agent's job ends. Longer than `answer`, so a call that has
    /// no answer yet is never in a job that is due to end.
    pub idle: u64,
    /// For another call, while the agent still counts as at work.
    pub at_work: u64,
    /// For what comes of telling an agent to stop.
    pub tell: u64,
    /// For a program to come with a new key, before that lapses.
    pub unused: u64,
    /// For another call, before the agent's key lapses.
    pub silent: u64,
    /// For another call to be written down as the last one, so that the table does not change
    /// with each.
    pub noted: u64,
}

impl Waits {
    /// The plan's. The official MCP SDK for TypeScript gives up on a call after 60 s and Codex
    /// does too, so `answer` leaves 15 s for the way back.
    pub const PLAN: Self = Self {
        answer: 45_000_000_000,
        question: 30 * 60_000_000_000,
        keep: 5 * 60_000_000_000,
        run: 10 * 60_000_000_000,
        idle: 10 * 60_000_000_000,
        at_work: 60_000_000_000,
        tell: 5_000_000_000,
        unused: 24 * 3_600_000_000_000,
        silent: 90 * 24 * 3_600_000_000_000,
        noted: 24 * 3_600_000_000_000,
    };
}

impl Default for Waits {
    fn default() -> Self {
        Self::PLAN
    }
}

/// When an input came, on both clocks: waits are measured on the first, which nothing sets back,
/// and what outlives a restart on the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Now {
    /// Since the core started.
    pub mono: MonoTime,
    /// The time of day.
    pub wall: WallTime,
}

/// A running `eileen-shim` with an agent's key, by the number the dispatcher gave it, which no
/// other connection of this run has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Connection(pub u64);

/// A question to the user. It is known by all it says, so an answer is only ever to what the user
/// saw. One of the first two kinds is open at a time, and one of the third for each agent.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Question {
    /// Whether to connect this agent, or to connect it anew, which starts it over.
    Connect {
        /// The agent.
        agent: Route,
        /// A program asked, not the user, and the question says so.
        program: bool,
        /// A stop of the user's keeps the tools closed to this agent. A yes lets it go on, and
        /// the question says that too.
        stopped: bool,
    },
    /// Whether to raise this agent to [`Level::SeeAndControl`].
    Raise {
        /// The agent.
        agent: Route,
    },
    /// Whether to do what this agent called for.
    Call {
        /// The agent.
        agent: Route,
        /// The call that raised the question. Later ones for the same wait for the same answer.
        call: CallId,
        /// What the call needs of the user.
        need: Need,
    },
}

/// The user's answer to a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Answer {
    /// No.
    No,
    /// Yes, to this once.
    Yes,
    /// Yes, and from now on for this site, scheme or app.
    FromNowOn,
    /// Yes, and from now on for every site.
    EverySite,
}

/// Why the user is not asked to connect an agent, or to give it more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NotAsked {
    /// The agent has the assistant's own name.
    OwnName,
    /// [`MAX_AGENTS`] agents are connected.
    Full,
    /// A program asked, and [`Table::barred`] is set.
    Barred,
    /// A program asked while another such question is open.
    Open,
    /// No agent of this name is connected.
    NoAgent,
    /// The agent sees and controls already.
    Raised,
}

impl Question {
    /// The agent it is about.
    const fn agent(&self) -> Route {
        match self {
            Self::Connect { agent, .. } | Self::Raise { agent } | Self::Call { agent, .. } => {
                *agent
            }
        }
    }
}

impl fmt::Display for NotAsked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OwnName => f.write_str("that is the assistant's own name"),
            Self::Full => write!(f, "{MAX_AGENTS} agents are connected; disconnect one first"),
            Self::Barred => f.write_str("the user said no or stopped it; only they can ask now"),
            Self::Open => f.write_str("the user is being asked about an agent already"),
            Self::NoAgent => f.write_str("no agent of that name is connected"),
            Self::Raised => f.write_str("that agent sees and controls already"),
        }
    }
}

impl std::error::Error for NotAsked {}

/// Why a program that brought a key was not let in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NotJoined {
    /// The key has ended or lapsed: the program is told to have the user connect it again.
    Ended,
    /// No agent has or had this key, which is a security event.
    Unknown,
    /// [`MAX_CONNECTIONS`] are open.
    Full,
}

impl fmt::Display for NotJoined {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ended => {
                f.write_str("this key has ended; ask the user to connect this agent again")
            }
            Self::Unknown => f.write_str("no agent has this key"),
            Self::Full => write!(f, "{MAX_CONNECTIONS} connections are open"),
        }
    }
}

impl std::error::Error for NotJoined {}

/// What the machine asks the core to do. A call and what it started go by the call's id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Act {
    /// Ask the user this.
    Ask(Question),
    /// Take this question down: it is over without an answer.
    Withdraw(Question),
    /// Make this agent a key and show the user the entry to paste; the digest comes back in
    /// [`Guests::keyed`].
    MakeKey(Route),
    /// Show the user that this agent made its first call, with the path of the program behind the
    /// connection.
    FirstCall(Route, Connection),
    /// Tell this agent's connections that they have other tools now.
    ToolsChanged(Route),
    /// Close this connection: its key has ended.
    Close(Connection),
    /// Open the job of this agent.
    JobOpened(Route),
    /// End it.
    JobEnded(Route),
    /// Queue for the input lock in this call's name, behind the user's own requests.
    Lock(CallId),
    /// Give the lock back, or leave the queue.
    Unlock(CallId),
    /// Find out what this call acts on and what it takes. That goes to [`Guests::found`], or,
    /// if there is nothing to act on, to [`Guests::done`] with the error as the result.
    LookUp(CallId),
    /// Do what this call asks for, if its target is still what was found.
    Run(CallId),
    /// Stop doing it, or finding out about it. If it was done already, its result still goes to
    /// [`Guests::done`]; if not, nothing more is heard of it.
    Cancel(CallId),
    /// Answer this call.
    Answer(CallId, Reply),
    /// Let go of the result of what this call started: nobody came for it, or can any more.
    Forget(CallId),
    /// Stop the agent behind this connection as the user would: its Stop button, or "stop" in its
    /// chat. What comes of it goes to [`Guests::told`] within [`Waits::tell`], or nowhere: later
    /// it could be taken for what came of the next stop.
    Tell(Connection),
    /// Show the user what came of a stop.
    CameOf {
        /// The agent.
        agent: Route,
        /// What came of telling it.
        told: Told,
        /// Say it too, unless Eileen is muted or in a call.
        aloud: bool,
    },
}

/// The outside agents, their connections and their jobs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Guests {
    waits: Waits,
    table: Table,
    /// The open question about an agent itself, and until when.
    asking: Option<(Question, MonoTime)>,
    connections: BTreeMap<Connection, Route>,
    /// The open jobs, one for each agent at most.
    jobs: BTreeMap<Route, Job>,
    /// The agents being told to stop.
    tellings: Tellings,
}

impl Guests {
    /// The agents that `table` holds, at a start of the core. None has a connection yet, and
    /// nothing a job held is left, but the jobs that were open still are. When their agents last
    /// called is not known, so for a stop they count as having called just now.
    #[must_use]
    pub fn restore(table: Table, waits: Waits, now: MonoTime) -> Self {
        let open = table.agents.iter().filter(|(_, entry)| entry.job_open);
        let jobs = open.map(|(agent, _)| (*agent, Job::new(*agent, now))).collect();
        Self { waits, table, jobs, ..Self::default() }
    }

    /// What is kept of the agents.
    #[must_use]
    pub const fn table(&self) -> &Table {
        &self.table
    }

    /// Asks the user whether to connect `agent`. `by` is the user, or `None` when a program
    /// asked, on the command line; `own_name` is the assistant's. The user's own request takes
    /// the place of a question that is open.
    pub fn connect(
        &mut self,
        agent: Route,
        by: Option<User>,
        own_name: &str,
        now: Now,
        out: &mut Vec<Act>,
    ) -> Result<(), NotAsked> {
        self.catch_up(now, out);
        if own_name.eq_ignore_ascii_case(agent.as_str()) {
            return Err(NotAsked::OwnName);
        }
        let entry = self.table.agents.get(&agent);
        if entry.is_none() && self.table.agents.len() >= MAX_AGENTS {
            return Err(NotAsked::Full);
        }
        if by.is_none() && self.table.barred {
            return Err(NotAsked::Barred);
        }
        if by.is_none() && self.asking.is_some() {
            return Err(NotAsked::Open);
        }
        let stopped = entry.is_some_and(|entry| entry.closed.is_some());
        self.ask(Question::Connect { agent, program: by.is_none(), stopped }, now, out);
        Ok(())
    }

    /// Asks the user whether `agent` may see and control. Only they can start this.
    pub fn raise(
        &mut self,
        agent: Route,
        _by: User,
        now: Now,
        out: &mut Vec<Act>,
    ) -> Result<(), NotAsked> {
        self.catch_up(now, out);
        let entry = self.table.agents.get(&agent).ok_or(NotAsked::NoAgent)?;
        if entry.level == Level::SeeAndControl {
            return Err(NotAsked::Raised);
        }
        self.ask(Question::Raise { agent }, now, out);
        Ok(())
    }

    /// The user answered a question. An answer to one that is not open any more does nothing, and
    /// neither does one that came a way that cannot approve, a No included.
    pub fn answer(
        &mut self,
        question: &Question,
        answer: Answer,
        by: User,
        now: Now,
        out: &mut Vec<Act>,
    ) {
        self.catch_up(now, out);
        if !by.approves {
            return;
        }
        let Question::Call { agent, need, .. } = question else {
            if self.asking.take_if(|(open, _)| open == question).is_some() {
                self.settle(question, answer != Answer::No, now, out);
            }
            return;
        };
        let entry = self.table.agents.get_mut(agent);
        let job = self.jobs.get_mut(agent).filter(|job| job.asks(question));
        if let (Some(entry), Some(job)) = (entry, job) {
            let verdict = entry.answered(need, answer);
            job.answered(verdict, &mut Cx { now: now.mono, waits: &self.waits, out });
        }
        self.catch_up(now, out);
    }

    /// The runtime made the key that [`Act::MakeKey`] asked for. If it was asked twice, the last
    /// one counts, as the entry the user saw last.
    pub fn keyed(&mut self, agent: Route, key: KeyDigest, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        let Some(entry) = self.table.agents.get_mut(&agent) else {
            self.table.end(key);
            return;
        };
        if let Some(earlier) = entry.key.replace(key) {
            self.table.end(earlier);
            self.close(agent, now, out);
            self.catch_up(now, out);
        }
    }

    /// Ends an agent at once: its key, its connections and its calls. Nothing but a new yes of
    /// the user brings it back. `by` is the user, or `None` for a program.
    pub fn disconnect(&mut self, agent: Route, by: Option<User>, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        // The next question to connect it would not speak of a stop, so no program gets to ask it.
        let stopped = self.table.agents.get(&agent).is_some_and(|entry| entry.closed.is_some());
        self.table.barred |= stopped && by.is_none();
        self.end(agent, now, out);
    }

    /// The user opened the agent's row on the HUD: Eileen may ask for it again.
    pub fn row_opened(&mut self, agent: Route, _by: User, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        if let Some(entry) = self.table.agents.get_mut(&agent) {
            entry.denials = 0;
        }
    }

    /// A shim that brought this key opened a connection: which agent it is. A key that has lapsed
    /// lets nobody in, and that is all: the agent stays in the table for the user to see, and
    /// nothing is lost if it was the clock that was wrong.
    pub fn joined(
        &mut self,
        connection: Connection,
        key: &KeyDigest,
        now: Now,
        out: &mut Vec<Act>,
    ) -> Result<Route, NotJoined> {
        self.catch_up(now, out);
        let mut agents = self.table.agents.iter_mut();
        let Some((agent, entry)) = agents.find(|(_, entry)| entry.key.as_ref() == Some(key)) else {
            let ended = self.table.ended.contains(key);
            return Err(if ended { NotJoined::Ended } else { NotJoined::Unknown });
        };
        if entry.lapsed(now.wall, &self.waits) {
            return Err(NotJoined::Ended);
        }
        if self.connections.len() >= MAX_CONNECTIONS {
            return Err(NotJoined::Full);
        }
        entry.joined();
        self.connections.insert(connection, *agent);
        Ok(*agent)
    }

    /// A connection closed. Its calls get no answer, and what they started stops.
    pub fn left(&mut self, connection: Connection, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        self.connections.remove(&connection);
        self.take_back(|_, of| of == connection, now, out);
        self.catch_up(now, out);
    }

    /// An agent called. The call is answered within [`Waits::answer`] from now, unless its client
    /// takes it back first. Every call opens the agent's job, one that is refused too: a stop
    /// reaches the agents whose job is open, and an agent that keeps trying is at work.
    pub fn call(&mut self, call: Call, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        let agent = self.connections.get(&call.connection).copied();
        let entry = agent.and_then(|agent| self.table.agents.get_mut(&agent));
        let (Some(agent), Some(entry)) = (agent, entry) else {
            out.push(Act::Answer(call.id, Reply::Refused(Refusal::Ended)));
            return;
        };
        if entry.called(now.wall, &self.waits) {
            out.push(Act::FirstCall(agent, call.connection));
        }
        let job = self.jobs.entry(agent).or_insert_with(|| {
            out.push(Act::JobOpened(agent));
            entry.job_open = true;
            Job::new(agent, now.mono)
        });
        let refused = entry.refuses(&call.request);
        job.called(call, refused, &mut Cx { now: now.mono, waits: &self.waits, out });
    }

    /// The core found out what a call acts on and what it takes, as [`Act::LookUp`] asked for.
    /// That of a call which is over by now is of no use.
    pub fn found(&mut self, call: CallId, facts: &Facts, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        for (agent, job) in &mut self.jobs {
            let mut cx = Cx { now: now.mono, waits: &self.waits, out };
            let entry = self.table.agents.get_mut(agent);
            if entry.is_some_and(|entry| job.found(call, facts, entry, &mut cx)) {
                break;
            }
        }
        self.catch_up(now, out);
    }

    /// The client of an agent took a call back, because it gave up waiting or its own user
    /// stopped it. The call gets no answer, and what runs for it stops, if an earlier call started
    /// that too.
    pub fn taken_back(&mut self, call: CallId, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        self.take_back(|id, _| id == call, now, out);
        self.catch_up(now, out);
    }

    /// This call has the input lock that [`Act::Lock`] queued for.
    pub fn locked(&mut self, call: CallId, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        for job in self.jobs.values_mut() {
            job.locked(call, &mut Cx { now: now.mono, waits: &self.waits, out });
        }
    }

    /// What this call started is over, or it asks for what cannot be done, and the core has its
    /// result, which is let go at once if nobody can come for it. One that was done just before it
    /// could be cancelled counts, unless a call was told already that it was stopped.
    pub fn done(&mut self, call: CallId, now: Now, out: &mut Vec<Act>) {
        let mut cx = Cx { now: now.mono, waits: &self.waits, out };
        if !self.jobs.values_mut().any(|job| job.done(call, &mut cx)) {
            out.push(Act::Forget(call));
        }
        self.catch_up(now, out);
    }

    /// The user's stop: closes the tools to the agents it reaches, and tells them to stop. All
    /// of it comes out of this one step. A question about such an agent itself is over with a No,
    /// or a later yes would undo a stop that it does not speak of. The user hears what came of a
    /// stop by name. After a plain one, which may have been about something else, they hear only
    /// of an agent that is still there and was not reached, and only when that stop closed the
    /// tools to it.
    pub fn stop(&mut self, stop: Stop, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        let named = stop.agent.is_some();
        let reaches = |agent, has_job: bool| stop.agent.map_or(has_job, |named| named == agent);
        let about = |open: &Question| reaches(open.agent(), self.jobs.contains_key(&open.agent()));
        if let Some((question, _)) = self.asking.take_if(|(open, _)| about(open)) {
            out.push(Act::Withdraw(question.clone()));
            self.settle(&question, false, now, out);
        }
        for (&agent, entry) in &mut self.table.agents {
            let job = self.jobs.get_mut(&agent);
            if !reaches(agent, job.is_some()) {
                continue;
            }
            let aloud = if named {
                Aloud::Always
            } else if entry.closed.is_none() {
                Aloud::IfNotReached
            } else {
                Aloud::No
            };
            entry.stopped(named);
            let at_work = job.as_ref().is_some_and(|job| job.at_work(now.mono, &self.waits));
            if let Some(job) = job {
                let mut cx = Cx { now: now.mono, waits: &self.waits, out };
                job.close(Refusal::Stopped, &mut cx);
            }
            if stop.tells && (named || at_work) {
                let due = after(now.mono, self.waits.tell);
                self.tellings.tell((agent, aloud), &self.connections, due, out);
            }
        }
        self.catch_up(now, out);
    }

    /// This is what came of telling the agent behind a connection to stop.
    pub fn told(&mut self, connection: Connection, told: Told, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        self.tellings.told(connection, told);
        self.catch_up(now, out);
    }

    /// The user lets agents go on: with no name, those that a stop with no name closed the tools
    /// to; with a name, that one, whichever stop it was.
    pub fn go_on(&mut self, agent: Option<Route>, _by: User, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
        for (&name, entry) in &mut self.table.agents {
            if agent.map_or_else(|| entry.closed == Some(Closed::UntilContinue), |a| a == name) {
                entry.closed = None;
            }
        }
    }

    /// Acts on every wait that is over, as every other input does first.
    pub fn tick(&mut self, now: Now, out: &mut Vec<Act>) {
        self.catch_up(now, out);
    }

    /// The next instant at which [`Guests::tick`] has something to do, if no input comes first.
    #[must_use]
    pub fn next_deadline(&self) -> Option<MonoTime> {
        let asking = self.asking.iter().map(|(_, due)| *due);
        let jobs = self.jobs.values().filter_map(|job| job.next_deadline(&self.waits));
        asking.chain(jobs).chain(self.tellings.next_deadline()).min()
    }

    /// The same agents with every instant `ns` earlier, and none before zero. What they do next
    /// depends only on how long ago things were, so a search moves two states to one instant to
    /// tell whether they are the same.
    #[must_use]
    pub fn earlier_by(&self, ns: u64) -> Self {
        let mut earlier = self.clone();
        for agent in earlier.table.agents.values_mut() {
            agent.earlier_by(ns);
        }
        let asking = earlier.asking.iter_mut().map(|(_, due)| due);
        let jobs = earlier.jobs.values_mut().flat_map(Job::instants);
        for at in asking.chain(jobs).chain(earlier.tellings.instants()) {
            at.0 = at.0.saturating_sub(ns);
        }
        earlier
    }

    fn catch_up(&mut self, now: Now, out: &mut Vec<Act>) {
        if let Some((question, _)) = self.asking.take_if(|(_, due)| *due <= now.mono) {
            out.push(Act::Withdraw(question.clone()));
            self.settle(&question, false, now, out);
        }
        self.jobs.retain(|agent, job| {
            let Some(entry) = self.table.agents.get_mut(agent) else { return false };
            if job.tick(&mut Cx { now: now.mono, waits: &self.waits, out }) {
                entry.denied();
            }
            if job.idle(now.mono, &self.waits) {
                entry.job_open = false;
                out.push(Act::JobEnded(*agent));
            }
            entry.job_open
        });
        let (agents, connections) = (&self.table.agents, &self.connections);
        let closed = |agent| {
            agents.get(&agent).is_some_and(|entry| entry.closed.is_some())
                && connections.values().any(|of| *of == agent)
        };
        self.tellings.tick(now.mono, closed, out);
    }

    /// Opens a question about an agent itself, in the place of one that is open.
    fn ask(&mut self, question: Question, now: Now, out: &mut Vec<Act>) {
        let due = after(now.mono, self.waits.question);
        if let Some((open, _)) = self.asking.replace((question.clone(), due)) {
            out.push(Act::Withdraw(open));
        }
        out.push(Act::Ask(question));
    }

    /// A question about an agent itself is over: with a yes, or without.
    fn settle(&mut self, question: &Question, yes: bool, now: Now, out: &mut Vec<Act>) {
        match question {
            Question::Connect { agent, program, .. } if yes => {
                self.end(*agent, now, out);
                self.table.agents.insert(*agent, Agent::new(now.wall));
                self.table.barred &= *program;
                out.push(Act::MakeKey(*agent));
            }
            Question::Connect { .. } => self.table.barred = true,
            Question::Raise { agent } => {
                if let Some(entry) = self.table.agents.get_mut(agent).filter(|_| yes) {
                    entry.level = Level::SeeAndControl;
                    out.push(Act::ToolsChanged(*agent));
                }
            }
            Question::Call { .. } => {}
        }
    }

    fn take_back(
        &mut self,
        gone: impl Fn(CallId, Connection) -> bool,
        now: Now,
        out: &mut Vec<Act>,
    ) {
        for job in self.jobs.values_mut() {
            job.take_back(&gone, &mut Cx { now: now.mono, waits: &self.waits, out });
        }
    }

    /// Ends an agent, if it is connected. If it is being told to stop, the user still hears what
    /// comes of that.
    fn end(&mut self, agent: Route, now: Now, out: &mut Vec<Act>) {
        self.close(agent, now, out);
        let Some(entry) = self.table.agents.remove(&agent) else { return };
        if let Some(key) = entry.key {
            self.table.end(key);
        }
        let about_it = Question::Raise { agent };
        if let Some((open, _)) = self.asking.take_if(|(open, _)| *open == about_it) {
            out.push(Act::Withdraw(open));
        }
        if let Some(job) = self.jobs.remove(&agent) {
            job.end(out);
            out.push(Act::JobEnded(agent));
        }
    }

    /// Closes an agent's connections, with a refusal for every call that waits: the key they came
    /// with has ended.
    fn close(&mut self, agent: Route, now: Now, out: &mut Vec<Act>) {
        if let Some(job) = self.jobs.get_mut(&agent) {
            job.close(Refusal::Ended, &mut Cx { now: now.mono, waits: &self.waits, out });
        }
        self.connections.retain(|connection, of| {
            if *of == agent {
                out.push(Act::Close(*connection));
            }
            *of != agent
        });
    }
}

/// `ns` after `at`.
const fn after(at: MonoTime, ns: u64) -> MonoTime {
    MonoTime(at.0.saturating_add(ns))
}

#[cfg(test)]
mod tests;
