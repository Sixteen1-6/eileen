//! The terminal over agents, a person and a system that a test plays. The clock stands still but
//! while everybody waits. `serve`'s tests have it over two real nodes.

use std::collections::VecDeque;
use std::future::ready;
use std::io;
use std::mem;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender, sync_channel};
use std::sync::{Mutex, PoisonError};

use eileen_contracts::mesh::{BypassCovers, BypassEnds};
use eileen_mesh::backend::Happened;
use eileen_mesh::roster::Roster;
use eileen_platform::{
    CheckQuestion, Deadline, FakePerson, PersonCheck, PlatformError, Subscription,
};
use eileen_stdx::clock::ManualClock;
use eileen_stdx::ids::SeqIds;
use tokio::sync::{Notify, oneshot};
use tokio::task::yield_now;
use tokio::time::{advance, sleep};

use super::super::answer::Rule;
pub(in crate::mesh) use super::super::record::tests::{Folder, NOW};
use super::super::tests::{bash, wanted};
use super::super::words::LEAST_COLUMNS;
use super::super::{READ, SOON, visible};
use super::*;
use crate::mesh::talk::Tty;
use crate::wiring::person::tests::Asked;

/// Long past any wait here: a test that gets there hangs.
pub(in crate::mesh) const HANG: Duration = Duration::from_secs(3_600);
pub(in crate::mesh) const ROOM: NonZeroUsize = NonZeroUsize::new(16).unwrap();

/// What the person sees.
#[derive(Clone, Default)]
pub(in crate::mesh) struct Screen(Arc<(Mutex<String>, Notify)>);

