//! The terminal of `eileen mesh serve` while that runs: who comes and goes, and beside it what each
//! [`Side`] has to show. The one here asks the person what the agents elsewhere want a permission
//! for, as [`Asks`] says. `mode::node` has the one that shows what is allowed for those here.
//!
//! - **One title and one `off` for all sides.** A computer can be the home of some agents and run
//!   those of another home, so everything can be allowed there and here at the same time. Whoever
//!   types `off` need not know which of the two it was.
//! - **It has a thread of its own.** Whoever writes to a terminal waits for as long as somebody
//!   selects text in it or has stopped it with Ctrl+S. The node with its connections and its agents
//!   must not wait for that, nor an answer that is on its way.
//! - **It waits for nobody.** The system's check blocks a thread of its own, and an answer goes in
//!   a task of its own. How each ended comes back as [`Done`].
//! - **No check outlives this program**, nor does the mode in which nobody is asked. The end takes
//!   an open check back before anything else, and waits for its window. So does whoever drops this.
//! - **Every time here counts a sleep of this computer** ([`Elapsed`]). A timer does not and rings
//!   late, so what is due is done before anything else is heard.

use std::future::{Future, pending, poll_fn, ready};
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use eileen_contracts::ids::BypassId;
use eileen_contracts::mesh::{Bypass, PermitAnswer, PermitBy, WantNeed};
use eileen_mesh::backend::{MeshError, MeshEvent};
use eileen_mesh::elapsed::Elapsed;
use eileen_mesh::node::MachineId;
use eileen_mesh::roster::Paired;
use eileen_mesh::serve::{Later, Node, Permits, Request, Shows, Started};
use eileen_platform::{CheckAnswer, CheckBy, CheckWords, PlatformError};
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
use super::{Asks, Key, NOTHING_WAITS, Out};
use crate::mesh::mode::{On, is_off, is_rest_of_off, title};
use crate::mesh::talk::{Talk, Typed};
use crate::wiring::person::{Person, Question, Unasked};

/// How long the end waits for the window of a check that it took back.
const WINDOW_GOES: Duration = Duration::from_secs(3);
/// The most ends of checks and answers that wait to be heard.
const MAX_DONE: NonZeroUsize = NonZeroUsize::new(16).unwrap();

/// What a person hears who types `off` while nothing is on.
const IS_OFF: &str = "The bypass mode is not on, so there is nothing to end here.";

/// One of those that have something to show in this terminal.
pub(in crate::mesh) trait Side<W: Write>: Send {
    /// Waits until there is something new. Dropping the future loses nothing.
    fn news(&mut self) -> Later<'_, ()>;
    /// Shows what there is. This comes at the start, after each event, after [`Self::off`], and
    /// whenever any side has something new.
    fn shows(&mut self, talk: &mut Talk<W>);
    /// What of the bypass mode is on, for the window's title.
    fn on(&mut self) -> Vec<On>;
    /// Ends all of that, since somebody typed `off`, and says whether there was any.
    fn off(&mut self, talk: &mut Talk<W>) -> bool;
    /// Takes any other line if it can be for this side, and says whether it did.
    fn types(&mut self, _typed: &Typed, _talk: &mut Talk<W>) -> bool {
        false
    }
    /// Nobody can type any more.
    fn leaves(&mut self, _talk: &mut Talk<W>) {}
    /// The program ends. Gives what that has to wait for.
    fn stops(&mut self, _talk: &mut Talk<W>) -> Later<'static, ()> {
        Box::pin(ready(()))
    }
}

/// All that show something in one terminal.
pub(in crate::mesh) type Sides<W> = Vec<Box<dyn Side<W>>>;

/// Where what is let through without the person is put on record, and what a row takes.
pub(in crate::mesh) struct Keeps {
    pub(in crate::mesh) record: Record,
    pub(in crate::mesh) clock: Arc<dyn Clock>,
    pub(in crate::mesh) ids: Arc<dyn Ids>,
}

/// The side that asks this `person` what the agents elsewhere want, and answers for them.
pub(in crate::mesh) fn asks<W: Write>(
    node: Node,
    permits: Permits,
    person: Person,
    keeps: Keeps,
) -> Box<dyn Side<W>> {
    Box::new(Asking::new(Elsewhere { node, permits }, person, keeps))
}

