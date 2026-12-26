//! A computer that runs agents for the computer it joined (BUILD.md section 6.13, stage S2).
//! [`Host`] keeps the book of them ([`Agents`]), and starts and drives their sessions.
//! [`crate::serve::Node`] brings it the requests of the other computer, and tells what happens.
//!
//! - **Any AI plugs in** as a [`SessionStarter`]: one future for each agent. Nothing here names a
//!   vendor, and this crate does not depend on the harness (decision D96).
//! - **An agent outlives the connection.** Its sessions do not know that computers come and go;
//!   whoever returns reads on from the last entry it has.
//! - **Every agent that starts ends once**, also when its session panics or does not stop when
//!   asked: then its future is dropped after [`STOP_DEADLINE`]. Once it was stopped it is told
//!   nothing more, not even what it was sent before.
//! - **An agent asks for a permission only where somebody can give it.** The computer that started
//!   it says in its greeting whether it does ([`can`]). One that does not is not asked, so that no
//!   agent waits for nothing ([`CannotAsk`]).
//! - **A session knows whether the bypass mode covers its agent** ([`Session::covered`]), and hears
//!   when that changes ([`Told::Mode`]). That is what this computer shows. Each yes still comes
//!   from home, and one that a session hears only once the mode is over is a no.
//!
//! # Prior art
//!
//! Paseo's agent manager (bc15df2), where a provider hands over a session object with a method for
//! each act. Different here: a session is one future, so dropping it is enough to end it, and
//! nothing of it can be left running that the book calls ended.

#[cfg(test)]
pub(crate) mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::future::poll_fn;
use std::num::NonZeroUsize;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, AgentInputId, BypassId, WallTime};
use eileen_contracts::mesh::{
    AgentEnd, AgentEntry, AgentEvent, AgentNews, Bypass, PermitAnswer, PermitBy, PermitEnd,
    QuestionPart, RouteOffer, StartAgent, Want, WantCovers, WantNeed, can, name,
};
use eileen_rt::channel::{self, Receiver, Sender, TrySendError};
use eileen_rt::task::panic_message;
use eileen_stdx::clock::Clock;
use thiserror::Error;
use tokio::sync::futures::Notified;
use tokio::sync::{Notify, broadcast, oneshot};
use tokio::time::timeout;

use crate::agents::{Agents, Labelled, Modes, Order, is_within};
use crate::elapsed::Elapsed;
pub use crate::mode::Covered;
use crate::node::{BUSY, Body, MachineId, Peer, Refusal, RunId};

/// How long a session may take to end once it was told to.
pub const STOP_DEADLINE: Duration = Duration::from_secs(10);
/// What an agent hears beside a no that was a yes by the bypass mode before.
const MODE_OVER: &str = "The bypass mode ended before this could run.";
/// What it hears when the mode covers it still, for all that this computer knows.
const TOO_LATE: &str =
    "This was allowed, but the yes came too late, so it did not run. Try it again.";
/// How long a yes by the bypass mode counts here. Its home may turn the mode off while the link is
/// cut or while this computer sleeps, and could not say so.
const MODE_YES_LASTS: Duration = Duration::from_secs(5);
/// How long [`Host::close`] waits for the sessions: their own deadline, and the time to drop them.
pub const HOST_CLOSE_DEADLINE: Duration = Duration::from_secs(12);
/// The most orders that wait for one session. One that leaves this many is stuck, and is ended.
pub const MAX_ORDERS: NonZeroUsize = NonZeroUsize::new(64).unwrap();
/// The most entries that wait for a slow connection before it is cut.
pub(crate) const MAX_NEWS: NonZeroUsize = NonZeroUsize::new(1024).unwrap();

/// One agent at work. It ends with why the agent is gone, and dropping it ends the agent's program
/// at once.
pub type Running = Pin<Box<dyn Future<Output = AgentEnd> + Send>>;

/// What starts agents on this computer. `eileen-cli` makes one over `eileen-harness`.
pub trait SessionStarter: Send + Sync {
    /// The routes that can start now.
    fn offers(&self) -> Vec<RouteOffer>;

