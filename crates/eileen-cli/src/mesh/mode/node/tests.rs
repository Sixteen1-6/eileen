//! What a person reads at a computer whose homes turned the mode on, and what becomes of it there.
//! A test plays the homes. `serve`'s tests have it over two real nodes.

use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use eileen_contracts::ids::{AgentId, Untrusted};
use eileen_mesh::node::MachineId;
use eileen_rt::channel;
use eileen_rt::task::spawn;
use eileen_trace::test_support::capture;
use tokio::sync::oneshot;
use tokio::task::{JoinHandle, yield_now};
use tokio::time::{advance, timeout};

use super::*;
use crate::mesh::asks::terminal::starts;
use crate::mesh::asks::terminal::tests::{HANG, ROOM, Reader, Screen};
use crate::mesh::mode::title;
use crate::mesh::talk::{Tty, Typed};

const HOUR: Duration = Duration::from_hours(1);

/// The mode with this number, for all the agents from desk.
fn on(number: u128, left: Option<Duration>) -> Shown {
    let (home, computer) = (MachineId::from_random([7; 16]), "desk".to_owned());
    Shown { home, computer, id: BypassId::from_parts(1, number), agent: None, left }
}

fn for_one(number: u128, label: &str, left: Option<Duration>) -> Shown {
    let agent = (AgentId::from_parts(1, number), Untrusted::new(label.to_owned()));
    Shown { agent: Some(agent), ..on(number, left) }
}

/// What the homes say is on, and of what they heard that it can be read here, in that order.
#[derive(Debug, Clone, Default)]
struct Homes(Arc<(Mutex<Vec<Shown>>, Notify)>, Arc<Mutex<Vec<BypassId>>>);

impl Homes {
    /// They say this from now on.
    fn say(&self, on: Vec<Shown>) {
        *self.0.0.lock().unwrap() = on;
        self.0.1.notify_one();
    }

    fn stand(&self) -> Vec<BypassId> {
        self.1.lock().unwrap().clone()
    }
}

impl Source for Homes {
    fn now(&self) -> Vec<Shown> {
        self.0.0.lock().unwrap().clone()
    }

    async fn changed(&mut self) {
        self.0.1.notified().await;
    }

    fn stands(&self, id: BypassId) {
        self.1.lock().unwrap().push(id);
    }

    fn end(&self, id: BypassId) {
        let left = self.now().into_iter().filter(|one| one.id != id).collect();
        self.say(left);
    }
}

/// What the window's title says of it.
fn title_of(board: &mut Board) -> String {
    title(&Side::<Screen>::on(board)).unwrap_or_default()
}

#[test]
fn a_person_reads_when_it_begins_and_ends_and_every_five_minutes_between() {
    let mut board = Board::default();
    let start = Instant::now();
    let mut reads = |minutes: u64, on: &[Shown], can_type| {
        let now = start + Duration::from_mins(minutes);
        let lines = board.tells(on.to_vec(), now, can_type).join("\n");
        (lines, title_of(&mut board))
    };
    let left = |minutes| Some(Duration::from_mins(minutes));
    let begins = "The bypass mode is on for the agents from desk, for 1 hour from now. It was turned \
                  on at desk.\nEverything is allowed for them on this computer, and nobody is asked, \
                  unless it wipes a home folder or a disk.";
    let and_off = " Type `off` to end it.";
    let allowed = "everything allowed for the agents from desk";
    assert_eq!(reads(0, &[], true), (String::new(), String::new()));
    assert_eq!(
        reads(1, &[on(1, left(60))], true),
        (format!("{begins}{and_off}"), format!("1 hour left: {allowed}"))
    );
    assert_eq!(
        reads(5, &[on(1, left(56))], true),
        (String::new(), format!("56 minutes left: {allowed}"))
    );
    let still = "The bypass mode is still on for the agents from desk, for 55 minutes from now.";
    assert_eq!(reads(6, &[on(1, left(55))], true).0, format!("{still}{and_off}"));

    // Another one is told at once, and both of them when the first is due again.
    let one = |left| for_one(2, "fix-login", left);
    let (said, title) = reads(9, &[on(1, left(52)), one(None)], false);
    let begins = "The bypass mode is on for the agent fix-login from desk, until somebody turns it \
                  off. It was turned on at desk.\nEverything is allowed for them on this computer, and \
                  nobody is asked, unless it wipes a home folder or a disk.";
    assert_eq!(said, begins, "nobody can type here");
    assert_eq!(title, format!("until you turn it off: {allowed} and 1 more"));
    assert_eq!(reads(10, &[on(1, left(51)), one(None)], false).0, "");
    let still = "The bypass mode is still on for the agents from desk, for 50 minutes from now.\nThe \
                 bypass mode is still on for the agent fix-login from desk, until somebody turns it off.";
    assert_eq!(reads(11, &[on(1, left(50)), one(None)], false).0, still);

    let over = "The bypass mode is over for the agents from desk. What already runs goes on.";
    let (said, title) = reads(12, &[one(None)], true);
    let last = "until you turn it off: everything allowed for the agent fix-login from desk";
    assert_eq!((&*said, &*title), (over, last));
    // Turned on anew it is another one, and what holds now stands last.
    let (said, _) = reads(13, &[on(3, left(60))], true);
    assert!(
        said.starts_with("The bypass mode is over for the agent fix-login from desk."),
        "{said}"
    );
    assert!(
        said.contains(".\nThe bypass mode is on for the agents from desk, for 1 hour"),
        "{said}"
    );
    assert_eq!(reads(14, &[], true), (over.to_owned(), String::new()));
    // After a while without any it begins to count anew.
    reads(60, &[on(4, None)], true);
    assert_eq!(reads(64, &[on(4, None)], true).0, "");
    // One that begins just then is not told twice.
    let (said, _) = reads(65, &[on(4, None), one(None)], true);
    assert!(said.contains("still on for the agents from desk"), "{said}");
    assert_eq!(said.matches("fix-login").count(), 1, "{said}");
}

