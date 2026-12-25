//! The terminal over agents, a person and a system that a test plays. The clock stands still but
//! while everybody waits. `serve`'s tests have it over two real nodes.

use std::collections::VecDeque;
use std::future::ready;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender, sync_channel};
use std::sync::{Mutex, PoisonError};

use eileen_mesh::backend::Happened;
use eileen_mesh::node::MachineId;
use eileen_platform::{
    CheckQuestion, Deadline, FakePerson, PersonCheck, PlatformError, Subscription,
};
use tokio::sync::{Notify, oneshot};
use tokio::task::yield_now;
use tokio::time::{advance, sleep};

use super::super::answer::Rule;
use super::super::tests::{bash, wanted};
use super::super::words::LEAST_COLUMNS;
use super::super::{READ, visible};
use super::*;
use crate::mesh::mode::node::tests::{Homes, on};
use crate::mesh::mode::node::{Source as _, halves};
use crate::mesh::talk::Tty;
use crate::wiring::person::tests::Asked;

/// Long past any wait here: a test that gets there hangs.
pub(in crate::mesh) const HANG: Duration = Duration::from_secs(3_600);
pub(in crate::mesh) const ROOM: NonZeroUsize = NonZeroUsize::new(16).unwrap();

/// What the person sees.
#[derive(Clone, Default)]
pub(in crate::mesh) struct Screen(Arc<(Mutex<String>, Notify)>);