    /// Runs one agent from its first task to its end. It reports [`AgentEvent::Started`] once the
    /// program is ready, and ends when [`Session::next`] gives nothing more. Wait for that during a
    /// turn too, or an interrupt and a stop are heard only after it.
    ///
    /// It must never block its thread: that stops whatever else waits on the same one, a home's
    /// connection perhaps, and nothing here can end it.
    ///
    /// Each message, the first task among them, gets a turn of its own, in order, and one
    /// [`AgentEvent::TurnEnded`]. A home that waits is told that the agent is idle only once every
    /// message it sent has had its turn, so report no end of a turn that no message began.
    fn run(&self, start: StartAgent, session: Session) -> Running;
}

/// What a session is told while it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    /// One more message.
    Message(AgentInputId, String),
    /// The answers to the question [`Session::ask`] gave this number.
    Answer(u64, Vec<String>),
    /// The answer to the want [`Session::want`] gave this number.
    Permit {
        /// That number.
        request: u64,
        /// What the agent may do: make this one call, or the same one again until it ends. `None`
        /// for a no, and for a yes by the bypass mode that comes too late: the mode was over before
        /// [`Session::next`] gave it, or the yes had waited for that for more than five seconds.
        allowed: Option<WantCovers>,
        /// Who said so.
        by: PermitBy,
        /// What to tell the agent beside it.
        words: Option<String>,
    },
    /// End the turn, and stay.
    Interrupt,
    /// The bypass mode covers the agent from now on, or it does no longer.
    Mode(Covered),
}

/// Why an agent cannot ask for a permission. It then has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CannotAsk {
    /// The computer that started it does not answer such requests, or the [`Want`] says of nothing
    /// that it would be enough.
    #[error("nobody can give a permission on the computer that started this agent")]
    Nobody,
    /// Only the bypass mode allows this, which the Eileen of that computer does not know.
    #[error("the computer that started this agent does not know the bypass mode")]
    NoBypass,
    /// It is past the limits of a [`Want`], so no person could read it.
    #[error("this is too long for a person to read")]
    TooLong,
    /// [`MAX_OPEN_WANTS`](crate::agents::MAX_OPEN_WANTS) of its requests are open.
    #[error("too many requests of this agent are open")]
    TooMany,
    /// The agent has ended, or is being ended.
    #[error("this agent is being ended")]
    Ended,
}

/// A session's line to its host.
#[derive(Debug)]
pub struct Session {
    host: Host,
    agent: AgentId,
    told: Receiver<Passed>,
    /// Whether the bypass mode covers it, as far as it knows.
    covered: bool,
}

impl Session {
    /// The next thing the agent is told. `None` when it must end. Dropping the future loses
    /// nothing.
    pub async fn next(&mut self) -> Option<Told> {
        loop {
            // Made before the look, so that a change between the two is not missed.
            let changed = self.host.changed();
            let covered = self.host.book().agents.covered(self.agent);
            let before = std::mem::replace(&mut self.covered, covered != Covered::No);
            if before != self.covered && !self.told.is_closed() {
                return Some(Told::Mode(covered));
            }
            tokio::select! {
                biased;
                passed = self.told.recv() => {
                    // What it was told before still waits here, and an agent that must end begins
                    // nothing.
                    let passed = passed.filter(|_| !self.told.is_closed())?;
                    return Some(self.host.still(self.agent, passed));
                }
                () = changed => {}
            }
        }
    }

    /// Whether the bypass mode covers the agent now, and for how long yet. Look at it when the
    /// program starts: [`Told::Mode`] says when it begins or is over after the last look.
    #[must_use]
    pub fn covered(&mut self) -> Covered {
        let covered = self.host.book().agents.covered(self.agent);
        self.covered = covered != Covered::No;
        covered
    }

    /// Reports what the agent did. The host itself records what the agent was told, which questions
    /// were answered and that it ended, so those are passed over here. So are a want and its end,
    /// for which there are [`Session::want`] and [`Session::give_up`].
    pub fn report(&self, event: AgentEvent) {
        let hosts_own = matches!(
            event,
            AgentEvent::Told { .. }
                | AgentEvent::Ended { .. }
                | AgentEvent::Settled { answered: true, .. }
                | AgentEvent::Wants(_)
                | AgentEvent::Permitted { .. }
        );
        if !hosts_own {
            self.host.record(self.agent, event);
        }
    }

