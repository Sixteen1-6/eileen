//! Outside agents that use Eileen's tools (BUILD.md sections 2.19 and 6.17): the real
//! [`eileen_core::guest::Guests`] among simulated agents, their user and the rest of the core,
//! with invariant 18 checked after every step.
//!
//! A `Bench` holds the machine and its watch, and an [`Event`] is what happens to them from
//! outside: the user speaks or answers, an agent calls or gives up, a tool is done. Two ways lead
//! through it:
//!
//! - [`explore`] takes a [`Scene`], a part of the rules with few agents and short waits, through
//!   every order of events until it meets no new state.
//! - [`run_seed`] lets agents with habits drawn from a seed call for years, all together, with the
//!   plan's waits and to the millisecond.
//!
//! Three things neither does, and the unit tests of the machine do: both clocks go at one pace
//! here, so none is ever wrong; no agent is allowed as many places as it can be; and of the ops
//! that the first level leaves out, one stands for all. And nobody turns the bypass mode on
//! (section 2.20), which the machine does not know yet.
//!
//! The core does not serve outside agents yet, so the world of `crate::world` has none in it.
//! Once `Core::step` does, they become one of the world's parts, with this one's rules and its
//! watch.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use eileen_contracts::ids::{CallId, ToolName};
use eileen_contracts::jobs::{Route, Tier, Toolset, TurnSource};
use eileen_contracts::tools::toolset_members;
use eileen_core::guest::{
    Act, Answer, Call, Connection, Facts, Given, Guests, KeyDigest, NotAsked, NotJoined, NotYet,
    Now, Question, Refusal, Reply, Request, Standing, Stop, Table, Told, User, Waits,
};

use crate::exhaustive::Fnv;
use crate::hash::TraceHash;
use crate::invariants::{GuestWatch, Limits, Violation};

mod faults;
mod search;
mod seeded;

pub use faults::Fault;
pub use search::{Counterexample, Explored, SCENES, Scene, explore};
pub use seeded::{Broken, Seeded, TURNS, run_seed};

/// The assistant's own name, which no agent gets.
pub(crate) const OWN_NAME: &str = "Eileen";

const NS_PER_MS: u64 = 1_000_000;

const DENIED: Reply = Reply::Refused(Refusal::Denied);

/// What happens to the agents, from outside the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A deadline of the machine's has come.
    Tick,
    /// Eileen starts again, with the table it kept.
    Restart,
    /// Someone asks to connect an agent.
    Connect(TurnSource, Route),
    /// Someone asks to raise an agent.
    Raise(TurnSource, Route),
    /// Someone answers a question, which may be gone by now.
    Answer(TurnSource, Question, Answer),
    /// A key was made for an agent.
    Key(Route, KeyDigest),
    /// Someone disconnects an agent.
    Disconnect(TurnSource, Route),
    /// Someone opens an agent's row on the HUD.
    OpensRow(TurnSource, Route),
    /// Someone says "stop", or stops one agent.
    Stop(TurnSource, Option<Route>, Given),
    /// Someone says "continue", or lets one agent go on.
    GoOn(TurnSource, Option<Route>),
    /// This is what came of telling the agent behind a connection to stop.
    Told(Connection, Told),
    /// A program joins with a key.
    Joins(Connection, KeyDigest),
    /// It closes its connection.
    Leaves(Connection),
    /// It calls. If the core has the facts at once, it finds them in the same step.
    Calls(Call, Option<Facts>),
    /// It waits for a call no longer.
    TakesBack(CallId),
    /// The core found out what a call is about.
    Found(CallId, Facts),
    /// The input lock is this call's.
    LockComes(CallId),
    /// What this call started is done, or there is nothing for it to act on.
    Done(CallId),
}

/// What the machine says to an event at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Nothing.
    Nothing,
    /// Whether the user is asked.
    Asked(Result<(), NotAsked>),
    /// Which agent it is.
    Joined(Result<Route, NotJoined>),
}

/// One step of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// So many milliseconds pass.
    Pass(u64),
    /// This happens.
    On(Event),
}