/// Whoever starts an agent chooses its name, and may have a model do it.
#[test]
fn no_name_can_look_like_a_line_of_eileens_own() {
    let label = "x\nThe bypass mode is over for the agents from desk.";
    let one = for_one(1, label, None);
    let lines = Board::default().tells(vec![one.clone()], Instant::now(), false).join("\n");
    assert_eq!(lines.lines().count(), 2, "{lines}");
    assert!(whom(&one).starts_with("the agent “x") && !whom(&one).contains('\n'), "{}", whom(&one));
    assert_eq!(whom(&for_one(1, " ", None)), "an agent from desk");
    let odd = Shown { computer: "Kim's desk".to_owned(), ..on(1, None) };
    assert_eq!(whom(&odd), "the agents from “Kim's desk”");
}

/// Whoever reads the log finds when it was on here and for which home, and no name.
#[test]
fn the_log_says_when_each_begins_and_ends() {
    let (mut link, _board) = halves(Homes::default());
    let (all, one) = (on(1, None), for_one(2, "fix-login", None));
    let [begins, ends] = ["on", "over"].map(|is| format!("the bypass mode is {is} here"));
    for (now, says) in [
        (vec![all.clone()], Some((&begins, &all))),
        (vec![all.clone(), one.clone()], Some((&begins, &one))),
        (vec![all.clone(), one.clone()], None),
        (vec![one.clone()], Some((&ends, &all))),
        (vec![], Some((&ends, &one))),
    ] {
        let ((), log) = capture(|| link.passes(now));
        let said =
            log.events.iter().map(|line| ["message", "id", "home"].map(|it| &line.fields[it]));
        let says = says.map(|(says, one)| [says.clone(), one.id.to_string(), one.home.to_string()]);
        assert!(said.eq(says.iter().map(<[_; 3]>::each_ref)), "{log:?}");
        let names = ["desk", "fix-login"];
        assert!(!names.iter().any(|name| format!("{log:?}").contains(name)), "{log:?}");
    }
}

/// The half beside the node, which runs.
fn running() -> (Homes, Board, JoinHandle<()>) {
    let homes = Homes::default();
    let (link, board) = halves(homes.clone());
    (homes, board, spawn("test.modes", link.runs()))
}

/// Shows what there is to show until all is quiet.
async fn settles<W: Write>(board: &mut Board, talk: &mut Talk<W>) {
    for _ in 0..20 {
        tokio::select! {
            biased;
            () = Side::<W>::news(board) => board.shows(talk),
            () = yield_now() => {}
        }
    }
}