    /// Asks the person something, and gives the number its answer comes under
    /// ([`Told::Answer`]). `None` when nobody will answer: the agent has ended, or
    /// [`MAX_OPEN_QUESTIONS`](crate::agents::MAX_OPEN_QUESTIONS) of its questions are open.
    #[must_use]
    pub fn ask(&self, parts: Vec<QuestionPart>) -> Option<u64> {
        self.host.record(self.agent, AgentEvent::Asked { parts })
    }

    /// Asks for a permission, and gives the number its answer comes under ([`Told::Permit`]). It is
    /// open until then, or until the session [gives it up](Session::give_up).
    pub fn want(&self, want: Want) -> Result<u64, CannotAsk> {
        self.host.want(self.agent, want)
    }

    /// Gives up the want of this number: its time is over ([`PermitEnd::Expired`]), or nothing waits
    /// for it any more ([`PermitEnd::Withdrawn`]). Says whether that counted. If not, somebody
    /// answered it just before, and that is what the person and the entries know. The answer is on
    /// its way ([`Told::Permit`]), so take that one.
    #[must_use = "the answer may have come first"]
    pub fn give_up(&self, request: u64, how: PermitEnd) -> bool {
        let sessions_own = matches!(how, PermitEnd::Expired | PermitEnd::Withdrawn);
        let ends = AgentEvent::Permitted { request, how };
        sessions_own && self.host.record(self.agent, ends).is_some()
    }
}

/// What waits for a session to take it.
#[derive(Debug)]
struct Passed {
    told: Told,
    /// When it was passed on, awake or asleep since the host began.
    at: Duration,
}

/// A session that runs, as the host holds it. Dropping `told` tells it to end.
struct Live {
    told: Sender<Passed>,
    stop: oneshot::Sender<AgentEnd>,
}

/// What a home said in its last greeting.
#[derive(Debug)]
struct Home {
    run: RunId,
    /// [`can::PERMITS`].
    permits: bool,
    /// [`can::BYPASS`].
    bypass: bool,
}

struct Book {
    agents: Agents,
    live: BTreeMap<AgentId, Live>,
    /// By the ids of the homes. There are only as many as a person ever paired.
    homes: BTreeMap<MachineId, Home>,
    /// Counts how long the bypass mode is on.
    elapsed: Elapsed,
    /// No agent starts any more.
    closed: bool,
    /// What the connected homes hear. `None` once nothing more can happen.
    news: Option<broadcast::Sender<AgentNews>>,
}

impl Book {
    /// Records what an agent did, and tells every connected home. Both under the one lock, so that
    /// each home hears the entries in the order of their numbers. Gives the last one's.
    fn record(&mut self, agent: AgentId, event: AgentEvent, now: WallTime) -> Option<u64> {
        let entries = self.agents.record(agent, event, now);
        let last = entries.last().map(|entry| entry.seq);
        self.tell(agent, entries);
        last
    }

    /// Tells every connected home.
    fn tell(&self, agent: AgentId, entries: Vec<AgentEntry>) {
        let Some(news) = &self.news else { return };
        for entry in entries {
            // Nobody may be connected.
            let _unheard = news.send(AgentNews { agent, entry });
        }
    }
}

struct Shared {
    starter: Box<dyn SessionStarter>,
    clock: Arc<dyn Clock>,
    book: Mutex<Book>,
    /// Told each time an agent ends or the bypass mode changes, and once this host has closed.
    changed: Notify,
}

/// The agents this computer runs. A clone is the same host.
#[derive(Clone)]
pub struct Host(Arc<Shared>);

impl fmt::Debug for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Host").field("running", &self.book().agents.running()).finish()
    }
}

impl Host {
    /// A host with no agents.
    #[must_use]
    pub fn new(starter: Box<dyn SessionStarter>, clock: Arc<dyn Clock>) -> Self {
        let news = Some(channel::broadcast(MAX_NEWS).0);
        let (agents, live, homes) = (Agents::default(), BTreeMap::new(), BTreeMap::new());
        let elapsed = Elapsed::start();
        let book = Mutex::new(Book { agents, live, homes, elapsed, closed: false, news });
        Self(Arc::new(Shared { starter, clock, book, changed: Notify::new() }))
    }

    /// What the agents do from now on. A receiver that falls behind misses the oldest, and is told
    /// so. It ends once the host has closed and nothing more can happen.
    #[must_use]
    pub fn news(&self) -> broadcast::Receiver<AgentNews> {
        let book = self.book();
        // The receiver of a channel that has no sender ends at once.
        book.news
            .as_ref()
            .map_or_else(|| channel::broadcast(MAX_NEWS).1, broadcast::Sender::subscribe)
    }