impl Screen {
    fn shown(&self) -> String {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Write for Screen {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.0.lock().unwrap().push_str(std::str::from_utf8(buf).unwrap());
        self.0.1.notify_one();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The person in front of it.
#[derive(Default)]
pub(in crate::mesh) struct Reader {
    pub(in crate::mesh) screen: Screen,
    /// How much of the screen they have read.
    read: usize,
}

impl Reader {
    /// Reads on until `words` are there, and gives all that stands before their end.
    pub(in crate::mesh) async fn until(&mut self, words: &str) -> String {
        let reads = async {
            loop {
                let shown = self.screen.shown();
                let new = shown.get(self.read..).unwrap_or_default();
                if let Some((before, _)) = new.split_once(words) {
                    return format!("{before}{words}");
                }
                self.screen.0.1.notified().await;
            }
        };
        let new = timeout(HANG, reads).await;
        let new = new.unwrap_or_else(|_| panic!("no {words:?} in {:?}", self.screen.shown()));
        self.read += new.len();
        new
    }
}

/// What the agents want, and what they were told.
#[derive(Default)]
struct Agents {
    open: Mutex<Vec<Request>>,
    told: Mutex<Vec<Answer>>,
    /// How the next answers go. Without one they get there.
    ways: Mutex<VecDeque<MeshError>>,
}

impl Agents {
    fn told(&self) -> Vec<Answer> {
        self.told.lock().unwrap().clone()
    }
}

impl Source for Arc<Agents> {
    fn open(&self) -> Vec<Request> {
        self.open.lock().unwrap().clone()
    }

    fn settle(
        &self,
        request: &Request,
        answer: Answer,
    ) -> impl Future<Output = Result<(), MeshError>> + Send {
        self.told.lock().unwrap().push(answer);
        let fails = self.ways.lock().unwrap().pop_front();
        if fails.is_none() {
            self.open.lock().unwrap().retain(|open| open != request);
        }
        ready(fails.map_or(Ok(()), Err))
    }
}

/// A terminal that runs, and all around it.
struct Table {
    person: Reader,
    keys: Option<Sender<Typed>>,
    agents: Arc<Agents>,
    events: broadcast::Sender<MeshEvent>,
    asked: Asked,
    /// Told each time the system's window opens.
    opens: Arc<Notify>,
    _watching: Subscription,
    over: oneshot::Sender<()>,
    runs: JoinHandle<()>,
}

/// A line for whoever goes. The other events here say only that something is to be looked at.
fn says(event: &MeshEvent) -> Option<String> {
    matches!(event.what, Happened::Away).then(|| "studio is away.".to_owned())
}

impl Table {
    /// Starts where `open` is wanted already.
    fn new(open: Vec<Request>) -> Self {
        let asked = Asked::new();
        let system = asked.person();
        Self::of(open, asked, system, |talk| talk)
    }

    /// The same with another system, which holds the lock of `asked`, and at this terminal.
    fn of(
        open: Vec<Request>,
        asked: Asked,
        system: Person,
        at: impl FnOnce(Talk<Screen>) -> Talk<Screen>,
    ) -> Self {
        Self::with(Board::default(), open, asked, system, at)
    }

    /// The same with this board.
    fn with(
        board: Board,
        open: Vec<Request>,
        asked: Asked,
        system: Person,
        at: impl FnOnce(Talk<Screen>) -> Talk<Screen>,
    ) -> Self {
        let agents = Arc::new(Agents { open: Mutex::new(open), ..Agents::default() });
        let (keys, typed) = channel::bounded("test.typed", ROOM);
        let (events, news) = channel::broadcast(ROOM);
        let (over, ended) = oneshot::channel();
        let person = Reader::default();
        let opens = Arc::new(Notify::new());
        let opened = Arc::clone(&opens);
        let watching = asked.check.watch(Box::new(move |_| opened.notify_one()));
        let talk = at(Talk::new(typed, person.screen.clone()));
        let terminal = Terminal::new(talk, board, Arc::clone(&agents), system);
        let ends = async { drop(ended.await) };
        let runs = spawn("test.terminal", terminal.runs(news, says, ends));
        let keys = Some(keys);
        Self { person, keys, agents, events, asked, opens, _watching: watching, over, runs }
    }

    fn happens(&self, what: Happened) {
        let machine = MachineId::from_random([7; 16]);
        assert!(self.events.send(MeshEvent { machine, what }).is_ok());
    }

    /// An agent wants this too.
    fn wants(&self, request: Request) {
        self.agents.open.lock().unwrap().push(request);
        self.happens(Happened::Up);
    }

    async fn until(&mut self, words: &str) -> String {
        self.person.until(words).await
    }

    /// Types a line, once what was read last was there for long enough.
    async fn types(&self, line: &str) {
        sleep(READ).await;
        self.sends(Typed::now(line)).await;
    }

    async fn sends(&self, typed: Typed) {
        self.keys.as_ref().unwrap().send(typed).await.unwrap();
    }

    /// Reads the next request, types `yes`, and waits for the system's window.
    async fn says_yes(&mut self) {
        self.until("a few words for the agent.").await;
        self.types("yes").await;
        self.until("type `no` here.").await;
        timeout(HANG, self.opens.notified()).await.unwrap();
    }

    async fn ends(self) -> (Arc<Agents>, Asked) {
        self.over.send(()).unwrap();
        timeout(HANG, self.runs).await.unwrap().unwrap();
        (self.agents, self.asked)
    }
}

pub(in crate::mesh) fn run(number: u64) -> Request {
    wanted(1, number, bash(&format!("run {number}")))
}

#[tokio::test(start_paused = true)]
async fn a_yes_goes_to_the_agent_once_the_system_has_checked_the_person() {
    // Wanted before this program started.
    let mut table = Table::new(vec![run(1)]);
    assert!(table.until("asks for your yes.").await.starts_with('\u{7}'), "the bell rings");
    table.says_yes().await;
    assert_eq!(table.agents.told(), [], "a typed yes is none");
    assert!(table.asked.check.answer(CheckAnswer::Allowed));
    table.until("Claude on studio (fix-login) was told yes.").await;
    assert_eq!(table.agents.told(), [Answer::Yes(Yes::Once)]);
    // The next one comes with an event, and its answer has to be sent twice.
    table.agents.ways.lock().unwrap().push_back(MeshError::NoAnswer);
    table.wants(run(2));
    table.until("run 2").await;
    table.types("no, use the tests").await;
    table.until("that computer gave no answer in time").await;
    table.types("no").await;
    table.until("was told no.").await;
    let words = Answer::No(Some("use the tests".to_owned()));
    let (agents, asked) = table.ends().await;
    assert_eq!(agents.told(), [Answer::Yes(Yes::Once), words, Answer::No(None)]);
    assert_eq!(asked.check.asked().len(), 1, "a no needs no check");
}

#[tokio::test(start_paused = true)]
async fn the_end_takes_the_open_check_back_and_waits_for_its_window() {
    let mut table = Table::new(vec![run(1)]);
    table.says_yes().await;
    assert!(table.asked.check.is_open());
    let (agents, asked) = table.ends().await;
    assert!(!asked.check.is_open());
    assert_eq!(agents.told(), []);
}

#[tokio::test(start_paused = true)]
async fn no_check_stays_open_without_its_terminal() {
    let mut table = Table::new(vec![run(1)]);
    table.says_yes().await;
    table.runs.abort();
    let goes = async {
        while table.asked.check.is_open() {
            yield_now().await;
        }
    };
    timeout(HANG, goes).await.unwrap();
    assert_eq!(table.agents.told(), []);
}

#[tokio::test(start_paused = true)]
async fn a_check_that_the_system_does_not_open_leaves_the_request_standing() {
    let mut table = Table::new(vec![run(1)]);
    let why = PlatformError::Refused { what: "the check", reason: "the screen is locked" };
    table.asked.check.set_cannot_ask(Some(why));
    table.until("asks for your yes.").await;
    table.types("yes").await;
    table.until("the screen is locked.").await;
    table.asked.check.set_cannot_ask(None);
    table.asked.check.set_person(FakePerson::Answers(CheckAnswer::Allowed));
    table.types("yes").await;
    table.until("was told yes.").await;
    assert_eq!(table.agents.told(), [Answer::Yes(Yes::Once)]);
}

/// The reader's thread takes lines while this terminal stands still, and gives them on later.
#[tokio::test(start_paused = true)]
async fn a_line_counts_from_when_it_was_typed_and_not_from_when_it_comes() {
    let mut table = Table::new(vec![run(1)]);
    table.until("a few words for the agent.").await;
    let early = Typed::now("yes");
    sleep(READ).await;
    table.sends(early).await;
    table.until("so it does not count.").await;
    // Nor does one from before this program.
    let mut table = Table::new(vec![run(1)]);
    table.until("a few words for the agent.").await;
    sleep(READ).await;
    let old = Instant::now().checked_sub(Duration::from_mins(1)).unwrap();
    table.sends(Typed { line: "no".to_owned(), at: old }).await;
    table.until("so it does not count.").await;
    assert_eq!(table.agents.told(), []);
}

/// A terminal that says how many columns it has.
#[derive(Debug)]
struct Wide(Arc<AtomicUsize>);

impl Tty for Wide {
    fn columns(&self) -> Option<usize> {
        Some(self.0.load(Ordering::Relaxed))
    }

    fn settles(&self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_request_waits_for_a_window_that_has_room_and_then_fits_it() {
    let columns = Arc::new(AtomicUsize::new(LEAST_COLUMNS - 1));
    let (asked, wide) = (Asked::new(), Wide(Arc::clone(&columns)));
    let system = asked.person();
    let mut table = Table::of(vec![run(1)], asked, system, |talk| talk.at(Box::new(wide)));
    table.until("press Enter.\n").await;
    columns.store(LEAST_COLUMNS, Ordering::Relaxed);
    table.types("").await;
    let read = table.until("for the agent.\n").await;
    assert!(read.contains("run 1"), "{read}");
    assert!(read.lines().all(|line| visible::columns(line) <= LEAST_COLUMNS), "{read}");
}

/// A system whose window goes only when the test lets it, whatever it is told.
#[derive(Clone)]
struct Slow(Arc<SlowWindow>);

struct SlowWindow {
    goes: Mutex<mpsc::Receiver<CheckAnswer>>,
    opens: Notify,
    taken_back: Notify,
}

impl Slow {
    fn new() -> (SyncSender<CheckAnswer>, Self) {
        let (lets_go, goes) = sync_channel(1);
        let (opens, taken_back) = (Notify::new(), Notify::new());
        (lets_go, Self(Arc::new(SlowWindow { goes: Mutex::new(goes), opens, taken_back })))
    }
}

impl PersonCheck for Slow {
    fn can_ask(&self) -> Result<(), PlatformError> {
        Ok(())
    }

    fn question(&self, _words: CheckWords, _by: CheckBy) -> Arc<dyn CheckQuestion> {
        Arc::<SlowWindow>::clone(&self.0)
    }
}

impl CheckQuestion for SlowWindow {
    fn ask(&self, _deadline: Deadline) -> Result<CheckAnswer, PlatformError> {
        self.opens.notify_one();
        // A test that has failed lets it go too.
        Ok(self.goes.lock().unwrap().recv().unwrap_or(CheckAnswer::Closed))
    }

    fn take_back(&self) {
        self.taken_back.notify_one();
    }
}

/// The lock on the person goes with the window, so another program of Eileen's would open its own
/// beside it.
#[tokio::test(start_paused = true)]
async fn the_end_waits_for_a_window_that_is_slow_to_go_but_not_for_ever() {
    for goes in [true, false] {
        let (lets_go, slow) = Slow::new();
        let asked = Asked::new();
        let system = Person::new(Arc::new(slow.clone()), asked.lock());
        let mut table = Table::of(vec![run(1)], asked, system, |talk| talk);
        table.until("a few words for the agent.").await;
        table.types("yes").await;
        timeout(HANG, slow.0.opens.notified()).await.unwrap();
        table.over.send(()).unwrap();
        timeout(HANG, slow.0.taken_back.notified()).await.unwrap();
        assert!(!has_ended(&table.runs).await, "its window is still there");
        if goes {
            lets_go.send(CheckAnswer::Closed).unwrap();
            timeout(HANG, table.runs).await.unwrap().unwrap();
        } else {
            // The clock moves only by hand while the window holds its thread.
            advance(WINDOW_GOES).await;
            assert!(has_ended(&table.runs).await, "one that never goes holds up the end");
        }
    }
}

/// Whether it ends without any more time.
async fn has_ended(runs: &JoinHandle<()>) -> bool {
    for _ in 0..100 {
        yield_now().await;
    }
    runs.is_finished()
}

#[tokio::test(start_paused = true)]
async fn a_yes_with_words_does_not_open_the_systems_window() {
    let mut table = Table::new(vec![run(1)]);
    table.until("a few words for the agent.").await;
    table.types("yes, but only the tests").await;
    table.until("run 1").await;
    table.says_yes().await;
    assert_eq!(table.asked.check.asked().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn who_comes_and_goes_is_told_beside_the_requests() {
    let mut table = Table::new(Vec::new());
    table.happens(Happened::Away);
    table.until("studio is away.\n").await;
    let mut request = run(1);
    request.want.waits_s = 60;
    table.wants(request);
    table.until("asks for your yes.").await;
    table.happens(Happened::Away);
    table.until("studio is away.\n").await;
    // Its computer says nothing more, so the time runs here.
    table.until("in time, which is a no.").await;
    table.ends().await;
}

#[tokio::test]
async fn who_comes_and_goes_is_told_where_nobody_is_asked() {
    let (events, news) = channel::broadcast(ROOM);
    let (over, ended) = oneshot::channel::<()>();
    let machine = MachineId::from_random([7; 16]);
    for what in [Happened::Up, Happened::Away] {
        assert!(events.send(MeshEvent { machine: machine.clone(), what }).is_ok());
    }
    let mut person = Reader::default();
    let talk = Talk::nobody(person.screen.clone());
    // On the thread that it has.
    let ends = async { drop(ended.await) };
    let terminal = starts(talk, None, Board::default(), news, says, ends);
    assert_eq!(person.until("away.\n").await, "studio is away.\n");
    over.send(()).unwrap();
    timeout(HANG, terminal).await.unwrap().unwrap();
}

/// This computer is the home of some agents, and runs those of another one.
#[tokio::test(start_paused = true)]
async fn what_ends_the_bypass_mode_here_is_no_answer_to_a_request() {
    let (asked, homes) = (Asked::new(), Homes::default());
    let (link, board) = halves(homes.clone());
    let link = spawn("test.modes", link.runs());
    let system = asked.person();
    let mut table = Table::with(board, vec![run(1)], asked, system, |talk| talk);
    table.until("a few words for the agent.").await;
    homes.say(vec![on(1, None)]);
    table.until("Type `off` to end it.").await;
    table.types("off").await;
    table.until("The bypass mode is over for the agents from desk.").await;
    assert_eq!(homes.now(), []);
    // It stands as before, and this is no answer to it either.
    table.types("off").await;
    table.until("Type ").await;
    assert_eq!(table.agents.told(), []);
    table.types("no").await;
    table.until("was told no.").await;
    let (agents, _) = table.ends().await;
    assert_eq!(agents.told(), [Answer::No(None)]);
    timeout(HANG, link).await.unwrap().unwrap();
}

#[tokio::test(start_paused = true)]
async fn whoever_sits_where_nobody_is_asked_sees_the_bypass_mode_and_ends_it() {
    let homes = Homes::default();
    let (link, board) = halves(homes.clone());
    let link = spawn("test.modes", link.runs());
    let (keys, typed) = channel::bounded("test.typed", ROOM);
    let (_events, news) = channel::broadcast(ROOM);
    let (over, ended) = oneshot::channel::<()>();
    let mut person = Reader::default();
    let talk = Talk::new(typed, person.screen.clone());
    let ends = async { drop(ended.await) };
    let runs = spawn("test.terminal", runs(talk, None, board, news, says, ends));
    let enter = |line| keys.try_send(Typed::now(line)).unwrap();
    enter("off");
    assert_eq!(person.until("\n").await, "The bypass mode is not on here.\n");
    enter("Hello?");
    assert_eq!(person.until("\n").await, "Nothing waits for your answer.\n");
    // Whoever only presses Enter wants to know nothing.
    enter("");
    yield_now().await;
    homes.say(vec![on(1, None)]);
    let shown = person.until("Type `off` to end it.\n").await;
    assert!(shown.starts_with("The bypass mode is on for the agents from desk"), "{shown}");
    enter("stop");
    person
        .until("The bypass mode is over for the agents from desk. What already runs goes on.\n")
        .await;
    assert_eq!(homes.now(), []);
    // It is shown also where nobody can type any more.
    drop(keys);
    homes.say(vec![on(2, None)]);
    let shown = person.until("and nobody is asked.\n").await;
    assert!(shown.starts_with("The bypass mode is on for the agents from desk"), "{shown}");
    over.send(()).unwrap();
    timeout(HANG, runs).await.unwrap().unwrap();
    timeout(HANG, link).await.unwrap().unwrap();
}

#[tokio::test(start_paused = true)]
async fn once_the_input_ends_an_agent_hears_a_no_at_once() {
    let mut table = Table::new(Vec::new());
    table.keys = None;
    table.until("Nobody can type here any more").await;
    table.wants(run(1));
    let told = async {
        while table.agents.told().is_empty() {
            yield_now().await;
        }
    };
    timeout(HANG, told).await.unwrap();
    let (agents, _) = table.ends().await;
    assert_eq!(agents.told(), [Answer::Rule(Rule::Nobody.for_the_agent())]);
}

#[test]
fn only_a_yes_allows_and_each_answer_says_whose_it_is() {
    let words = || "use the tests".to_owned();
    let (once, same, no) = (PermitAnswer::AllowOnce, PermitAnswer::AllowSame, PermitAnswer::Deny);
    assert_eq!(permit_of(Answer::Yes(Yes::Once)), (once, PermitBy::Person, None));
    assert_eq!(permit_of(Answer::Yes(Yes::Always)), (same, PermitBy::Person, None));
    assert_eq!(permit_of(Answer::No(None)), (no, PermitBy::Person, None));
    assert_eq!(permit_of(Answer::No(Some(words()))), (no, PermitBy::Person, Some(words())));
    assert_eq!(permit_of(Answer::Rule("use the tests")), (no, PermitBy::Rule, Some(words())));
}