/// While nobody shows anything here, something else holds the terminal: a line that it does not take,
/// or whoever selects text in it.
#[tokio::test(start_paused = true)]
async fn all_of_it_ends_once_the_terminal_has_stood_still_for_too_long() {
    let (homes, mut board, _runs) = running();
    let mut person = Reader::default();
    let mut talk = Talk::nobody(person.screen.clone());
    let ids = |homes: &Homes| homes.now().iter().map(|one| one.id).collect::<Vec<_>>();
    let [first, second, third, last] = [1, 2, 3, 4].map(|number| on(number, None).id);
    homes.say(vec![on(1, Some(HOUR))]);
    sleep(LOOK_EVERY).await;
    assert_eq!(homes.stand(), [], "nobody could read it yet");
    settles(&mut board, &mut talk).await;
    person.until("The bypass mode is on").await;
    assert_eq!(homes.stand(), [first]);

    // It stands still for a while at times, and each of these is told of when it goes on.
    for (still, now) in [(1, vec![on(1, None)]), (9, vec![on(1, None), on(2, None)])] {
        homes.say(now);
        sleep(LOOK_EVERY * still).await;
        assert!(ids(&homes).contains(&first), "it may still take a line");
        settles(&mut board, &mut talk).await;
    }
    assert_eq!(homes.stand(), [first, second]);
    // A terminal that goes on is never too late, however long it was shown nothing new.
    for _ in 0..100 {
        sleep(LOOK_EVERY).await;
        settles(&mut board, &mut talk).await;
    }
    // Nor is one when this computer slept, on a system whose clock counts that.
    advance(HOUR).await;
    settles(&mut board, &mut talk).await;
    assert_eq!(ids(&homes), [first, second]);

    // From now on it stands still. What came to the screen before ends as well.
    sleep(LOOK_EVERY * 5).await;
    homes.say(vec![on(1, None), on(2, None), on(3, None)]);
    sleep(LOOK_EVERY * 4).await;
    assert_eq!(ids(&homes), [first, second, third]);
    sleep(LOOK_EVERY * 3).await;
    assert_eq!(ids(&homes), []);
    // One that begins after that has a while of its own.
    homes.say(vec![on(4, None)]);
    sleep(LOOK_EVERY * 9).await;
    assert_eq!(ids(&homes), [last]);
    settles(&mut board, &mut talk).await;
    person.until("The bypass mode is on").await;
    assert_eq!(homes.stand(), [first, second, last], "nobody could read of the third");
    sleep(HOUR).await;
    assert_eq!(ids(&homes), []);
}

/// A terminal whose window has gone.
struct Gone;

impl Write for Gone {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn all_of_it_ends_with_the_terminal() {
    let (homes, board, runs) = running();
    homes.say(vec![on(1, None)]);
    drop(board);
    timeout(HANG, runs).await.unwrap().unwrap();

    let (homes, mut board, runs) = running();
    let mut talk = Talk::nobody(Gone);
    settles(&mut board, &mut talk).await;
    advance(LOOK_EVERY).await;
    assert!(!runs.is_finished(), "there was nothing to show");
    homes.say(vec![on(1, None)]);
    settles(&mut board, &mut talk).await;
    timeout(HANG, runs).await.unwrap().unwrap();
    assert!(board.shown.is_empty() && !board.off(&mut talk));
}

/// A window that takes every line, also once it was closed, as one does that no program is told of.
#[derive(Debug, Clone, Default)]
struct Window {
    closed: Arc<AtomicBool>,
    /// Whether it stood still and was closed so, and never showed what it took.
    stood_still: bool,
}

impl Tty for Window {
    fn columns(&self) -> Option<usize> {
        None
    }

    fn rows(&self) -> Option<usize> {
        None
    }

    fn settles(&self) -> io::Result<()> {
        self.drains()
    }

    fn drains(&self) -> io::Result<()> {
        if self.stood_still { Err(io::ErrorKind::NotConnected.into()) } else { Ok(()) }
    }