    /// A home greeted, which says what it can do. Another run of it knows nothing of what the one
    /// before said of the bypass mode, so that counts no more.
    pub(crate) fn greeted(&self, home: &Peer) {
        let can = |what| home.can(what).is_some();
        let (permits, bypass) = (can(can::PERMITS), can(can::BYPASS));
        let says = Home { run: home.run.clone(), permits, bypass };
        let before = self.book().homes.insert(home.machine.clone(), says);
        if before.is_some_and(|before| before.run != home.run) {
            self.modes(|modes| modes.keep(|other| *other != home.machine));
        }
    }

    /// Only these are this computer's homes from now on. Nothing is left of what others said.
    pub(crate) fn keep_homes(&self, homes: impl Fn(&MachineId) -> bool) {
        self.book().homes.retain(|home, _| homes(home));
        self.modes(|modes| modes.keep(homes));
    }

    /// Does this with what the homes said of the bypass mode, and has everybody look at it whom it
    /// is for: the sessions, the links to the homes, and whoever shows it.
    pub(crate) fn modes<T>(&self, act: impl FnOnce(&mut Modes) -> T) -> T {
        let done = act(&mut self.book().agents.modes);
        self.0.changed.notify_waiters();
        done
    }

    /// The bypass modes that are to be shown here: whose each is, and its only agent.
    pub(crate) fn shown(&self) -> Vec<(MachineId, Bypass, Option<Labelled>)> {
        self.book().agents.shown()
    }

