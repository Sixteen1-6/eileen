//! A computer that runs agents for the computer it joined (BUILD.md section 6.13, stage S2).
//! [`Host`] keeps the book of them ([`Agents`]), starts and drives their sessions, and serves
//! every connection given to [`Host::talk`].
//!
//! - **Any AI plugs in** as a [`SessionStarter`]: one future for each agent. Nothing here names a
//!   vendor, and this crate does not depend on the harness (decision D96).
//! - **Only a home gives orders.** A paired computer that is not this one's home is refused
//!   ([`NOT_ALLOWED`]), whatever it asks.
//! - **An agent outlives the connection.** Its sessions do not know that computers come and go;
//!   whoever returns reads on from the last entry it has.
//! - **Every agent that starts ends once**, also when its session panics or does not stop when
//!   asked: then its future is dropped after [`STOP_DEADLINE`]. Once it was stopped it is told
//!   nothing more, not even what it was sent before.
//!
//! # Prior art
//!
//! Paseo's agent manager (bc15df2), where a provider hands over a session object with a method for
//! each act. Different here: a session is one future, so dropping it is enough to end it, and
//! nothing of it can be left running that the book calls ended.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::future::poll_fn;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, AgentInputId, WallTime};
use eileen_contracts::mesh::{
    AgentEnd, AgentEntry, AgentEvent, AgentNews, QuestionPart, RouteOffer, StartAgent, name,
};
use eileen_rt::channel::{self, Receiver, Sender, TrySendError};
use eileen_stdx::clock::Clock;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, broadcast, oneshot};
use tokio::time::{sleep, timeout};

use crate::agents::{Agents, Order};
use crate::conn::{Conn, End};
use crate::node::{BUSY, Body, Heard, Refusal};

/// Refused: the asking computer is not one this computer takes orders from.
pub const NOT_ALLOWED: &str = "not_allowed";
/// How long a session may take to end once it was told to.
pub const STOP_DEADLINE: Duration = Duration::from_secs(10);
/// How long [`Host::close`] waits for the sessions: their own deadline, and the time to drop them.
pub const HOST_CLOSE_DEADLINE: Duration = Duration::from_secs(12);
/// How long a home has to take in what it was not told yet, once this host has closed.
pub const LAST_NEWS_DEADLINE: Duration = Duration::from_secs(5);
/// The most orders that wait for one session. One that leaves this many is stuck, and is ended.
pub const MAX_ORDERS: NonZeroUsize = NonZeroUsize::new(64).unwrap();
/// The most entries that wait for a slow connection before it is cut.
const MAX_NEWS: NonZeroUsize = NonZeroUsize::new(1024).unwrap();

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
    /// End the turn, and stay.
    Interrupt,
}

/// A session's line to its host.
#[derive(Debug)]
pub struct Session {
    host: Host,
    agent: AgentId,
    told: Receiver<Told>,
}

impl Session {
    /// The next thing the agent is told. `None` when it must end.
    pub async fn next(&mut self) -> Option<Told> {
        let told = self.told.recv().await;
        // What it was told before still waits here, and an agent that must end begins nothing.
        if self.told.is_closed() { None } else { told }
    }

