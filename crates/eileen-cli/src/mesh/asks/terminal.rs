//! The terminal of `eileen mesh serve` while that runs: who comes and goes, and beside it what the
//! agents elsewhere want a permission for, as [`Asks`] says.
//!
//! - **It has a thread of its own.** Whoever writes to a terminal waits for as long as somebody
//!   selects text in it or has stopped it with Ctrl+S. The node with its connections and its agents
//!   must not wait for that, nor an answer that is on its way.
//! - **It waits for nobody.** The system's check blocks a thread of its own, and an answer goes in
//!   a task of its own. How each ended comes back as [`Done`].
//! - **No check outlives this program**, and nothing is allowed without the person any longer. The end
//!   takes an open check back before anything else and waits for its window. So does whoever drops
//!   this.
//! - **Every time here counts a sleep of this computer** ([`Elapsed`]). A timer does not, so the clock
//!   is looked at whenever something happens.

use std::future::{Future, pending};
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::ids::BypassId;
use eileen_contracts::mesh::{Bypass, PermitAnswer, PermitBy, WantNeed};
use eileen_mesh::backend::{MeshError, MeshEvent};
use eileen_mesh::elapsed::Elapsed;
use eileen_mesh::node::MachineId;
use eileen_mesh::roster::Paired;
use eileen_mesh::serve::{Node, Permits, Request, Shows, Started};
use eileen_platform::{CheckAnswer, CheckBy, CheckWords};
use eileen_rt::channel::{self, Receiver, Sender};
use eileen_rt::task::{spawn, spawn_blocking};
use eileen_stdx::clock::Clock;
use eileen_stdx::ids::Ids;
use tokio::runtime::Handle;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until, timeout};

use super::allow::{Computer, There};
use super::answer::{Answer, Yes};
pub(in crate::mesh) use super::record::Record;
use super::record::Row;
use super::{Asks, Key, Out};
use crate::mesh::mode::{On, title};
use crate::mesh::talk::{Talk, Typed};
use crate::wiring::person::{Person, Question, Unasked};

/// How long the end waits for the window of a check that it took back.
const WINDOW_GOES: Duration = Duration::from_secs(3);
/// The most ends of checks and answers that wait to be heard.
const MAX_DONE: NonZeroUsize = NonZeroUsize::new(16).unwrap();

/// All that it takes to ask a person what the agents elsewhere want, and to answer for them.
pub(in crate::mesh) struct Asker {
    pub(in crate::mesh) node: Node,
    pub(in crate::mesh) permits: Permits,
    pub(in crate::mesh) person: Person,
    pub(in crate::mesh) keeps: Keeps,
}

/// Where what is let through without the person is put on record, and what a row takes.
pub(in crate::mesh) struct Keeps {
    pub(in crate::mesh) record: Record,
    pub(in crate::mesh) clock: Arc<dyn Clock>,
    pub(in crate::mesh) ids: Arc<dyn Ids>,
}

/// Shows in `talk` what `says` makes of each event, until `over`. With an asker it also asks that
/// person what the agents want, and answers for them. Dropping what this gives stops nothing.
pub(in crate::mesh) fn starts<W: Write + Send + 'static>(
    talk: Talk<W>,
    asker: Option<Asker>,
    events: broadcast::Receiver<MeshEvent>,
    says: impl Fn(&MeshEvent) -> Option<String> + Send + 'static,
    over: impl Future<Output = ()> + Send + 'static,
) -> JoinHandle<()> {
    spawn_blocking("mesh.terminal", move || {
        Handle::current().block_on(runs(talk, asker, events, says, over));
    })
}