    /// Ends once an agent has ended or the bypass mode changed, from this call on.
    pub(crate) fn changed(&self) -> Notified<'_> {
        self.0.changed.notified()
    }

    /// What an agent is told of `told`, which waited for its session since then. A yes by the bypass
    /// mode is none any more unless the mode covers the agent still, and after [`MODE_YES_LASTS`].
    fn still(&self, agent: AgentId, Passed { told, at }: Passed) -> Told {
        let Told::Permit { request, allowed: Some(_), by: PermitBy::Bypass, .. } = told else {
            return told;
        };
        let now = self.0.clock.wall();
        let mut book = self.book();
        let waited = book.elapsed.now().saturating_sub(at);
        let (how, why) = if book.agents.covered(agent) == Covered::No {
            (PermitEnd::Denied, MODE_OVER)
        } else if waited > MODE_YES_LASTS {
            (PermitEnd::Expired, TOO_LATE)
        } else {
            return told;
        };
        let news = book.agents.take_back(agent, request, how, now);
        book.tell(agent, news);
        drop(book);
        let (by, words) = (PermitBy::Bypass, Some(why.to_owned()));
        Told::Permit { request, allowed: None, by, words }
    }

    /// Waits until whoever sits here can read all that `home` has on here. Gives what that is.
    pub(crate) async fn mode_shown(&self, home: &MachineId) -> Vec<Bypass> {
        loop {
            // Made before the look, so that a change between the two is not missed.
            let changed = self.changed();
            let shown = self.book().agents.modes.answer(home);
            if let Some(shown) = shown {
                return shown;
            }
            changed.await;
        }
    }

    /// Waits until one that `home` turned on has ended here of which it has not heard. It counts as
    /// heard from then on.
    pub(crate) async fn mode_ended(&self, home: &MachineId) -> BypassId {
        loop {
            // Made before the look, so that an end between the two is not missed.
            let changed = self.changed();
            let ended = self.book().agents.modes.unheard(home);
            if let Some(ended) = ended {
                return ended;
            }
            changed.await;
        }
    }

    /// Settles one request of nobody's, and does what it orders. An agent that it starts has no
    /// home, so nobody can permit it anything.
    pub fn ask(&self, asked: &str, with: Body) -> Result<Body, Refusal> {
        self.ask_by(None, asked, with)
    }

    /// Settles one request of the computer `from`, and does what it orders. The answer to
    /// `agent.mode` has what is shown now, and [`Host::mode_shown`] waits for the rest.
    pub(crate) fn ask_by(
        &self,
        from: Option<&MachineId>,
        asked: &str,
        with: Body,
    ) -> Result<Body, Refusal> {
        // Nothing that goes wrong with finding out what can start keeps anybody from stopping.
        let starts = matches!(asked, name::LIST | name::START);
        let offers = if starts { self.offers() } else { Vec::new() };
        let mut book = self.book();
        if book.closed && !book.agents.did(asked, &with) {
            return Err(Refusal::new(BUSY, "Eileen is closing on this computer"));
        }
        // One that was forgotten just now has no say in the bypass mode any more.
        let from = from.filter(|home| asked != name::MODE || book.homes.contains_key(*home));
        let settled = book.agents.ask(from, asked, with, &offers, self.0.clock.wall())?;
        let subject = settled.order.as_ref().map(Order::agent);
        // Told and carried out under the one lock, so that both happen in the order they are
        // numbered in.
        if let Some(agent) = subject {
            book.tell(agent, settled.news);
        }
        match settled.order {
            Some(Order::Start(start)) => self.start(&mut book, start),
            Some(Order::Tell(tell)) => {
                pass(&mut book, tell.agent, Told::Message(tell.input, tell.text));
            }
            Some(Order::Answer(answer)) => {
                let told = Told::Answer(answer.question, answer.answers);
                pass(&mut book, answer.agent, told);
            }
            Some(Order::Permit(permit)) => {
                let allowed = match permit.answer {
                    PermitAnswer::AllowOnce => Some(WantCovers::ThisCall),
                    PermitAnswer::AllowSame => Some(WantCovers::SameCall),
                    PermitAnswer::Deny | PermitAnswer::Other => None,
                };
                let (request, by, words) = (permit.request, permit.by, permit.words);
                let told = Told::Permit { request, allowed, by, words };
                pass(&mut book, permit.agent, told);
            }
            Some(Order::Interrupt(agent)) => pass(&mut book, agent, Told::Interrupt),
            Some(Order::Stop(agent)) => stop(&mut book, agent, AgentEnd::Stopped),
            None => {}
        }
        drop(book);
        if asked == name::MODE {
            self.0.changed.notify_waiters();
        }
        Ok(settled.answer)
    }

    /// Ends every agent and starts no more, in [`HOST_CLOSE_DEADLINE`] at the latest. The homes
    /// hear of it if they are still served, as [`crate::serve::Service::run`] does.
    ///
    /// From here on every request is refused, a list and a page too, except one that was settled
    /// before: refused, it would be taken for not done. So a home that is connected and has read all
    /// it missed hears how each agent ended. One that is still reading, or that connects later, does
    /// not: once Eileen has started again here, it is told that they are gone.
    pub async fn close(&self) {
        let running: Vec<_> = {
            let mut book = self.book();
            book.closed = true;
            book.live.keys().copied().collect()
        };
        for agent in running {
            stop(&mut self.book(), agent, AgentEnd::NodeClosed);
        }
        let gone = async {
            loop {
                // Made before the look, so an end between the two is not missed.
                let changed = self.changed();
                if self.book().agents.running() == 0 {
                    return;
                }
                changed.await;
            }
        };
        if timeout(HOST_CLOSE_DEADLINE, gone).await.is_err() {
            // A session that blocks its thread cannot be ended from here. The program ends soon.
            let stuck = self.book().agents.unended();
            for agent in stuck {
                self.record(agent, AgentEvent::Ended { reason: AgentEnd::NodeClosed });
            }
        }
        self.book().news = None;
        self.0.changed.notify_waiters();
    }

    /// Waits until this host has closed and nothing more can happen.
    pub(crate) async fn closed(&self) {
        loop {
            // Made before the look, so that a close between the two is not missed.
            let changed = self.changed();
            if self.book().news.is_none() {
                return;
            }
            changed.await;
        }
    }

    /// The routes that can start now. None if the starter panics, which would else end the
    /// connection of the home that asks.
    fn offers(&self) -> Vec<RouteOffer> {
        catch_unwind(AssertUnwindSafe(|| self.0.starter.offers())).unwrap_or_else(|panic| {
            let message = panic_message(&*panic);
            tracing::error!("pii.message" = %message, "what can start here could not be found out");
            Vec::new()
        })
    }

    fn start(&self, book: &mut Book, start: StartAgent) {
        let agent = start.agent;
        let (told, orders) = channel::bounded("mesh.session", MAX_ORDERS);
        let (stop, stopped) = oneshot::channel();
        book.live.insert(agent, Live { told, stop });
        let session = Session { host: self.clone(), agent, told: orders, covered: false };
        let host = self.clone();
        eileen_rt::task::spawn("mesh.session", async move {
            let mut ending = Ending { host, agent, stopped, reason: AgentEnd::Exited };
            // Stopped before it began: then nothing of it may start.
            if let Ok(reason) = ending.stopped.try_recv() {
                ending.reason = reason;
                return;
            }
            // Made here, so that a starter that panics is an agent that ended.
            let mut running = ending.host.0.starter.run(start, session);
            let mut began = false;
            tokio::select! {
                // A session that ends at once when it is told to still ended for that reason.
                biased;
                Ok(reason) = &mut ending.stopped => {
                    // First, since it may panic while it ends. Its own word for why does not count.
                    ending.reason = reason;
                    // One that was only made has nothing to end, and must not begin now.
                    if began {
                        _ = timeout(STOP_DEADLINE, &mut running).await;
                    }
                }
                reason = poll_fn(|cx| {
                    began = true;
                    running.as_mut().poll(cx)
                }) => ending.reason = reason,
            }
            // Gone before the book says so.
            drop(running);
        });
    }

    fn record(&self, agent: AgentId, event: AgentEvent) -> Option<u64> {
        self.book().record(agent, event, self.0.clock.wall())
    }

    fn want(&self, agent: AgentId, want: Want) -> Result<u64, CannotAsk> {
        if !is_within(&want) {
            return Err(CannotAsk::TooLong);
        }
        let now = self.0.clock.wall();
        let mut book = self.book();
        let home = book.agents.home(agent).map_err(|_| CannotAsk::Ended)?;
        let Some(Home { permits: true, bypass, .. }) = home.and_then(|home| book.homes.get(home))
        else {
            return Err(CannotAsk::Nobody);
        };
        if want.needs.is_empty() {
            return Err(CannotAsk::Nobody);
        }
        if want.needs.contains(&WantNeed::Bypass) && !bypass {
            return Err(CannotAsk::NoBypass);
        }
        let number = book.record(agent, AgentEvent::Wants(want), now);
        drop(book);
        number.ok_or(CannotAsk::TooMany)
    }

    /// This computer sleeps for `time`.
    #[cfg(test)]
    pub(crate) fn sleep(&self, time: Duration) {
        self.book().elapsed.sleep(time);
    }

    /// The book, in which no bypass mode is on whose time is over.
    fn book(&self) -> MutexGuard<'_, Book> {
        let mut book = self.0.book.lock().unwrap_or_else(PoisonError::into_inner);
        let now = book.elapsed.now();
        if book.agents.modes.at(now) {
            self.0.changed.notify_waiters();
        }
        book
    }
}

