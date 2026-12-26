//! The terminal of `eileen mesh serve` while that runs: who comes and goes, and beside it what the
//! agents elsewhere want a permission for, as [`Asks`] says.
//!
//! - **It has a thread of its own.** Whoever writes to a terminal waits for as long as somebody
//!   selects text in it or has stopped it with Ctrl+S. The node with its connections and its agents
//!   must not wait for that, nor an answer that is on its way.
//! - **It waits for nobody.** The system's check blocks a thread of its own, and an answer goes in
//!   a task of its own. How each ended comes back as [`Done`].
//! - **A sleep of this computer counts.** Its timers stand still meanwhile and ring late, so what
//!   is due is done before anything else is heard.
//! - **No check outlives this program.** The end takes an open one back before anything else and
//!   waits for its window. So does whoever drops this.

use std::future::{Future, pending};
use std::io::Write;
use std::num::NonZeroUsize;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::mesh::{PermitAnswer, PermitBy};
use eileen_mesh::backend::{MeshError, MeshEvent};
use eileen_mesh::elapsed::Elapsed;
use eileen_mesh::serve::{Permits, Request};
use eileen_platform::{CheckAnswer, CheckBy, CheckWords, PlatformError};
use eileen_rt::channel::{self, Receiver, Sender};
use eileen_rt::task::{spawn, spawn_blocking};
use tokio::runtime::Handle;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until, timeout};

use super::answer::{Answer, Yes};
use super::{Asks, Key, Out};
use crate::mesh::talk::{Talk, Typed};
use crate::wiring::person::{Person, Question, Unasked};

/// How long the end waits for the window of a check that it took back.
const WINDOW_GOES: Duration = Duration::from_secs(3);
/// The most ends of checks and answers that wait to be heard.
const MAX_DONE: NonZeroUsize = NonZeroUsize::new(16).unwrap();

/// Shows in `talk` what `says` gives, whose first lines come at once, until `over`. With an asker it
/// also asks that person what the agents want, which it looks for after these lines and after each
/// of the `events`, and answers for them. Dropping what this gives stops nothing.
pub(in crate::mesh) fn starts<W: Write + Send + 'static>(
    talk: Talk<W>,
    asker: Option<(Permits, Person)>,
    events: broadcast::Receiver<MeshEvent>,
    says: impl AsyncFnMut() -> String + Send + 'static,
    over: impl Future<Output = ()> + Send + 'static,
) -> JoinHandle<()> {
    spawn_blocking("mesh.terminal", move || {
        Handle::current().block_on(runs(talk, asker, events, says, over));
    })
}

async fn runs<W: Write>(
    mut talk: Talk<W>,
    asker: Option<(Permits, Person)>,
    events: broadcast::Receiver<MeshEvent>,
    mut says: impl AsyncFnMut() -> String,
    over: impl Future<Output = ()>,
) {
    if let Some((permits, person)) = asker {
        return Terminal::new(talk, permits, person).runs(events, says, over).await;
    }
    let mut over = pin!(over);
    loop {
        tokio::select! {
            biased;
            () = &mut over => return,
            // Nobody can read it when it cannot be written.
            lines = says() => drop(talk.say(&lines)),
        }
    }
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

/// What is open, and the way back for an answer: [`Permits`], or a test's own.
trait Source: Send + Sync + 'static {
    /// [`Permits::open`].
    fn open(&self) -> Vec<Request>;
    /// Sends an answer, which ends by itself, also where it gets no further.
    fn settle(
        &self,
        request: &Request,
        answer: Answer,
    ) -> impl Future<Output = Result<(), MeshError>> + Send;
}

impl Source for Permits {
    fn open(&self) -> Vec<Request> {
        Self::open(self)
    }

    async fn settle(&self, request: &Request, answer: Answer) -> Result<(), MeshError> {
        let (answer, by, words) = permit_of(answer);
        Self::settle(self, request, answer, by, words).await.map(drop)
    }
}

/// What `answer` allows, whose it is, and what the agent hears beside it.
fn permit_of(answer: Answer) -> (PermitAnswer, PermitBy, Option<String>) {
    match answer {
        Answer::Yes(Yes::Once) => (PermitAnswer::AllowOnce, PermitBy::Person, None),
        Answer::Yes(Yes::Always) => (PermitAnswer::AllowSame, PermitBy::Person, None),
        Answer::No(words) => (PermitAnswer::Deny, PermitBy::Person, words),
        Answer::Rule(rule) => (PermitAnswer::Deny, PermitBy::Rule, Some(rule.for_the_agent())),
    }
}