/// Shows in `talk` what `says` gives, whose first lines come at once, and what the `sides` have to
/// show, until `over`. Those are looked at after these lines and after each of the `events` too.
/// Dropping what this gives stops nothing.
pub(in crate::mesh) fn starts<W: Write + Send + 'static>(
    talk: Talk<W>,
    sides: Sides<W>,
    events: broadcast::Receiver<MeshEvent>,
    says: impl AsyncFnMut() -> String + Send + 'static,
    over: impl Future<Output = ()> + Send + 'static,
) -> JoinHandle<()> {
    spawn_blocking("mesh.terminal", move || {
        Handle::current().block_on(runs(talk, sides, events, says, over));
    })
}

async fn runs<W: Write>(
    mut talk: Talk<W>,
    mut sides: Sides<W>,
    mut events: broadcast::Receiver<MeshEvent>,
    mut says: impl AsyncFnMut() -> String,
    over: impl Future<Output = ()>,
) {
    let (mut over, mut listens) = (pin!(over), true);
    let first = says().await;
    // Nobody can read it when it cannot be written.
    drop(talk.say(&first));
    // What was there before this program started.
    shows(&mut sides, &mut talk);
    loop {
        let on: Vec<_> = sides.iter_mut().flat_map(|side| side.on()).collect();
        talk.title(title(&on).as_deref());
        tokio::select! {
            biased;
            () = &mut over => break,
            typed = talk.typed(), if listens => if let Some(typed) = typed {
                hears(&typed, &mut sides, &mut talk);
            } else {
                listens = false;
                for side in &mut sides {
                    side.leaves(&mut talk);
                }
            },
            lines = says() => drop(talk.say(&lines)),
            () = happens(&mut events) => shows(&mut sides, &mut talk),
            // All of them, so that none waits for one that always has something new.
            () = news(&mut sides) => shows(&mut sides, &mut talk),
        }
    }
    for side in &mut sides {
        side.stops(&mut talk).await;
    }
}

fn shows<W: Write>(sides: &mut Sides<W>, talk: &mut Talk<W>) {
    for side in sides {
        side.shows(talk);
    }
}

/// Somebody typed this.
fn hears<W: Write>(typed: &Typed, sides: &mut Sides<W>, talk: &mut Talk<W>) {
    let is_on = |sides: &mut Sides<W>| sides.iter_mut().any(|side| !side.on().is_empty());
    if is_off(&typed.line) || (is_rest_of_off(&typed.line) && is_on(sides)) {
        // On each of them, and before anything more is let through.
        let mut was_on = false;
        for side in &mut *sides {
            was_on |= side.off(talk);
        }
        if !was_on {
            drop(talk.say(IS_OFF));
        }
        shows(sides, talk);
    } else if !sides.iter_mut().any(|side| side.types(typed, talk)) && !typed.line.is_empty() {
        drop(talk.say(NOTHING_WAITS));
    }
}

/// Waits until one of these has something new.
async fn news<W: Write>(sides: &mut Sides<W>) {
    let mut all: Vec<_> = sides.iter_mut().map(|side| side.news()).collect();
    poll_fn(|cx| {
        let is_new = all.iter_mut().any(|one| one.as_mut().poll(cx).is_ready());
        if is_new { Poll::Ready(()) } else { Poll::Pending }
    })
    .await;
}

/// Waits until something has happened on the other computers.
async fn happens(events: &mut broadcast::Receiver<MeshEvent>) {
    match events.recv().await {
        // Whatever was missed is there to see as well.
        Ok(_) | Err(RecvError::Lagged(_)) => {}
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
        Answer::Rule(rule) => (PermitAnswer::Deny, PermitBy::Rule, Some(rule.for_the_agent())),
    }
}

/// What came to its end.
#[derive(Debug)]
enum Done {
    /// The look at whether the system can ask the person.
    Looked(Result<(), PlatformError>),
    /// The system's check.
    Checked(Result<CheckAnswer, Unasked>),
    /// The way of an answer.
    Settled(Key, Result<(), MeshError>),
    /// A time that something waited for.
    Waited,
}