/// What a simulated agent calls for, with what that turns out to be about. The same call can be
/// about something else each time, so some wants differ in nothing the agent says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Want {
    /// The next track, which needs nothing.
    NextTrack,
    /// To open the page on this site, which can be one that does something when it opens.
    Page(u8, Tier),
    /// The same page with the tool for links, which asks for the scheme.
    PageAsLink(u8),
    /// To follow a link of this scheme.
    Link(u8),
    /// To render over a file, which is asked about each time.
    Render,
    /// To change the grade in the same app, which only the second level has.
    Grade,
    /// To bring a window forward, which needs the input lock.
    Focus,
    /// To close the window in front, which is asked about each time and needs the input lock.
    /// This one is in front now.
    Close(u8),
    /// To move what is in front, which takes the user's consent to the app. It is this app now,
    /// and how easily it is undone and whether it takes the input lock depends on what is there.
    Move(u8, Tier, bool),
    /// Whichever tool of Eileen's this is.
    Tool(u8),
    /// To click, which only the second level has.
    Click,
    /// What is refused to every agent.
    Blocked,
}

/// Every tool of Eileen's, some more than once.
fn tools() -> impl Iterator<Item = &'static str> + Clone {
    let sets = [
        Toolset::Brain,
        Toolset::Act,
        Toolset::Worker,
        Toolset::Desktop,
        Toolset::Apps,
        Toolset::Learn,
        Toolset::Session,
        Toolset::Mesh,
        Toolset::Dev,
    ];
    sets.into_iter().flat_map(toolset_members).copied()
}

impl Want {
    /// What the agent says.
    fn request(self) -> Option<Request> {
        let (tool, op, args) = match self {
            Self::NextTrack | Self::Blocked => ("apps_media", "next", String::new()),
            Self::Page(site, _) => ("apps_open_url", "", format!("https://{site}.example/")),
            Self::PageAsLink(site) => ("apps_open_uri", "", format!("https://{site}.example/")),
            Self::Link(scheme) => ("apps_open_uri", "", format!("app{scheme}:")),
            Self::Render => ("apps_resolve", "render_start", String::new()),
            Self::Grade => ("apps_resolve", "apply_drx", String::new()),
            Self::Focus => ("desktop_window", "focus", String::new()),
            Self::Close(_) => ("desktop_window", "close", String::new()),
            Self::Move(..) => ("desktop_window", "move", String::new()),
            Self::Tool(n) => (tools().cycle().nth(usize::from(n))?, "", String::new()),
            Self::Click => ("desktop_click", "", String::new()),
        };
        Some(Request { tool: ToolName::new(tool).ok()?, op: op.to_owned(), args })
    }

    /// What the core finds out about it.
    fn facts(self) -> Facts {
        let app = |n| Standing::App(format!("app{n}"));
        let site = |n| Standing::Site(format!("{n}.example"));
        let scheme = |name: String| Standing::Scheme(name);
        let (target, tier, standing, input) = match self {
            Self::NextTrack | Self::Grade => (String::new(), Tier::Reversible, None, false),
            Self::Page(n, tier) => (n.to_string(), tier, Some(site(n)), false),
            Self::PageAsLink(n) => {
                (n.to_string(), Tier::Reversible, Some(scheme("https".to_owned())), false)
            }
            Self::Link(n) => {
                (n.to_string(), Tier::Reversible, Some(scheme(format!("app{n}"))), false)
            }
            Self::Render => (String::new(), Tier::Consequential, None, false),
            Self::Close(window) => (window.to_string(), Tier::Consequential, None, true),
            Self::Move(n, tier, input) => ("in front".to_owned(), tier, Some(app(n)), input),
            Self::Tool(_) => (String::new(), Tier::Observe, None, false),
            Self::Focus | Self::Click => (String::new(), Tier::Reversible, None, true),
            Self::Blocked => (String::new(), Tier::Blocked, None, false),
        };
        Facts { target, tier, standing, input }
    }

    /// A call for it, with the facts if the core has them `at_once`.
    fn call(self, id: CallId, connection: Connection, at_once: bool) -> Option<Event> {
        let call = Call { id, connection, request: self.request()? };
        Some(Event::Calls(call, at_once.then(|| self.facts())))
    }
}