async fn runs<W: Write>(
    mut talk: Talk<W>,
    asker: Option<Asker>,
    mut events: broadcast::Receiver<MeshEvent>,
    says: impl Fn(&MeshEvent) -> Option<String>,
    over: impl Future<Output = ()>,
) {
    if let Some(Asker { node, permits, person, keeps }) = asker {
        let source = Elsewhere { node, permits };
        return Terminal::new(talk, source, person, keeps).runs(events, says, over).await;
    }
    let mut over = pin!(over);
    loop {
        tokio::select! {
            biased;
            () = &mut over => return,
            line = next(&mut events, &says) => if let Some(line) = line {
                // Nobody can read it when it cannot be written.
                drop(talk.say(&line));
            },
        }
    }
}

/// What the next event says to a person, if anything.
async fn next(
    events: &mut broadcast::Receiver<MeshEvent>,
    says: &impl Fn(&MeshEvent) -> Option<String>,
) -> Option<String> {
    match events.recv().await {
        Ok(event) => says(&event),
        // So much happened that some of it was missed.
        Err(RecvError::Lagged(_)) => None,
        Err(RecvError::Closed) => pending().await,
    }
}

async fn until(due: Option<Instant>) {
    match due {
        Some(due) => sleep_until(due).await,
        None => pending().await,
    }
}

/// The agents on other computers and the way to them: [`Elsewhere`], or a test's own.
trait Source: Send + Sync + 'static {
    /// [`Permits::open`].
    fn open(&self) -> Vec<Request>;
    /// Sends an answer, which ends by itself, also where it gets no further.
    fn settle(
        &self,
        request: &Request,
        answer: Answer,
    ) -> impl Future<Output = Result<(), MeshError>> + Send;
    /// The computers that take orders from here.
    fn computers(&self) -> Vec<Computer>;
    /// [`Permits::agents`].
    fn agents(&self) -> Vec<Started>;
    /// [`Permits::mode`].
    fn allows(&self, machine: &MachineId, all: Vec<Bypass>);
    /// [`Permits::shown`].
    fn shown(&self, machine: &MachineId, id: BypassId) -> Shows;
    /// [`Permits::turned`].
    fn turned(&self) -> impl Future<Output = ()> + Send;
}

/// This computer's node, and its one way to answer.
struct Elsewhere {
    node: Node,
    permits: Permits,
}

impl Source for Elsewhere {
    fn open(&self) -> Vec<Request> {
        self.permits.open()
    }

    async fn settle(&self, request: &Request, answer: Answer) -> Result<(), MeshError> {
        let (answer, by, words) = permit_of(request, answer);
        self.permits.settle(request, answer, by, words).await.map(drop)
    }

    fn computers(&self) -> Vec<Computer> {
        take_orders(self.node.paired().iter().map(|(paired, _)| paired))
    }

    fn agents(&self) -> Vec<Started> {
        self.permits.agents()
    }

    fn allows(&self, machine: &MachineId, all: Vec<Bypass>) {
        self.permits.mode(machine, all);
    }

    fn shown(&self, machine: &MachineId, id: BypassId) -> Shows {
        self.permits.shown(machine, id)
    }

    async fn turned(&self) {
        self.permits.turned().await;
    }
}

/// Those of these computers that take orders from here. One that was never connected has said no
/// name of its own yet.
fn take_orders<'a>(paired: impl Iterator<Item = &'a Paired>) -> Vec<Computer> {
    let computer = |one: &Paired| {
        let (machine, label) = (one.machine()?.clone(), one.label().to_owned());
        Some(Computer { machine, label })
    };
    paired.filter(|one| !one.home()).filter_map(computer).collect()
}

/// What `answer` allows, by what, and what the agent hears beside it. What no yes opens goes by the
/// bypass mode, also where it took the person's finger too.
fn permit_of(request: &Request, answer: Answer) -> (PermitAnswer, PermitBy, Option<String>) {
    let is_blocked = request.want.needs.contains(&WantNeed::Bypass);
    match answer {
        Answer::Yes(Yes::Once) if is_blocked => (PermitAnswer::AllowOnce, PermitBy::Bypass, None),
        Answer::Yes(Yes::Once) => (PermitAnswer::AllowOnce, PermitBy::Person, None),
        Answer::Yes(Yes::Always) => (PermitAnswer::AllowSame, PermitBy::Person, None),
        Answer::Mode(_) => (PermitAnswer::AllowOnce, PermitBy::Bypass, None),
        Answer::No(words) => (PermitAnswer::Deny, PermitBy::Person, words),
        Answer::Rule(why) => (PermitAnswer::Deny, PermitBy::Rule, Some(why.to_owned())),
    }
}