/// The side that asks the person for the agents elsewhere.
struct Asking<S> {
    asks: Asks,
    hands: Hands<S>,
    done: Receiver<Done>,
    /// What came to its end, until that is shown.
    ended: Option<Done>,
}

impl<S: Source> Asking<S> {
    fn new(source: S, person: Person, keeps: Keeps) -> Self {
        let (tells, done) = channel::bounded("mesh.asks", MAX_DONE);
        let (source, elapsed) = (Arc::new(source), Elapsed::start());
        let hands = Hands { elapsed, source, person, keeps, tells, check: None };
        Self { asks: Asks::default(), hands, done, ended: None }
    }

    /// Does what is due, since a timer rings late after a sleep, and gives the time.
    fn catches_up<W: Write>(&mut self, talk: &mut Talk<W>) -> Duration {
        let now = self.hands.elapsed.now();
        if self.asks.due().is_some_and(|due| due <= now) {
            self.asks.tick(now, &mut self.hands.at(talk));
        }
        self.hands.elapsed.now()
    }
}

impl<W: Write, S: Source> Side<W> for Asking<S> {
    fn news(&mut self) -> Later<'_, ()> {
        let due = self.asks.due().map(|due| self.hands.elapsed.instant(due));
        Box::pin(async move {
            self.ended = tokio::select! {
                biased;
                Some(done) = self.done.recv() => Some(done),
                () = self.hands.source.turned() => None,
                () = until(due) => Some(Done::Waited),
            };
        })
    }

    fn shows(&mut self, talk: &mut Talk<W>) {
        self.asks.hears();
        let ended = self.ended.take();
        // Nothing that is due comes before what the person did.
        let is_theirs = matches!(ended, Some(Done::Checked(_)));
        let now = if is_theirs { self.hands.elapsed.now() } else { self.catches_up(talk) };
        let mut out = self.hands.at(talk);
        match ended {
            Some(Done::Looked(says)) => self.asks.can_ask(&says, now, &mut out),
            Some(Done::Checked(ended)) => self.asks.checked(ended, now, &mut out),
            Some(Done::Settled(key, went)) => self.asks.settled(&key, went, now, &mut out),
            Some(Done::Waited) => {}
            None => self.asks.look(out.has.source.open(), now, &mut out),
        }
    }

    fn on(&mut self) -> Vec<On> {
        self.asks.on(self.hands.elapsed.now())
    }

    fn off(&mut self, talk: &mut Talk<W>) -> bool {
        // Not what is due first, which may be a yes that goes again.
        let now = self.hands.elapsed.now();
        self.asks.off(now, &mut self.hands.at(talk))
    }

    fn types(&mut self, typed: &Typed, talk: &mut Talk<W>) -> bool {
        if self.asks.means_off(&typed.line) {
            self.off(talk);
            self.shows(talk);
            return true;
        }
        self.asks.hears();
        let at = self.hands.time_of(typed.at);
        // Nor before a no, which could be for just that.
        let is_no = self.asks.is_no_to_what_stands(&typed.line, at);
        let now = if is_no { self.hands.elapsed.now() } else { self.catches_up(talk) };
        self.asks.typed(&typed.line, at, now, &mut self.hands.at(talk));
        true
    }

    fn leaves(&mut self, talk: &mut Talk<W>) {
        // Nor before this, since nobody can end it any more.
        let now = self.hands.elapsed.now();
        self.asks.leave(now, &mut self.hands.at(talk));
    }

    fn stops(&mut self, talk: &mut Talk<W>) -> Later<'static, ()> {
        let now = self.hands.elapsed.now();
        self.asks.stops(now, &mut self.hands.at(talk));
        // Nobody hears how anything ends any more.
        self.done.close();
        let window = self.hands.check.take();
        Box::pin(async {
            if let Some((_, window)) = window {
                drop(timeout(WINDOW_GOES, window).await);
            }
        })
    }
}

/// What it takes to do what [`Asks`] says, but for the terminal.
struct Hands<S> {
    elapsed: Elapsed,
    source: Arc<S>,
    person: Person,
    keeps: Keeps,
    tells: Sender<Done>,
    /// The last check, and what ends once its window has gone.
    check: Option<(Arc<Question>, JoinHandle<()>)>,
}