    /// Reports what the agent did. The host itself records what the agent was told, which questions
    /// were answered and that it ended, so those are passed over here.
    pub fn report(&self, event: AgentEvent) {
        let hosts_own = matches!(
            event,
            AgentEvent::Told { .. }
                | AgentEvent::Ended { .. }
                | AgentEvent::Settled { answered: true, .. }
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
}

/// A session that runs, as the host holds it. Dropping `told` tells it to end.
struct Live {
    told: Sender<Told>,
    stop: oneshot::Sender<AgentEnd>,
}

struct Book {
    agents: Agents,
    live: BTreeMap<AgentId, Live>,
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
    /// Told each time an agent ends, and once this host has closed.
    ended: Notify,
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
        let (agents, live) = (Agents::default(), BTreeMap::new());
        let book = Mutex::new(Book { agents, live, closed: false, news });
        Self(Arc::new(Shared { starter, clock, book, ended: Notify::new() }))
    }

    /// Serves one connection until it ends, or until this host has closed ([`End::HostClosed`]).
    /// `home` is [`crate::roster::Paired::home`] of that computer. One that is was then told how
    /// each agent ended, and goodbye, if it took that in within [`LAST_NEWS_DEADLINE`].
    ///
    /// A home that reads too slowly for what happens is cut off ([`End::Cut`]), since it would not
    /// see the last entries missing. Over the next connection it reads on from the last it has.
    pub async fn talk<S: AsyncRead + AsyncWrite>(&self, conn: &mut Conn<S>, home: bool) -> End {
        let late = async {
            self.closed().await;
            sleep(LAST_NEWS_DEADLINE).await;
        };
        tokio::select! {
            end = self.serve(conn, home) => end,
            () = late => End::HostClosed,
        }
    }

    async fn serve<S: AsyncRead + AsyncWrite>(&self, conn: &mut Conn<S>, home: bool) -> End {
        let mut news = self.news();
        loop {
            let room = conn.has_room();
            let listen = async {
                // Entries wait for room, so the connection must say when there is some.
                if home && !room { conn.next_or_room().await } else { conn.next().await.map(Some) }
            };
            let heard = tokio::select! {
                heard = listen => heard,
                // Another computer hears nothing of it but that this one closes.
                news = news.recv(), if room || !home => {
                    match news.map(serde_json::to_value) {
                        Err(RecvError::Closed) => {
                            // The last of it has to arrive, for which `talk` gives it time.
                            conn.leave().await;
                            return End::HostClosed;
                        }
                        Ok(_) | Err(RecvError::Lagged(_)) if !home => continue,
                        Ok(Ok(Value::Object(news))) if conn.tell(name::ENTRY, &news).is_ok() => {
                            continue;
                        }
                        Ok(_) | Err(RecvError::Lagged(_)) => return End::Cut,
                    }
                }
            };
            match heard {
                Ok(Some(Heard::Ask { id, name, with })) => {
                    let answer = if home {
                        self.ask(&name, with)
                    } else {
                        Err(Refusal::new(NOT_ALLOWED, "this computer takes no orders from yours"))
                    };
                    // A connection that has ended says so when it is next listened to.
                    _ = conn.answer(id, answer);
                }
                // This computer asks nothing here, and no event tells it to do anything.
                Ok(
                    None
                    | Some(
                        Heard::Greeted(_)
                        | Heard::Answer { .. }
                        | Heard::Event { .. }
                        | Heard::Expired(_),
                    ),
                ) => {}
                Err(end) => return end,
            }
        }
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

    /// Settles one request, and does what it orders.
    pub fn ask(&self, asked: &str, with: Body) -> Result<Body, Refusal> {
        // Nothing that goes wrong with finding out what can start keeps anybody from stopping.
        let starts = matches!(asked, name::LIST | name::START);
        let offers = if starts { self.0.starter.offers() } else { Vec::new() };
        let mut book = self.book();
        if book.closed {
            return Err(Refusal::new(BUSY, "Eileen is closing on this computer"));
        }
        let settled = book.agents.ask(asked, with, &offers, self.0.clock.wall())?;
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
            Some(Order::Interrupt(agent)) => pass(&mut book, agent, Told::Interrupt),
            Some(Order::Stop(agent)) => stop(&mut book, agent, AgentEnd::Stopped),
            None => {}
        }
        drop(book);
        Ok(settled.answer)
    }

    /// Ends every agent and starts no more, in [`HOST_CLOSE_DEADLINE`] at the latest. Keep serving
    /// the connections, so that the homes hear of it: each [`Host::talk`] ends by itself, at most
    /// [`LAST_NEWS_DEADLINE`] later.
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
                let ended = self.0.ended.notified();
                if self.book().agents.running() == 0 {
                    return;
                }
                ended.await;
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
        self.0.ended.notify_waiters();
    }

    /// Waits until this host has closed and nothing more can happen.
    async fn closed(&self) {
        loop {
            // Made before the look, so that a close between the two is not missed.
            let told = self.0.ended.notified();
            if self.book().news.is_none() {
                return;
            }
            told.await;
        }
    }

    fn start(&self, book: &mut Book, start: StartAgent) {
        let agent = start.agent;
        let (told, orders) = channel::bounded("mesh.session", MAX_ORDERS);
        let (stop, stopped) = oneshot::channel();
        book.live.insert(agent, Live { told, stop });
        let session = Session { host: self.clone(), agent, told: orders };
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

    fn book(&self) -> MutexGuard<'_, Book> {
        self.0.book.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Passes an order on. One that is already ending takes no more, and one that takes none is ended.
fn pass(book: &mut Book, agent: AgentId, told: Told) {
    let passed = book.live.get(&agent).map(|live| live.told.try_send(told));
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
        self.host.0.ended.notify_waiters();
    }
}