impl Screen {
    pub(in crate::mesh) fn shown(&self) -> String {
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

/// The computer of every agent here.
fn studio() -> MachineId {
    MachineId::from_random([7; 16])
}

/// What the agents want, and what they were told.
struct Agents {
    open: Mutex<Vec<Request>>,
    told: Mutex<Vec<Answer>>,
    /// How the next answers go. Without one they get there.
    ways: Mutex<VecDeque<MeshError>>,
    /// What their computer heard last that is allowed there, and what it says of it.
    allowed: Mutex<Vec<Bypass>>,
    shows: Mutex<Shows>,
    turns: Notify,
    /// Where it is put on record what that lets through.
    folder: Folder,
}

impl Agents {
    fn new(open: Vec<Request>) -> Self {
        Self {
            open: Mutex::new(open),
            told: Mutex::default(),
            ways: Mutex::default(),
            allowed: Mutex::default(),
            shows: Mutex::new(Shows::NotYet),
            turns: Notify::new(),
            folder: Folder::new(),
        }
    }

    fn told(&self) -> Vec<Answer> {
        self.told.lock().unwrap().clone()
    }

    fn allowed(&self) -> Vec<Bypass> {
        self.allowed.lock().unwrap().clone()
    }

    /// Their computer says this now of whatever is allowed there.
    fn says(&self, shows: Shows) {
        *self.shows.lock().unwrap() = shows;
        self.turns.notify_one();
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
        if matches!(answer, Answer::Mode(_)) {
            let row = format!("allowed {}", request.number);
            assert!(self.folder.rows().contains(&row), "it goes before it is on record");
        }
        self.told.lock().unwrap().push(answer);
        let fails = self.ways.lock().unwrap().pop_front();
        if fails.is_none() {
            self.open.lock().unwrap().retain(|open| open != request);
        }
        ready(fails.map_or(Ok(()), Err))
    }

    fn computers(&self) -> Vec<Computer> {
        vec![Computer { machine: studio(), label: "studio".to_owned() }]
    }

    fn agents(&self) -> Vec<Started> {
        Vec::new()
    }

    fn allows(&self, machine: &MachineId, all: Vec<Bypass>) {
        assert_eq!(*machine, studio());
        *self.allowed.lock().unwrap() = all;
    }

    fn shown(&self, _machine: &MachineId, id: BypassId) -> Shows {
        let is_allowed = self.allowed().iter().any(|one| one.id == id);
        if is_allowed { *self.shows.lock().unwrap() } else { Shows::No }
    }

    async fn turned(&self) {
        self.turns.notified().await;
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

/// What goes on beside it: a line at once, and one for whoever goes. The other events here say only
/// that something is to be looked at.
struct Beside {
    begins: bool,
    events: broadcast::Receiver<MeshEvent>,
}

impl Beside {
    fn of(events: &broadcast::Sender<MeshEvent>) -> Self {
        Self { begins: true, events: events.subscribe() }
    }

    async fn next(&mut self) -> String {
        if mem::take(&mut self.begins) {
            return "Mesh runs.".to_owned();
        }
        while let Ok(event) = self.events.recv().await {
            if matches!(event.what, Happened::Away) {
                return "studio is away.".to_owned();
            }
        }
        pending().await
    }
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
        Self::beside(Vec::new(), open, asked, system, at)
    }

    /// The same beside other sides, in a window with a title.
    fn in_a_window(sides: Sides<Screen>) -> Self {
        let (asked, xterm) = (Asked::new(), |name: &str| (name == "TERM").then(|| "xterm".into()));
        let system = asked.person();
        Self::beside(sides, Vec::new(), asked, system, |talk| talk.titled(xterm))
    }

    fn beside(
        mut sides: Sides<Screen>,
        open: Vec<Request>,
        asked: Asked,
        system: Person,
        at: impl FnOnce(Talk<Screen>) -> Talk<Screen>,
    ) -> Self {
        let agents = Arc::new(Agents::new(open));
        let (keys, typed) = channel::bounded("test.typed", ROOM);
        let (events, looks) = channel::broadcast(ROOM);
        let mut beside = Beside::of(&events);
        let (over, ended) = oneshot::channel();
        let person = Reader::default();
        let opens = Arc::new(Notify::new());
        let opened = Arc::clone(&opens);
        let watching = asked.check.watch(Box::new(move |_| opened.notify_one()));
        let talk = at(Talk::new(typed, person.screen.clone()));
        let keeps = Keeps {
            record: Record::new(&agents.folder.0),
            clock: Arc::new(ManualClock::new(NOW)),
            ids: Arc::new(SeqIds::new(1)),
        };
        sides.push(Box::new(Asking::new(Arc::clone(&agents), system, keeps)));
        let ends = async { drop(ended.await) };
        let says = async move || beside.next().await;
        let runs = spawn("test.terminal", runs(talk, sides, looks, says, ends));
        let keys = Some(keys);
        Self { person, keys, agents, events, asked, opens, _watching: watching, over, runs }
    }

    fn happens(&self, what: Happened) {
        assert!(self.events.send(MeshEvent { machine: studio(), what }).is_ok());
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

    /// Has everything allowed for five minutes, and reads that it is.
    async fn allows_everything(&mut self) {
        self.types("allow everything on studio for 5 minutes").await;
        self.until("ends it at any time.\n").await;
        timeout(HANG, self.opens.notified()).await.unwrap();
        assert_eq!(self.agents.allowed(), [], "a typed line allows nothing");
        assert!(self.asked.check.answer(CheckAnswer::Allowed));
        self.until("From now on everything is allowed on studio, for 5 minutes.").await;
    }

    /// What the agents were told, once they were.
    async fn told(&self) -> Vec<Answer> {
        let told = async {
            while self.agents.told().is_empty() {
                yield_now().await;
            }
        };
        timeout(HANG, told).await.unwrap();
        self.agents.told()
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
    table.until("Mesh runs.\n").await;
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
    let (events, looks) = channel::broadcast(ROOM);
    let mut beside = Beside::of(&events);
    let (over, ended) = oneshot::channel::<()>();
    let machine = MachineId::from_random([7; 16]);
    for what in [Happened::Up, Happened::Away] {
        assert!(events.send(MeshEvent { machine: machine.clone(), what }).is_ok());
    }
    let mut person = Reader::default();
    let talk = Talk::nobody(person.screen.clone());
    let says = async move || beside.next().await;
    // On the thread that it has.
    let terminal = starts(talk, Vec::new(), looks, says, async { drop(ended.await) });
    assert_eq!(person.until("away.\n").await, "Mesh runs.\nstudio is away.\n");
    over.send(()).unwrap();
    timeout(HANG, terminal).await.unwrap().unwrap();
}

#[tokio::test]
async fn a_line_that_is_for_no_side_is_answered_too() {
    let (keys, typed) = channel::bounded("test.typed", ROOM);
    let (events, looks) = channel::broadcast(ROOM);
    let mut beside = Beside::of(&events);
    let (over, ended) = oneshot::channel::<()>();
    let mut person = Reader::default();
    let talk = Talk::new(typed, person.screen.clone());
    let says = async move || beside.next().await;
    let terminal = starts(talk, Vec::new(), looks, says, async { drop(ended.await) });
    person.until("Mesh runs.\n").await;
    // Whoever only presses Enter wants to know nothing.
    for line in ["off", "", "Hello?"] {
        keys.try_send(Typed::now(line)).unwrap();
    }
    assert_eq!(person.until("answer.\n").await, format!("{IS_OFF}\n{NOTHING_WAITS}\n"));
    over.send(()).unwrap();
    timeout(HANG, terminal).await.unwrap().unwrap();
}

/// Another side of the same terminal, as where this computer runs the agents of another home too.
#[derive(Default)]
struct Other {
    /// What is on there, and what tells of it.
    there: Arc<(Mutex<Vec<On>>, Notify)>,
    shown: Vec<On>,
}

impl Side<Screen> for Other {
    fn news(&mut self) -> Later<'_, ()> {
        Box::pin(self.there.1.notified())
    }

    fn shows(&mut self, _talk: &mut Talk<Screen>) {
        self.shown.clone_from(&self.there.0.lock().unwrap());
    }

    fn on(&mut self) -> Vec<On> {
        self.shown.clone()
    }

    fn off(&mut self, _talk: &mut Talk<Screen>) -> bool {
        self.there.0.lock().unwrap().clear();
        !self.shown.is_empty()
    }
}

#[tokio::test(start_paused = true)]
async fn one_title_says_what_is_on_and_one_off_ends_it_on_every_side() {
    let other = Other::default();
    let there = Arc::clone(&other.there);
    let mut table = Table::in_a_window(vec![Box::new(other)]);
    for (is_on_here, is_on_there, title, line) in [
        (true, false, "5 minutes left: everything allowed on studio", "off"),
        (false, true, "until you turn it off: everything allowed for desk", "off"),
        (true, true, "until you turn it off: everything allowed for desk and 1 more", "off"),
        (false, false, "", "off"),
        // This is about the agents that ask here.
        (true, false, "5 minutes left: everything allowed on studio", "ask again"),
    ] {
        if is_on_there {
            let what = "everything allowed for desk".to_owned();
            there.0.lock().unwrap().push(On { what, left: None });
            there.1.notify_one();
        }
        if is_on_here {
            table.allows_everything().await;
        }
        if !title.is_empty() {
            table.until(&titled(title)).await;
        }
        table.types(line).await;
        table.types("Hello?").await;
        let read = table.until(NOTHING_WAITS).await;
        let ends_here = read.contains("Everything is no longer allowed on studio.");
        let is_any = is_on_here || is_on_there;
        assert_eq!((ends_here, read.contains(IS_OFF)), (is_on_here, !is_any), "{title}: {read}");
        assert_eq!(read.contains(&titled("")), is_any, "{title}: {read}");
        assert_eq!(table.agents.allowed(), []);
        assert!(there.0.lock().unwrap().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn once_the_input_ends_an_agent_hears_a_no_at_once() {
    let mut table = Table::new(Vec::new());
    table.keys = None;
    table.until("Nobody can type here any more").await;
    table.wants(run(1));
    assert_eq!(table.told().await, [Answer::Rule(Rule::Nobody.for_the_agent())]);
    table.ends().await;
}

/// What a terminal is sent for its window to have this title.
fn titled(title: &str) -> String {
    format!("\u{1b}]0;{title}\u{7}")
}

#[tokio::test(start_paused = true)]
async fn the_mode_lets_a_call_through_once_its_computer_shows_it_and_that_is_on_record() {
    let mut table = Table::in_a_window(Vec::new());
    table.allows_everything().await;
    let id = BypassId::from_parts(1, 1);
    let ends = BypassEnds::After { seconds: 5 * 60 };
    assert_eq!(table.agents.allowed(), [Bypass { id, covers: BypassCovers::All, ends }]);
    let title = titled("5 minutes left: everything allowed on studio");
    table.until(&title).await;

    table.wants(run(1));
    for _ in 0..100 {
        yield_now().await;
    }
    assert_eq!(table.agents.told(), [], "nothing shows it there yet");
    // No event says that this changed, and the next look at the clock is a second away.
    let before = Instant::now();
    table.agents.says(Shows::Yes);
    assert_eq!(table.told().await, [Answer::Mode(id)]);
    assert_eq!(Instant::now(), before);

    let screen = table.person.screen.clone();
    let (agents, asked) = table.ends().await;
    assert_eq!(agents.allowed(), [], "it ends there too");
    assert_eq!(agents.folder.rows(), ["began", "allowed 1", "ended stopped"]);
    let [(_, CheckBy::Finger, _)] = asked.check.asked()[..] else { panic!("one finger for all") };
    let shown = screen.shown();
    assert!(shown.rfind(&titled("")) > shown.rfind(&title), "the old title is not back: {shown:?}");
}

#[tokio::test(start_paused = true)]
async fn the_mode_ends_with_its_time_although_nothing_else_happens() {
    let mut table = Table::in_a_window(Vec::new());
    table.agents.says(Shows::Yes);
    let before = Instant::now();
    table.allows_everything().await;
    for left in ["4 minutes", "1 minute", "less than a minute"] {
        table.until(&titled(&format!("{left} left: everything allowed on studio"))).await;
    }
    table.until("no longer allowed on studio: the time is over.").await;
    let took = before.elapsed().checked_sub(Duration::from_mins(5)).unwrap();
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert_eq!(table.agents.allowed(), []);
    assert_eq!(table.agents.folder.rows(), ["began", "ended time"]);
    table.wants(run(1));
    table.until("asks for your yes.").await;
}

/// The reader's thread takes the line while this terminal stands still, and then all is due at once.
#[tokio::test(start_paused = true)]
async fn off_comes_before_a_yes_that_would_go_again() {
    let mut table = Table::new(Vec::new());
    table.agents.says(Shows::Yes);
    table.allows_everything().await;
    table.agents.ways.lock().unwrap().push_back(MeshError::NoAnswer);
    table.wants(run(1));
    let told = table.told().await;
    // The news that it did not get there.
    for _ in 0..100 {
        yield_now().await;
    }
    table.sends(Typed::now("off")).await;
    advance(SOON).await;
    table.until("Everything is no longer allowed on studio").await;
    table.until("asks for your yes.").await;
    assert_eq!(table.agents.told(), told, "it goes again after `off`");
}

#[tokio::test(start_paused = true)]
async fn what_cannot_be_put_on_record_is_not_allowed() {
    let mut table = Table::new(Vec::new());
    std::fs::remove_dir(&table.agents.folder.0).unwrap();
    table.types("allow everything").await;
    table.until("nothing changed.").await;
    // Nor is what comes after the record is lost.
    std::fs::create_dir_all(&table.agents.folder.0).unwrap();
    table.agents.says(Shows::Yes);
    table.allows_everything().await;
    std::fs::remove_dir_all(&table.agents.folder.0).unwrap();
    table.wants(run(1));
    table.until("asks for your yes.").await;
    assert_eq!((table.agents.told(), table.agents.allowed()), (Vec::new(), Vec::new()));
}

#[test]
fn everything_can_be_allowed_on_those_computers_alone_that_take_orders_from_here() {
    let mut roster = Roster::new([1; 16], [1; 32]).unwrap();
    for (number, label, reach, was_there) in [
        (2, "gives orders", Some("desk:46370"), true),
        (3, "takes orders", None, true),
        (4, "was never there", None, false),
    ] {
        let other = Roster::new([number; 16], [number; 32]).unwrap();
        let key = other.keys().public();
        roster.pair(key, label, reach).unwrap();
        if was_there {
            roster.met(key, other.machine()).unwrap();
        }
    }
    let there = take_orders(roster.paired().iter());
    let labels: Vec<_> = there.iter().map(|one| one.label.as_str()).collect();
    assert_eq!(labels, ["takes orders"]);
}

#[test]
fn only_a_yes_allows_and_each_answer_says_whose_it_is() {
    let words = || "use the tests".to_owned();
    let (once, same, no) = (PermitAnswer::AllowOnce, PermitAnswer::AllowSame, PermitAnswer::Deny);
    let (person, mode) = (PermitBy::Person, PermitBy::Bypass);
    let mut blocked = run(1);
    blocked.want.needs = vec![WantNeed::Finger, WantNeed::Bypass];
    let by_mode = || Answer::Mode(BypassId::from_parts(1, 1));
    for (request, answer, goes) in [
        (run(1), Answer::Yes(Yes::Once), (once, person, None)),
        (run(1), Answer::Yes(Yes::Always), (same, person, None)),
        (run(1), Answer::No(None), (no, person, None)),
        (run(1), Answer::No(Some(words())), (no, person, Some(words()))),
        (run(1), Answer::Rule("use the tests"), (no, PermitBy::Rule, Some(words()))),
        (run(1), by_mode(), (once, mode, None)),
        // The finger is asked for as well, but only the mode opens it.
        (blocked.clone(), Answer::Yes(Yes::Once), (once, mode, None)),
        (blocked.clone(), Answer::No(None), (no, person, None)),
        (blocked, by_mode(), (once, mode, None)),
    ] {
        assert_eq!(permit_of(&request, answer.clone()), goes, "{answer:?}");
    }
}