/// What came to its end elsewhere.
#[derive(Debug)]
enum Done {
    /// The look at whether the system can ask the person.
    Looked(Result<(), PlatformError>),
    /// The system's check.
    Checked(Result<CheckAnswer, Unasked>),
    /// The way of an answer.
    Settled(Key, Result<(), MeshError>),
}

struct Terminal<W, S> {
    asks: Asks,
    hands: Hands<W, S>,
    done: Receiver<Done>,
}

impl<W: Write, S: Source> Terminal<W, S> {
    fn new(talk: Talk<W>, source: S, person: Person) -> Self {
        let (tells, done) = channel::bounded("mesh.asks", MAX_DONE);
        let (source, elapsed) = (Arc::new(source), Elapsed::start());
        let hands = Hands { talk, elapsed, source, person, tells, check: None };
        Self { asks: Asks::default(), hands, done }
    }

    async fn runs(
        mut self,
        mut events: broadcast::Receiver<MeshEvent>,
        mut says: impl AsyncFnMut() -> String,
        over: impl Future<Output = ()>,
    ) {
        let (mut over, mut listens) = (pin!(over), true);
        let first = says().await;
        drop(self.hands.talk.say(&first));
        // What was open before this program started.
        self.looks();
        loop {
            self.catches_up();
            let due = self.asks.due().map(|due| self.hands.elapsed.instant(due));
            tokio::select! {
                biased;
                () = &mut over => break,
                typed = self.hands.talk.typed(), if listens => {
                    listens = typed.is_some();
                    let now = self.catches_up();
                    if let Some(Typed { line, at }) = typed {
                        let at = self.hands.time_of(at);
                        self.asks.typed(&line, at, now, &mut self.hands);
                    } else {
                        self.asks.leave(now, &mut self.hands);
                    }
                }
                Some(done) = self.done.recv() => {
                    let now = self.catches_up();
                    match done {
                        Done::Looked(says) => self.asks.can_ask(&says, now, &mut self.hands),
                        Done::Checked(ended) => self.asks.checked(ended, now, &mut self.hands),
                        Done::Settled(key, went) => {
                            self.asks.settled(&key, went, now, &mut self.hands);
                        }
                    }
                }
                lines = says() => drop(self.hands.talk.say(&lines)),
                () = happens(&mut events) => self.looks(),
                () = until(due) => {}
            }
        }
        self.asks.take_back(&mut self.hands);
        // Nobody hears how anything ends any more.
        self.done.close();
        if let Some((_, window)) = self.hands.check.take() {
            drop(timeout(WINDOW_GOES, window).await);
        }
    }

    /// Does what is due, and gives the time.
    fn catches_up(&mut self) -> Duration {
        let now = self.hands.elapsed.now();
        if self.asks.due().is_some_and(|due| due <= now) {
            self.asks.tick(now, &mut self.hands);
        }
        self.hands.elapsed.now()
    }

    fn looks(&mut self) {
        let (now, open) = (self.catches_up(), self.hands.source.open());
        self.asks.look(open, now, &mut self.hands);
    }
}

/// Does what [`Asks`] says.
struct Hands<W, S> {
    talk: Talk<W>,
    elapsed: Elapsed,
    source: Arc<S>,
    person: Person,
    tells: Sender<Done>,
    /// The last check, and what ends once its window has gone.
    check: Option<(Arc<Question>, JoinHandle<()>)>,
}

impl<W, S> Hands<W, S> {
    /// When `at` was, as the time is told here.
    fn time_of(&mut self, at: Instant) -> Duration {
        let (time, now) = (self.elapsed.now(), Instant::now());
        (time + at.saturating_duration_since(now)).saturating_sub(now.saturating_duration_since(at))
    }
}

impl<W: Write, S: Source> Out for Hands<W, S> {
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
        Some(self.time_of(since))
    }

    fn ring(&mut self) {
        self.talk.ring();
    }

    fn can_ask(&mut self) {
        let (person, tells) = (self.person.clone(), self.tells.clone());
        spawn("mesh.can_ask", async move {
            let says = person.can_ask().await;
            drop(tells.send(Done::Looked(says)).await);
        });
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
}

impl<W, S> Drop for Hands<W, S> {
    fn drop(&mut self) {
        if let Some((question, _)) = &self.check {
            question.take_back();
        }
    }
}

#[cfg(test)]
pub(in crate::mesh) mod tests;