/// Passes an order on. One that is already ending takes no more, and one that takes none is ended.
fn pass(book: &mut Book, agent: AgentId, told: Told) {
    let passed = Passed { told, at: book.elapsed.now() };
    let passed = book.live.get(&agent).map(|live| live.told.try_send(passed));
    // A session that is gone ends by itself, and knows why.
    if let Some(Err(TrySendError::Full(_))) = passed {
        stop(book, agent, AgentEnd::Exited);
    }
}

/// Tells a session to end. Its task then records why.
fn stop(book: &mut Book, agent: AgentId, reason: AgentEnd) {
    book.agents.ends(agent);
    if let Some(Live { told, stop }) = book.live.remove(&agent) {
        // First the reason, since a session that sees its orders end may be gone at once.
        _ = stop.send(reason);
        drop(told);
    }
}

/// Records an agent's end when its task is over, however that came.
struct Ending {
    host: Host,
    agent: AgentId,
    /// Why it was stopped, when it was.
    stopped: oneshot::Receiver<AgentEnd>,
    /// Why it ended, when nobody stopped it.
    reason: AgentEnd,
}

impl Drop for Ending {
    fn drop(&mut self) {
        let now = self.host.0.clock.wall();
        let mut book = self.host.book();
        book.live.remove(&self.agent);
        // Whoever stopped it was told that it is stopped, however late that came. Nobody can stop
        // it any more now.
        let reason = self.stopped.try_recv().unwrap_or(self.reason);
        book.record(self.agent, AgentEvent::Ended { reason }, now);
        drop(book);
        self.host.0.changed.notify_waiters();
    }
}