impl<S> Hands<S> {
    const fn at<'a, W: Write>(&'a mut self, talk: &'a mut Talk<W>) -> AtTerminal<'a, W, S> {
        AtTerminal { has: self, talk }
    }

    /// When `at` was, as the time is told here.
    fn time_of(&mut self, at: Instant) -> Duration {
        let (time, now) = (self.elapsed.now(), Instant::now());
        (time + at.saturating_duration_since(now)).saturating_sub(now.saturating_duration_since(at))
    }
}

impl<S> Drop for Hands<S> {
    fn drop(&mut self) {
        if let Some((question, _)) = &self.check {
            question.take_back();
        }
    }
}

/// Does what [`Asks`] says.
struct AtTerminal<'a, W: Write, S> {
    has: &'a mut Hands<S>,
    talk: &'a mut Talk<W>,
}

impl<W: Write, S: Source> Out for AtTerminal<'_, W, S> {
    fn now(&mut self) -> Duration {
        self.has.elapsed.now()
    }

    fn columns(&self) -> Option<usize> {
        self.talk.columns()
    }

    fn rows(&self) -> Option<usize> {
        self.talk.rows()
    }

    fn show(&mut self, lines: &str) -> bool {
        self.talk.say(lines).is_ok()
    }

    fn pose(&mut self, lines: &str) -> Option<Duration> {
        let since = self.talk.pose(lines).ok()?;
        Some(self.has.time_of(since))
    }

    fn ring(&mut self) {
        self.talk.ring();
    }

    fn can_ask(&mut self) {
        let (person, tells) = (self.has.person.clone(), self.has.tells.clone());
        spawn("mesh.can_ask", async move {
            let says = person.can_ask().await;
            drop(tells.send(Done::Looked(says)).await);
        });
    }

    fn check(&mut self, words: CheckWords, by: CheckBy) {
        let question = Arc::new(self.has.person.question(words, by));
        let (asks, tells) = (Arc::clone(&question), self.has.tells.clone());
        let window = spawn("mesh.check", async move {
            let ended = spawn_blocking("mesh.check", move || asks.ask()).await;
            let ended = ended.unwrap_or(Err(Unasked::Broke));
            drop(tells.send(Done::Checked(ended)).await);
        });
        self.has.check = Some((question, window));
    }

    fn take_back(&mut self) {
        if let Some((question, _)) = &self.has.check {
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
        let (source, request) = (Arc::clone(&self.has.source), request.clone());
        let tells = self.has.tells.clone();
        spawn("mesh.permit", async move {
            let went = source.settle(&request, answer).await;
            drop(tells.send(Done::Settled(Key::of(&request), went)).await);
        });
    }

    fn there(&self) -> There {
        let (computers, agents) = (self.has.source.computers(), self.has.source.agents());
        There { computers, agents, now: self.has.keeps.clock.wall() }
    }

    fn id(&mut self) -> BypassId {
        BypassId::from_ulid(self.has.keeps.ids.ulid())
    }

    fn can_record(&mut self) -> io::Result<()> {
        let Keeps { record, clock, .. } = &self.has.keeps;
        record.opens(clock.wall())
    }

    fn records(&mut self, row: &Row<'_>) -> io::Result<()> {
        let Keeps { record, clock, .. } = &self.has.keeps;
        let written = record.write(row, clock.wall());
        if let Err(error) = &written {
            tracing::warn!(%error, "what is let through cannot be put on record");
        }
        written
    }

    fn record_file(&self) -> String {
        let Keeps { record, clock, .. } = &self.has.keeps;
        record.file(clock.wall()).display().to_string()
    }

    fn allows(&mut self, machine: &MachineId, all: Vec<Bypass>) {
        tracing::info!(%machine, ?all, "everything is allowed there");
        self.has.source.allows(machine, all);
    }

    fn shown(&self, machine: &MachineId, id: BypassId) -> Shows {
        self.has.source.shown(machine, id)
    }
}

#[cfg(test)]
pub(in crate::mesh) mod tests;