/// What came to its end elsewhere.
#[derive(Debug)]
enum Done {
    /// The system's check.
    Checked(Result<CheckAnswer, Unasked>),
    /// The way of an answer.
    Settled(Key, Result<(), MeshError>),
}

struct Terminal<W: Write, S> {
    asks: Asks,
    hands: Hands<W, S>,
    done: Receiver<Done>,
}

impl<W: Write, S: Source> Terminal<W, S> {
    fn new(talk: Talk<W>, source: S, person: Person, keeps: Keeps) -> Self {
        let (tells, done) = channel::bounded("mesh.asks", MAX_DONE);
        let (source, elapsed) = (Arc::new(source), Elapsed::start());
        let hands = Hands { talk, elapsed, source, person, keeps, tells, check: None };
        Self { asks: Asks::default(), hands, done }
    }

    async fn runs(
        mut self,
        mut events: broadcast::Receiver<MeshEvent>,
        says: impl Fn(&MeshEvent) -> Option<String>,
        over: impl Future<Output = ()>,
    ) {
        let (mut over, mut listens) = (pin!(over), true);
        // What was open before this program started.
        self.looks();
        loop {
            let due = self.asks.due().map(|due| self.hands.elapsed.instant(due));
            tokio::select! {
                biased;
                () = &mut over => break,
                typed = self.hands.talk.typed(), if listens => {
                    listens = typed.is_some();
                    if let Some(Typed { line, at }) = typed {
                        // `off` comes before what is due, which may be a yes that goes again.
                        let is_off = self.asks.is_off(&line);
                        let now = if is_off { self.hands.now() } else { self.catches_up() };
                        let at = self.hands.time_of(at);
                        self.asks.typed(&line, at, now, &mut self.hands);
                    } else {
                        let now = self.catches_up();
                        self.asks.leave(now, &mut self.hands);
                    }
                }
                Some(done) = self.done.recv() => {
                    let now = self.catches_up();
                    match done {
                        Done::Checked(ended) => self.asks.checked(ended, now, &mut self.hands),
                        Done::Settled(key, went) => {
                            self.asks.settled(&key, went, now, &mut self.hands);
                        }
                    }
                }
                line = next(&mut events, &says) => {
                    if let Some(line) = line {
                        drop(self.hands.talk.say(&line));
                    }
                    self.looks();
                }
                () = self.hands.source.turned() => self.looks(),
                () = until(due) => {
                    self.catches_up();
                }
            }
        }
        let now = self.hands.now();
        self.asks.stops(now, &mut self.hands);
        // Nobody hears how anything ends any more.
        self.done.close();
        if let Some((_, window)) = self.hands.check.take() {
            drop(timeout(WINDOW_GOES, window).await);
        }
    }

    /// Does what is due, since a timer rings late after a sleep, and gives the time.
    fn catches_up(&mut self) -> Duration {
        let now = self.hands.now();
        if self.asks.due().is_some_and(|due| due <= now) {
            self.asks.tick(now, &mut self.hands);
        }
        self.hands.now()
    }

    fn looks(&mut self) {
        let now = self.catches_up();
        let open = self.hands.source.open();
        self.asks.look(open, now, &mut self.hands);
    }
}