    fn is_there(&self) -> bool {
        !self.closed.load(Ordering::Relaxed)
    }
}

#[tokio::test(start_paused = true)]
async fn it_ends_within_seconds_once_its_window_is_closed() {
    let (homes, mut board, runs) = running();
    let window = Window::default();
    let mut talk = Talk::nobody(Screen::default()).at(Box::new(window.clone()));
    homes.say(vec![on(1, Some(HOUR))]);
    for _ in 0..5 {
        sleep(LOOK_EVERY).await;
        settles(&mut board, &mut talk).await;
    }
    assert!(!runs.is_finished() && homes.stand() == [on(1, None).id]);
    // No line is due for minutes, and nobody says that it was closed.
    window.closed.store(true, Ordering::Relaxed);
    for _ in 0..2 {
        sleep(LOOK_EVERY).await;
        settles(&mut board, &mut talk).await;
    }
    timeout(HANG, runs).await.unwrap().unwrap();
}

/// One that was stopped with Ctrl+S may take a line and show nothing of it.
#[tokio::test(start_paused = true)]
async fn a_line_that_never_came_to_the_screen_allows_nothing() {
    let (homes, mut board, runs) = running();
    let window = Window { stood_still: true, ..Window::default() };
    let mut person = Reader::default();
    let mut talk = Talk::nobody(person.screen.clone()).at(Box::new(window));
    homes.say(vec![on(1, None)]);
    settles(&mut board, &mut talk).await;
    person.until("The bypass mode is on").await;
    timeout(HANG, runs).await.unwrap().unwrap();
    assert_eq!(homes.stand(), []);
}

#[tokio::test(start_paused = true)]
async fn whoever_types_off_ends_all_of_it() {
    let (homes, mut board, _runs) = running();
    let mut person = Reader::default();
    let mut talk = Talk::nobody(person.screen.clone());
    // Nothing is on yet, so this ends nothing later.
    assert!(!board.off(&mut talk));
    homes.say(vec![on(1, Some(HOUR)), for_one(2, "fix-login", None)]);
    settles(&mut board, &mut talk).await;
    person.until("for the agent fix-login from desk").await;
    assert_eq!(homes.now().len(), 2);
    assert!(board.off(&mut talk));
    settles(&mut board, &mut talk).await;
    person.until("over for the agents from desk").await;
    person.until("over for the agent fix-login from desk").await;
    assert_eq!(homes.now(), []);
    assert!(!board.off(&mut talk));
    // It ends one that came a moment ago too, before anybody read of it.
    homes.say(vec![on(3, None)]);
    for _ in 0..20 {
        yield_now().await;
    }
    assert!(board.shown.is_empty() && board.off(&mut talk));
    settles(&mut board, &mut talk).await;
    person.until("over for the agents from desk").await;
    assert_eq!(homes.now(), []);
}

/// Nobody is asked here, since this computer gives no orders.
#[tokio::test]
async fn a_terminal_shows_it_with_its_title_and_takes_off() {
    let (homes, board, link) = running();
    let (keys, typed) = channel::bounded("test.typed", ROOM);
    let (_events, news) = channel::broadcast(ROOM);
    let (over, ended) = oneshot::channel::<()>();
    let mut person = Reader::default();
    let talk = Talk::new(typed, person.screen.clone());
    let talk = talk.titled(|name| (name == "TERM").then(|| "xterm".into()));
    let mut first = Some("Mesh runs.".to_owned());
    let says = async move || match first.take() {
        Some(first) => first,
        None => pending().await,
    };
    let runs = starts(talk, vec![Box::new(board)], news, says, async { drop(ended.await) });
    person.until("Mesh runs.\n").await;
    homes.say(vec![on(1, None)]);
    let shown = person.until("Type `off` to end it.\n").await;
    assert!(shown.starts_with("The bypass mode is on for the agents from desk"), "{shown}");
    person
        .until("]0;until you turn it off: everything allowed for the agents from desk\u{7}")
        .await;
    keys.try_send(Typed::now("Turn it off.")).unwrap();
    person.until("The bypass mode is over for the agents from desk. What already runs").await;
    person.until("]0;\u{7}").await;
    assert_eq!(homes.now(), []);
    // It is shown also where nobody can type any more.
    drop(keys);
    homes.say(vec![on(2, None)]);
    let shown = person.until("a home folder or a disk.\n").await;
    assert!(shown.contains("The bypass mode is on for the agents from desk"), "{shown}");
    over.send(()).unwrap();
    timeout(HANG, runs).await.unwrap().unwrap();
    timeout(HANG, link).await.unwrap().unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_time_that_is_left_is_passed_on_each_second() {
    let (homes, mut board, _runs) = running();
    let mut talk = Talk::nobody(Screen::default());
    let minutes = |minutes: u64| Some(Duration::from_mins(minutes));
    homes.say(vec![on(1, minutes(60))]);
    settles(&mut board, &mut talk).await;
    let allowed = "left: everything allowed for the agents from desk";
    assert_eq!(title_of(&mut board), format!("1 hour {allowed}"));
    // Nobody hears of this, since nothing began or ended.
    *homes.0.0.lock().unwrap() = vec![on(1, minutes(42))];
    timeout(LOOK_EVERY * 2, Side::<Screen>::news(&mut board)).await.unwrap();
    board.shows(&mut talk);
    assert_eq!(title_of(&mut board), format!("42 minutes {allowed}"));
    // That this one took it is no news to the other half, or the two would wake each other for ever.
    timeout(LOOK_EVERY / 2, Side::<Screen>::news(&mut board)).await.unwrap_err();
}