/// Something a run can reach. A search that covers what it claims to has reached them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fact {
    /// A call got the result of what it started itself.
    Result,
    /// A call got the result of what an earlier one like it started.
    PickedUp,
    /// A call was told that there is nothing for it to act on.
    NothingThere,
    /// A call was told this, and no result.
    Answered(Reply),
    /// A call started what the user had allowed after an earlier one like it was answered.
    AllowedBefore,
    /// A call that came in time for something got it when that was long over.
    InTime,
    /// Something that Eileen had stopped turned out to be done.
    DoneAfterAll,
    /// Something that ran was cancelled.
    Cancelled,
    /// A result was let go.
    Forgotten,
    /// The user was not asked about an agent.
    NotAsked(NotAsked),
    /// A program with a key was not let in.
    NotJoined(NotJoined),
    /// An agent called for the first time.
    FirstCall,
    /// An agent was raised.
    Raised,
    /// A connection was closed, because its key ended.
    Closed,
    /// A job ended.
    JobEnded,
    /// The user was told this of a stop.
    CameOf(Told),
}

/// Every fact there is.
#[must_use]
pub fn facts() -> BTreeSet<Fact> {
    let answers = [
        Reply::StillRunning,
        Reply::NotYet(NotYet::Facts),
        Reply::NotYet(NotYet::Answer),
        Reply::NotYet(NotYet::Input),
        Reply::NotYet(NotYet::MadeAgain),
    ];
    let refusals = [
        Refusal::Ended,
        Refusal::Stopped,
        Refusal::Level,
        Refusal::Never,
        Refusal::Denied,
        Refusal::NoAnswer,
        Refusal::AskedEnough,
        Refusal::Asking,
        Refusal::Full,
        Refusal::TookTooLong,
        Refusal::CutOff,
    ];
    let not_asked = [
        NotAsked::OwnName,
        NotAsked::Full,
        NotAsked::Barred,
        NotAsked::Open,
        NotAsked::NoAgent,
        NotAsked::Raised,
    ];
    let not_joined = [NotJoined::Ended, NotJoined::Unknown, NotJoined::Full];
    let told = [Told::Stopped, Told::NotSeenToStop, Told::NotReached];
    let others = [
        Fact::Result,
        Fact::PickedUp,
        Fact::NothingThere,
        Fact::AllowedBefore,
        Fact::InTime,
        Fact::DoneAfterAll,
        Fact::Cancelled,
        Fact::Forgotten,
        Fact::FirstCall,
        Fact::Raised,
        Fact::Closed,
        Fact::JobEnded,
    ];
    let answers = answers.into_iter().chain(refusals.map(Reply::Refused)).map(Fact::Answered);
    let about_agents =
        not_asked.map(Fact::NotAsked).into_iter().chain(not_joined.map(Fact::NotJoined));
    answers.chain(about_agents).chain(told.map(Fact::CameOf)).chain(others).collect()
}

/// The machine, its watch and what the rest of the core does for them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Bench {
    guests: Guests,
    watch: GuestWatch,
    /// The agents that a key is being made for.
    keys: Vec<Route>,
    now: Now,
    /// The clock stands still, and what has happened moves away from it instead, so states that
    /// differ only in when they came about are one.
    still: bool,
    waits: Waits,
    fault: Fault,
}

impl Bench {
    /// No agent is connected.
    fn new(waits: Waits, limits: Limits, now: Now, fault: Fault) -> Self {
        let waits = fault.waits(waits);
        let guests = Guests::restore(Table::default(), waits, now.mono);
        let watch = GuestWatch::new(limits);
        Self { guests, watch, keys: Vec::new(), now, still: true, waits, fault }
    }

    /// How long until a deadline of the machine's, ms.
    fn wakes(&self) -> Option<u64> {
        let at = self.guests.next_deadline()?;
        Some(at.0.saturating_sub(self.now.mono.0) / NS_PER_MS)
    }

    /// Takes a step, and returns what the machine asked for and what that reached, or how it broke
    /// the invariant.
    fn apply(&mut self, step: &Step) -> Result<(Vec<Act>, Vec<Fact>), Violation> {
        match step {
            Step::Pass(ms) => {
                self.pass(*ms);
                Ok((Vec::new(), Vec::new()))
            }
            Step::On(event) => self.event(event),
        }
    }