/// Does what [`Asks`] says.
struct Hands<W: Write, S> {
    talk: Talk<W>,
    elapsed: Elapsed,
    source: Arc<S>,
    person: Person,
    keeps: Keeps,
    tells: Sender<Done>,
    /// The last check, and what ends once its window has gone.
    check: Option<(Arc<Question>, JoinHandle<()>)>,
}

impl<W: Write, S> Hands<W, S> {
    /// When `at` was, as the time is told here.
    fn time_of(&mut self, at: Instant) -> Duration {
        let (time, now) = (self.elapsed.now(), Instant::now());
        (time + at.saturating_duration_since(now)).saturating_sub(now.saturating_duration_since(at))
    }
}

impl<W: Write, S: Source> Out for Hands<W, S> {
    fn now(&mut self) -> Duration {
        self.elapsed.now()
    }

    fn columns(&self) -> Option<usize> {
        self.talk.columns()
    }

    fn show(&mut self, lines: &str) -> bool {
        self.talk.say(lines).is_ok()
    }

    fn pose(&mut self, lines: &str) -> Option<Duration> {
        let since = self.talk.pose(lines).ok()?;
        Some(self.time_of(since))
    }

    fn ring(&mut self) {
        self.talk.ring();
    }

    fn check(&mut self, words: CheckWords, by: CheckBy) {
        let question = Arc::new(self.person.question(words, by));
        let (asks, tells) = (Arc::clone(&question), self.tells.clone());
        let window = spawn("mesh.check", async move {
            let ended = spawn_blocking("mesh.check", move || asks.ask()).await;
            let ended = ended.unwrap_or(Err(Unasked::Broke));
            drop(tells.send(Done::Checked(ended)).await);
        });
        self.check = Some((question, window));
    }

    fn take_back(&mut self) {
        if let Some((question, _)) = &self.check {
            question.take_back();
        }
    }

    fn send(&mut self, request: &Request, answer: Answer) {
        let said = match answer {
            Answer::Yes(yes) => yes.word(),
            Answer::Mode(_) => "yes, by the mode",
            Answer::No(_) => "no",
            Answer::Rule(_) => "no, by rule",
        };
        let (machine, number) = (&request.machine, request.number);
        tracing::info!(%machine, agent = %request.agent, number, said, "an agent is answered");
        let (source, request) = (Arc::clone(&self.source), request.clone());
        let tells = self.tells.clone();
        spawn("mesh.permit", async move {
            let went = source.settle(&request, answer).await;
            drop(tells.send(Done::Settled(Key::of(&request), went)).await);
        });
    }

    fn there(&self) -> There {
        let (computers, agents) = (self.source.computers(), self.source.agents());
        There { computers, agents, now: self.keeps.clock.wall() }
    }

    fn id(&mut self) -> BypassId {
        BypassId::from_ulid(self.keeps.ids.ulid())
    }

    fn can_record(&mut self) -> io::Result<()> {
        self.keeps.record.opens(self.keeps.clock.wall())
    }

    fn records(&mut self, row: &Row<'_>) -> io::Result<()> {
        let written = self.keeps.record.write(row, self.keeps.clock.wall());
        if let Err(error) = &written {
            tracing::warn!(%error, "what is let through cannot be put on record");
        }
        written
    }

    fn record_file(&self) -> String {
        self.keeps.record.file(self.keeps.clock.wall()).display().to_string()
    }

    fn allows(&mut self, machine: &MachineId, all: Vec<Bypass>) {
        tracing::info!(%machine, ?all, "everything is allowed there");
        self.source.allows(machine, all);
    }

    fn shown(&self, machine: &MachineId, id: BypassId) -> Shows {
        self.source.shown(machine, id)
    }

    fn is_on(&mut self, on: &[On]) {
        self.talk.title(title(on).as_deref());
    }
}

impl<W: Write, S> Drop for Hands<W, S> {
    fn drop(&mut self) {
        if let Some((question, _)) = &self.check {
            question.take_back();
        }
    }
}

#[cfg(test)]
pub(in crate::mesh) mod tests;
