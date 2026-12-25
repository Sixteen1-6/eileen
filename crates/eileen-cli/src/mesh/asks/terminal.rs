//! The terminal of `eileen mesh serve` while that runs: who comes and goes, beside it what the
//! agents elsewhere want a permission for, as [`Asks`] says, and whether everything is allowed for
//! those that run here, as [`Board`] says.
//!
//! - **It has a thread of its own.** Whoever writes to a terminal waits for as long as somebody
//!   selects text in it or has stopped it with Ctrl+S. The node with its connections and its agents
//!   must not wait for that, nor an answer that is on its way.
//! - **It waits for nobody.** The system's check blocks a thread of its own, and an answer goes in
//!   a task of its own. How each ended comes back as [`Done`].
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
use eileen_mesh::serve::{Permits, Request};
use eileen_platform::{CheckAnswer, CheckBy, CheckWords};
use eileen_rt::channel::{self, Receiver, Sender};
use eileen_rt::task::{spawn, spawn_blocking};
use tokio::runtime::Handle;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until, timeout};

use super::answer::{Answer, Yes};
use super::{Asks, Key, NOTHING_WAITS, Out};
use crate::mesh::mode::is_off;
use crate::mesh::mode::node::Board;
use crate::mesh::talk::{Talk, Typed};
use crate::wiring::person::{Person, Question, Unasked};

/// How long the end waits for the window of a check that it took back.
const WINDOW_GOES: Duration = Duration::from_secs(3);
/// The most ends of checks and answers that wait to be heard.
const MAX_DONE: NonZeroUsize = NonZeroUsize::new(16).unwrap();

const NOT_ON: &str = "The bypass mode is not on here.";

/// Shows in `talk` what `says` makes of each event and what is on the `board`, until `over`. With an
/// asker it also asks that person what the agents want, and answers for them. Dropping what this
/// gives stops nothing.
pub(in crate::mesh) fn starts<W: Write + Send + 'static>(
    talk: Talk<W>,
    asker: Option<(Permits, Person)>,
    board: Board,
    events: broadcast::Receiver<MeshEvent>,
    says: impl Fn(&MeshEvent) -> Option<String> + Send + 'static,
    over: impl Future<Output = ()> + Send + 'static,
) -> JoinHandle<()> {
    spawn_blocking("mesh.terminal", move || {
        Handle::current().block_on(runs(talk, asker, board, events, says, over));
    })
}

async fn runs<W: Write>(
    mut talk: Talk<W>,
    asker: Option<(Permits, Person)>,
    mut board: Board,
    mut events: broadcast::Receiver<MeshEvent>,
    says: impl Fn(&MeshEvent) -> Option<String>,
    over: impl Future<Output = ()>,
) {
    if let Some((permits, person)) = asker {
        return Terminal::new(talk, board, permits, person).runs(events, says, over).await;
    }
    let (mut over, mut listens) = (pin!(over), true);
    loop {
        tokio::select! {
            biased;
            () = &mut over => return,
            typed = talk.typed(), if listens => {
                listens = typed.is_some();
                if let Some(Typed { line, .. }) = typed
                    && !board.takes(&line)
                    && !line.is_empty()
                {
                    drop(talk.say(if is_off(&line) { NOT_ON } else { NOTHING_WAITS }));
                }
            }
            () = board.news() => board.shows(&mut talk),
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
    board: Board,
    hands: Hands<W, S>,
    done: Receiver<Done>,
}

impl<W: Write, S: Source> Terminal<W, S> {
    fn new(talk: Talk<W>, board: Board, source: S, person: Person) -> Self {
        let (tells, done) = channel::bounded("mesh.asks", MAX_DONE);
        let (source, start) = (Arc::new(source), Instant::now());
        let hands = Hands { talk, start, source, person, tells, check: None };
        Self { asks: Asks::default(), board, hands, done }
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
            let now = self.hands.now();
            if self.asks.due().is_some_and(|due| due <= now) {
                self.asks.tick(now, &mut self.hands);
            }
            let due = self.asks.due().map(|due| self.hands.start + due);
            tokio::select! {
                biased;
                () = &mut over => break,
                typed = self.hands.talk.typed(), if listens => {
                    listens = typed.is_some();
                    let now = self.hands.now();
                    match typed {
                        Some(Typed { line, .. }) if self.board.takes(&line) => {}
                        Some(Typed { line, at }) => {
                            let at = at.saturating_duration_since(self.hands.start);
                            self.asks.typed(&line, at, now, &mut self.hands);
                        }
                        None => self.asks.leave(now, &mut self.hands),
                    }
                }
                Some(done) = self.done.recv() => {
                    let now = self.hands.now();
                    match done {
                        Done::Checked(ended) => self.asks.checked(ended, now, &mut self.hands),
                        Done::Settled(key, went) => {
                            self.asks.settled(&key, went, now, &mut self.hands);
                        }
                    }
                }
                () = self.board.news() => self.board.shows(&mut self.hands.talk),
                line = next(&mut events, &says) => {
                    if let Some(line) = line {
                        drop(self.hands.talk.say(&line));
                    }
                    self.looks();
                }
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

    fn looks(&mut self) {
        let (open, now) = (self.hands.source.open(), self.hands.now());
        self.asks.look(open, now, &mut self.hands);
    }
}

/// Does what [`Asks`] says.
struct Hands<W: Write, S> {
    talk: Talk<W>,
    start: Instant,
    source: Arc<S>,
    person: Person,
    tells: Sender<Done>,
    /// The last check, and what ends once its window has gone.
    check: Option<(Arc<Question>, JoinHandle<()>)>,
}

impl<W: Write, S> Hands<W, S> {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }
}

impl<W: Write, S: Source> Out for Hands<W, S> {
    fn columns(&self) -> Option<usize> {
        self.talk.columns()
    }

    fn show(&mut self, lines: &str) -> bool {
        self.talk.say(lines).is_ok()
    }

    fn pose(&mut self, lines: &str) -> Option<Duration> {
        let since = self.talk.pose(lines).ok()?;
        Some(since.saturating_duration_since(self.start))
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

impl<W: Write, S> Drop for Hands<W, S> {
    fn drop(&mut self) {
        if let Some((question, _)) = &self.check {
            question.take_back();
        }
    }
}

#[cfg(test)]
pub(in crate::mesh) mod tests;