    fn pass(&mut self, ms: u64) {
        let ns = ms.saturating_mul(NS_PER_MS);
        if self.still {
            self.guests = self.guests.earlier_by(ns);
        } else {
            self.now.mono.0 = self.now.mono.0.saturating_add(ns);
            self.now.wall.0 = self.now.wall.0.saturating_add_unsigned(ns / 1_000);
        }
        self.watch.pass(ms);
    }

    fn event(&mut self, event: &Event) -> Result<(Vec<Act>, Vec<Fact>), Violation> {
        let (mut out, mut reached) = self.happens(event)?;
        if let Event::Calls(call, Some(facts)) = event
            && out.contains(&Act::LookUp(call.id))
        {
            let found = self.happens(&Event::Found(call.id, facts.clone()))?;
            out.extend(found.0);
            reached.extend(found.1);
        }
        Ok((out, reached))
    }

    fn happens(&mut self, event: &Event) -> Result<(Vec<Act>, Vec<Fact>), Violation> {
        if *event == Event::Restart && !self.still {
            self.now.mono.0 = 0;
        }
        let nothing_there =
            matches!(event, Event::Done(call) if self.watch.arrived().contains(call));
        let stopped = matches!(event, Event::Done(call) if self.watch.stopped().contains(call));
        let in_time = matches!(event, Event::Found(call, _) if self.watch.is_held_for(*call));
        let mut out = Vec::new();
        let outcome = self.machine(event, &mut out);
        self.watch.event(event, outcome)?;
        for act in &out {
            self.watch.act(act)?;
        }
        self.watch.settled(self.guests.table(), self.now, self.wakes())?;
        if let Event::Key(agent, _) = event {
            let made = self.keys.iter().position(|waits| waits == agent);
            made.map(|at| self.keys.remove(at));
        }
        for act in &out {
            if let Act::MakeKey(agent) = act {
                self.keys.push(*agent);
            }
        }
        let mut reached = reached(event, outcome, &out);
        if nothing_there {
            reached.retain(|fact| *fact != Fact::Result);
            reached.push(Fact::NothingThere);
        }
        reached.extend(stopped.then_some(Fact::DoneAfterAll));
        let got = [Fact::PickedUp, Fact::AllowedBefore, Fact::Answered(DENIED)];
        let got = got.iter().any(|fact| reached.contains(fact));
        reached.extend((in_time && got).then_some(Fact::InTime));
        Ok((out, reached))
    }

    /// Gives an event to the machine, altered by the fault.
    fn machine(&mut self, event: &Event, out: &mut Vec<Act>) -> Outcome {
        if self.fault == Fault::LosesLateResults {
            self.guests.tick(self.now, out);
        }
        let heard = self.fault.hears(event, &self.guests);
        let mut outcome = if self.fault == Fault::NoDeadlines && heard == Event::Tick {
            Outcome::Nothing
        } else {
            hears(&mut self.guests, &heard, self.now, out)
        };
        if heard == Event::Restart {
            let table = self.fault.keeps(self.guests.table().clone());
            self.guests = Guests::restore(table, self.waits, self.now.mono);
        }
        self.fault.asks_for(event, &self.watch, &self.guests, &mut outcome, out);
        outcome
    }

    /// A key of the state: two states with one key go on alike.
    fn key(&self) -> u64 {
        let mut hasher = Fnv(TraceHash::default());
        self.hash(&mut hasher);
        hasher.finish()
    }
}

/// Gives an event to the machine. A command that is not the user's reaches the core, and that is
/// all it does.
fn hears(guests: &mut Guests, event: &Event, now: Now, out: &mut Vec<Act>) -> Outcome {
    match event {
        Event::Tick => guests.tick(now, out),
        // The bench does this one.
        Event::Restart => {}
        Event::Connect(by, agent) => {
            return Outcome::Asked(guests.connect(*agent, User::behind(by), OWN_NAME, now, out));
        }
        Event::Joins(connection, key) => {
            return Outcome::Joined(guests.joined(*connection, key, now, out));
        }
        Event::Key(agent, key) => guests.keyed(*agent, *key, now, out),
        Event::Disconnect(by, agent) => guests.disconnect(*agent, User::behind(by), now, out),
        Event::Told(connection, told) => guests.told(*connection, *told, now, out),
        Event::Leaves(connection) => guests.left(*connection, now, out),
        Event::Calls(call, _) => guests.call(call.clone(), now, out),
        Event::TakesBack(id) => guests.taken_back(*id, now, out),
        Event::Found(id, facts) => guests.found(*id, facts, now, out),
        Event::LockComes(id) => guests.locked(*id, now, out),
        Event::Done(id) => guests.done(*id, now, out),
        Event::Answer(by, ..)
        | Event::Raise(by, _)
        | Event::OpensRow(by, _)
        | Event::Stop(by, ..)
        | Event::GoOn(by, _) => {
            let Some(user) = User::behind(by) else {
                guests.tick(now, out);
                return Outcome::Nothing;
            };
            return commands(guests, event, user, now, out);
        }
    }
    Outcome::Nothing
}

/// Gives what the user says to the machine.
fn commands(
    guests: &mut Guests,
    event: &Event,
    user: User,
    now: Now,
    out: &mut Vec<Act>,
) -> Outcome {
    if let Event::Raise(_, agent) = event {
        return Outcome::Asked(guests.raise(*agent, user, now, out));
    }
    if let Event::Answer(_, question, answer) = event {
        guests.answer(question, *answer, user, now, out);
    }
    if let Event::OpensRow(_, agent) = event {
        guests.row_opened(*agent, user, now, out);
    }
    if let Event::Stop(_, agent, given) = event {
        let all = || Stop::everything(user, *given);
        guests.stop(agent.map_or_else(all, |agent| Stop::agent(user, agent)), now, out);
    }
    if let Event::GoOn(_, agent) = event {
        guests.go_on(*agent, user, now, out);
    }
    Outcome::Nothing
}

/// What a step reached.
fn reached(event: &Event, outcome: Outcome, out: &[Act]) -> Vec<Fact> {
    let mut facts = Vec::new();
    match outcome {
        Outcome::Asked(Err(why)) => facts.push(Fact::NotAsked(why)),
        Outcome::Joined(Err(why)) => facts.push(Fact::NotJoined(why)),
        Outcome::Nothing | Outcome::Asked(Ok(())) | Outcome::Joined(Ok(_)) => {}
    }
    if let Event::Found(call, about) = event
        && about.tier == Tier::Consequential
        && out.iter().any(|act| matches!(act, Act::Run(id) | Act::Lock(id) if id == call))
    {
        facts.push(Fact::AllowedBefore);
    }
    facts.extend(out.iter().filter_map(|act| match act {
        Act::Answer(call, Reply::Result(run)) if call == run => Some(Fact::Result),
        Act::Answer(_, Reply::Result(_)) => Some(Fact::PickedUp),
        Act::Answer(_, reply) => Some(Fact::Answered(*reply)),
        Act::Cancel(_) => Some(Fact::Cancelled),
        Act::Forget(_) => Some(Fact::Forgotten),
        Act::FirstCall(..) => Some(Fact::FirstCall),
        Act::ToolsChanged(_) => Some(Fact::Raised),
        Act::Close(_) => Some(Fact::Closed),
        Act::JobEnded(_) => Some(Fact::JobEnded),
        Act::CameOf { told, .. } => Some(Fact::CameOf(*told)),
        Act::Ask(_)
        | Act::Withdraw(_)
        | Act::MakeKey(_)
        | Act::JobOpened(_)
        | Act::LookUp(_)
        | Act::Lock(_)
        | Act::Unlock(_)
        | Act::Run(_)
        | Act::Tell(_) => None,
    }));
    facts
}

/// The assistant's own name, as an agent's.
fn own_name() -> Option<Route> {
    Route::new(&OWN_NAME.to_lowercase()).ok()
}

/// The id of the `n`th call.
fn id(n: u64) -> CallId {
    CallId::from_parts(n, u128::from(n))
}

/// The digest of the `n`th key.
const fn key(n: u8) -> KeyDigest {
    KeyDigest([n; 32])
}
