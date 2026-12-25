//! What a person reads and types to pair two computers, over a real connection on this one.

use std::fs;
use std::future::pending;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::num::NonZeroUsize;
use std::path::Path;
use std::pin::Pin;
use std::process::id;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, ready};

use eileen_cli::mesh::MeshError;
use eileen_cli::mesh::folder::{Folder, Held};
use eileen_cli::mesh::paired::{forget_in, shown};
use eileen_cli::mesh::pairing::{Nobody, Pairing, listen};
use eileen_cli::mesh::talk::Talk;
use eileen_mesh::conn::End;
use eileen_mesh::roster::Paired;
use eileen_mesh::serve::{Later, Listener, Network, Tcp, Way, Wire};
use eileen_rt::channel::{self, Sender};
use eileen_stdx::clock::{Clock, SystemClock};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{Notify, watch};
use tokio::time::timeout;

use super::{Folder as Place, HANG};

/// What a person is asked where they join another computer.
const CODE: &str = "Code (press only Enter to stop):";

/// What was shown to a person so far.
#[derive(Clone, Default)]
struct Screen(Arc<(Mutex<String>, Notify)>);

impl Write for Screen {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.0.lock().unwrap().push_str(std::str::from_utf8(buf).unwrap());
        self.0.1.notify_waiters();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A person at one computer.
pub(super) struct Person {
    screen: Screen,
    keys: Sender<String>,
    /// How much of the screen they have read.
    read: usize,
}

impl Person {
    /// A person, and what a command talks to them with.
    fn new() -> (Self, Talk<impl Write + Send>) {
        let (keys, typed) = channel::bounded("test.typed", NonZeroUsize::MIN);
        let screen = Screen::default();
        (Self { screen: screen.clone(), keys, read: 0 }, Talk::new(typed, screen))
    }

    /// Reads on until the screen ends with `question`, and gives what came since the last time.
    async fn until(&mut self, question: &str) -> String {
        let reads = async {
            loop {
                let more = self.screen.0.1.notified();
                let shown = self.screen.0.0.lock().unwrap().get(self.read..).unwrap().to_owned();
                if shown.trim_end().ends_with(question) {
                    return shown;
                }
                more.await;
            }
        };
        let shown = timeout(HANG, reads).await;
        let shown = shown.unwrap_or_else(|_| panic!("no {question:?} in {:?}", self.screen.0.0));
        self.read += shown.len();
        shown
    }

    /// Types an answer to the question that stands there.
    async fn types(&self, answer: &str) {
        self.keys.send(answer.to_owned()).await.unwrap();
    }

    /// Reads what they have to type on the other computer, first the command and then the code.
    async fn invited(&mut self) -> (String, String) {
        let shown = self.until("allow it.").await;
        let set_in = |words| Self::set_in(&shown, words).to_owned();
        (set_in("On the other computer, run"), set_in("good for one computer."))
    }

    /// Waits for the question about the other computer, and gives the value to compare.
    async fn compares(&mut self) -> String {
        let shown = self.until("Name:").await;
        Self::set_in(&shown, "in every group.").to_owned()
    }

    /// Types the `code` of the computer they join, and calls that one `desk` once they have the
    /// value to compare, which this gives.
    async fn joins(&mut self, code: &str) -> String {
        self.until(CODE).await;
        self.types(code).await;
        let value = self.compares().await;
        self.types("desk").await;
        value
    }

    /// All they were shown.
    fn all(&self) -> String {
        self.screen.0.0.lock().unwrap().clone()
    }

    /// What stands on a line of its own, set in, after `words`.
    fn set_in<'a>(shown: &'a str, words: &str) -> &'a str {
        let after = shown.split_once(words).unwrap_or_else(|| panic!("no {words:?}: {shown}")).1;
        after.lines().find_map(|line| line.strip_prefix("    ")).unwrap()
    }
}

/// The Mesh folder of the computer `name` of a test.
pub(super) fn computer(place: &Path, name: &str) -> Held {
    Folder::of(&place.join(name)).unwrap().hold().unwrap()
}

/// Where a computer can listen on this one, and nobody else can reach it. No system gives such a
/// port to a program that asks for any, and each process that runs tests has some of its own.
pub(super) fn free() -> SocketAddr {
    let first = 20_000 + u16::try_from(id() % 1_500).unwrap() * 8;
    let mut places = (first..32_000).map(|port| SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
    places.find(|at| TcpListener::bind(at).is_ok()).expect("a port")
}

fn paired(held: &Held) -> Vec<Paired> {
    held.folder().roster().unwrap().map(|roster| roster.paired().to_vec()).unwrap_or_default()
}

/// What a test does to one of the two computers while they pair.
struct Plays {
    /// Tells its command to stop.
    stop: Notify,
    /// Whether it hears that a connection has ended. One that does not cannot finish a pairing.
    hears_ends: watch::Sender<bool>,
}

impl Default for Plays {
    fn default() -> Self {
        Self { stop: Notify::new(), hears_ends: watch::Sender::new(true) }
    }
}

/// A connection whose end is heard once `waits` is over.
struct LateEnd {
    wire: Wire,
    waits: Option<Later<'static, ()>>,
}

impl LateEnd {
    fn of(wire: Wire, hears: &watch::Receiver<bool>) -> Wire {
        let mut hears = hears.clone();
        let waits = Box::pin(async move {
            if hears.wait_for(|yes| *yes).await.is_err() {
                pending::<()>().await;
            }
        });
        Box::new(Self { wire, waits: Some(waits) })
    }
}

impl AsyncRead for LateEnd {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        ready!(Pin::new(&mut this.wire).poll_read(cx, buf))?;
        if buf.filled().len() == before
            && let Some(waits) = &mut this.waits
        {
            ready!(waits.as_mut().poll(cx));
            this.waits = None;
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for LateEnd {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.wire).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.wire).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.wire).poll_shutdown(cx)
    }
}

/// What a computer is reached by, with such connections.
struct LateListener(Box<dyn Listener>, watch::Receiver<bool>);

impl Listener for LateListener {
    fn accept(&mut self) -> Later<'_, io::Result<(Wire, IpAddr)>> {
        Box::pin(async {
            let (wire, from) = self.0.accept().await?;
            Ok((LateEnd::of(wire, &self.1), from))
        })
    }
}

/// What it reaches others by, with such connections.
struct LateDialer(Tcp, watch::Receiver<bool>);

impl Network for LateDialer {
    fn ways<'a>(&'a self, place: &'a str) -> Later<'a, Vec<Way>> {
        Box::pin(async move {
            let late = |way: Way| -> Way {
                let hears = self.1.clone();
                Box::pin(async move { Ok(LateEnd::of(way.await?, &hears)) })
            };
            self.0.ways(place).await.into_iter().map(late).collect()
        })
    }
}

/// `eileen mesh pair` on `home`, and `eileen mesh join` on `other`, each with a person at it, while
/// the test `plays` with each of them.
async fn both_while<A, B>(
    [home, other]: [&Held; 2],
    [at_home_plays, other_plays]: &[Plays; 2],
    at_home: impl AsyncFnOnce(Person) -> A,
    at_the_other: impl AsyncFnOnce(Person) -> B,
) -> ((Result<(), MeshError>, A), (Result<(), MeshError>, B)) {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let at = free();
    let (pairs, mut shows) = Person::new();
    let (joins, mut asks) = Person::new();
    let (pairing, service) = Pairing::new(home, &clock, Box::new(Nobody)).unwrap();
    let dialer = Box::new(LateDialer(Tcp::default(), other_plays.hears_ends.subscribe()));
    let (joining, _service) = Pairing::new(other, &clock, dialer).unwrap();
    let listener: Box<dyn Listener> = Box::new(LateListener(
        listen(at, MeshError::PortTaken).unwrap(),
        at_home_plays.hears_ends.subscribe(),
    ));
    let [stops, stops_there] = [at_home_plays, other_plays].map(|plays| plays.stop.notified());
    let pair = pairing.shows_a_code(service, (listener, at), &mut shows, stops);
    let join = joining.asks_for_a_code(Some(at.to_string()), &mut asks, stops_there);
    let all = Box::pin(async { tokio::join!(pair, at_home(pairs), join, at_the_other(joins)) });
    let (pair, a, join, b) = timeout(HANG, all).await.expect("a hang");
    ((pair, a), (join, b))
}

async fn both<A, B>(
    home: &Held,
    other: &Held,
    at_home: impl AsyncFnOnce(Person) -> A,
    at_the_other: impl AsyncFnOnce(Person) -> B,
) -> ((Result<(), MeshError>, A), (Result<(), MeshError>, B)) {
    both_while([home, other], &Default::default(), at_home, at_the_other).await
}

/// How a pairing `ended` that came to nothing.
fn end(ended: &Result<(), MeshError>) -> Option<End> {
    match ended {
        Err(MeshError::NotPaired { end, .. }) => Some(*end),
        Ok(()) | Err(_) => None,
    }
}

/// Pairs the computers as their one person does, who calls the one that joins `name`, and the
/// other one `desk`.
pub(super) async fn pair(home: &Held, other: &Held, name: &str) -> SocketAddr {
    let (code, typed) = tokio::sync::oneshot::channel();
    let at_home = async |mut person: Person| {
        let (command, shown) = person.invited().await;
        code.send(shown).unwrap();
        let value = person.compares().await;
        person.types(name).await;
        let last = person.until("leave both running.").await;
        (value, command, last, person.all())
    };
    let at_the_other = async |mut person: Person| {
        let value = person.joins(&typed.await.unwrap()).await;
        let last = person.until("leave it running.").await;
        assert!(last.contains("takes orders from desk now"), "{last}");
        (value, person.all())
    };
    let ((pairs, shown), (joins, shown_there)) = both(home, other, at_home, at_the_other).await;
    let ((value, command, last, all), (value_there, all_there)) = (shown, shown_there);
    assert_eq!((pairs, joins), (Ok(()), Ok(())));
    assert_eq!(value, value_there, "both show the same");
    assert!(all_there.contains("whoever sits at the other computer can start"), "{all_there}");
    // A fingerprint would look like what is to be compared, and prove nothing.
    for one in [home, other] {
        let print = one.roster().unwrap().keys().public().fingerprint().to_string();
        assert!(!all.contains(&print) && !all_there.contains(&print), "{all}{all_there}");
    }
    let at: SocketAddr = command.strip_prefix("eileen mesh join ").unwrap().parse().unwrap();
    assert!(last.contains(&format!("{name} is paired")), "{last}");
    assert!(last.contains(&format!("`eileen mesh serve --listen {at}` here")), "{last}");
    at
}

#[tokio::test]
async fn a_person_pairs_two_computers_with_a_code_and_a_name() {
    let place = Place::new();
    let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
    let at = pair(&desk, &laptop, "laptop").await;
    let ([one], [home]) = (&paired(&desk)[..], &paired(&laptop)[..]) else { panic!("one each") };
    assert_eq!((one.label(), one.home(), one.reach()), ("laptop", false, &[][..]));
    assert_eq!((home.label(), home.home()), ("desk", true), "it takes the desk's orders");
    assert_eq!(home.reach(), [at.to_string()], "where it will dial it");
    let list = shown(laptop.folder().roster().unwrap().as_ref());
    assert!(list.contains("desk\n    starts agents on this computer"), "{list}");

    // A node may have the folder, and then nobody else changes what it holds.
    let folder = desk.folder().clone();
    assert_eq!(forget_in(folder.clone(), "laptop"), Err(MeshError::Busy));
    drop(desk);
    assert_eq!(forget_in(folder.clone(), "LAPTOP").unwrap().label(), "laptop");
    assert_eq!(folder.roster().unwrap().unwrap().paired(), []);
}

#[tokio::test]
async fn a_computer_that_gets_no_name_is_turned_away() {
    let place = Place::new();
    let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
    let (code, typed) = tokio::sync::oneshot::channel();
    let at_home = async |mut person: Person| {
        code.send(person.invited().await.1).unwrap();
        person.compares().await;
        person.types("").await;
        person.until("for a new one.").await
    };
    let at_the_other = async |mut person: Person| {
        person.joins(&typed.await.unwrap()).await;
    };
    let ((pairs, shown), (joins, ())) = both(&desk, &laptop, at_home, at_the_other).await;
    assert!(shown.contains("You turned it away. Nothing changed."), "{shown}");
    assert_eq!((pairs, end(&joins)), (Ok(()), Some(End::Refused)));
    let why = joins.unwrap_err().to_string();
    assert!(why.starts_with("The other computer said no. Nothing changed on either."), "{why}");
    assert_eq!((paired(&desk), paired(&laptop)), (vec![], vec![]));
}

/// Somebody who saw the code can answer in the place of the computer that shows it, and would give
/// this one its orders.
#[tokio::test]
async fn a_computer_joins_none_that_its_person_gives_no_name() {
    let place = Place::new();
    let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
    let (code, typed) = tokio::sync::oneshot::channel();
    let at_home = async |mut person: Person| {
        code.send(person.invited().await.1).unwrap();
        person.compares().await;
        person.types("laptop").await;
    };
    let at_the_other = async |mut person: Person| {
        person.until(CODE).await;
        person.types(&typed.await.unwrap()).await;
        person.compares().await;
        person.types("").await;
        person.until("join it after all.").await;
    };
    let ((pairs, ()), (joins, ())) = both(&desk, &laptop, at_home, at_the_other).await;
    assert_eq!((end(&pairs), joins), (Some(End::Refused), Ok(())));
    assert_eq!((paired(&desk), paired(&laptop)), (vec![], vec![]));
}

#[tokio::test]
async fn a_code_that_was_mistyped_is_asked_for_again() {
    let place = Place::new();
    let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
    let (code, typed) = tokio::sync::oneshot::channel();
    let at_home = async |mut person: Person| {
        code.send(person.invited().await.1).unwrap();
        person.compares().await;
        person.types("laptop").await;
    };
    let at_the_other = async |mut person: Person| {
        person.until(CODE).await;
        person.types("ABCDE-FGHJK").await;
        let short = person.until(CODE).await;
        person.types("AAAAA-AAAAA-AAAAA-AAAAA").await;
        let wrong = person.until(CODE).await;
        person.types(&typed.await.unwrap().to_lowercase().replace('-', "")).await;
        person.compares().await;
        person.types("desk").await;
        (short, wrong)
    };
    let ((pairs, ()), (joins, (short, wrong))) = both(&desk, &laptop, at_home, at_the_other).await;
    assert!(short.contains("That is no code: it needs 20 letters and digits."), "{short}");
    assert!(wrong.contains("The code did not match, or another computer"), "{wrong}");
    assert_eq!((pairs, joins), (Ok(()), Ok(())), "a wrong code uses up nothing");
    assert_eq!((paired(&desk).len(), paired(&laptop).len()), (1, 1));
}

#[tokio::test]
async fn a_name_stands_for_one_computer() {
    let place = Place::new();
    let desk = computer(&place.0, "desk");
    let (laptop, tower) = (computer(&place.0, "laptop"), computer(&place.0, "tower"));
    pair(&desk, &laptop, "Worker").await;
    let (code, typed) = tokio::sync::oneshot::channel();
    let at_home = async |mut person: Person| {
        code.send(person.invited().await.1).unwrap();
        person.compares().await;
        person.types("worker").await;
        let again = person.until("Name:").await;
        person.types("tower").await;
        again
    };
    let at_the_other = async |mut person: Person| person.joins(&typed.await.unwrap()).await;
    let ((pairs, again), (joins, _)) = both(&desk, &tower, at_home, at_the_other).await;
    assert!(again.contains("Another computer has that name already."), "{again}");
    assert_eq!((pairs, joins), (Ok(()), Ok(())));
    let names: Vec<_> = paired(&desk).iter().map(|one| one.label().to_owned()).collect();
    assert_eq!(names, ["Worker", "tower"]);
    // The same computer may keep its own name when it comes again.
    pair(&desk, &laptop, "Worker").await;
    assert_eq!(paired(&desk).len(), 2);
}

#[tokio::test]
async fn a_person_who_stops_joins_nothing() {
    let place = Place::new();
    let laptop = computer(&place.0, "laptop");
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let (joining, _service) = Pairing::new(&laptop, &clock, Box::new(Tcp::default())).unwrap();
    // Without a place it is asked for, and an Enter ends it at either question.
    for answers in [&[""][..], &["127.0.0.1:1", ""]] {
        let (mut person, mut talk) = Person::new();
        let types = async {
            for answer in answers {
                person.until(":").await;
                person.types(answer).await;
            }
            person.until("Nothing changed.").await;
        };
        let joins = joining.asks_for_a_code(None, &mut talk, pending());
        let (joined, ()) = tokio::join!(joins, types);
        assert_eq!(joined, Ok(()));
    }
    assert_eq!(paired(&laptop), []);
}

/// The other computer counts the two as paired from the last yes on. This one hears nothing of
/// that until the test lets it, and is told to stop meanwhile.
#[tokio::test]
async fn a_stop_after_both_yeses_waits_until_the_two_are_paired() {
    for stopped in [0, 1] {
        let place = Place::new();
        let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
        let plays: [Plays; 2] = Default::default();
        plays[stopped].hears_ends.send_replace(false);
        let (code, typed) = tokio::sync::oneshot::channel();
        let ends = async |person: &mut Person, side: usize, words: &str| {
            if side == stopped {
                person.until("to end at once.").await;
                plays[side].hears_ends.send_replace(true);
                let last = person.until(words).await;
                assert!(last.contains("You both had said yes. "), "{last}");
            } else {
                person.until(words).await;
                plays[stopped].stop.notify_one();
            }
        };
        let at_home = async |mut person: Person| {
            code.send(person.invited().await.1).unwrap();
            person.compares().await;
            person.types("laptop").await;
            ends(&mut person, 0, "leave both running.").await;
        };
        let at_the_other = async |mut person: Person| {
            person.joins(&typed.await.unwrap()).await;
            ends(&mut person, 1, "leave it running.").await;
        };
        let ended = both_while([&desk, &laptop], &plays, at_home, at_the_other).await;
        assert_eq!(ended, ((Ok(()), ()), (Ok(()), ())), "{stopped}");
        assert_eq!((paired(&desk).len(), paired(&laptop).len()), (1, 1), "{stopped}");
    }
}

#[tokio::test]
async fn a_stop_before_that_is_a_no() {
    let place = Place::new();
    let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
    let plays: [Plays; 2] = Default::default();
    let (code, typed) = tokio::sync::oneshot::channel();
    let at_home = async |mut person: Person| {
        code.send(person.invited().await.1).unwrap();
        person.compares().await;
        plays[0].stop.notify_one();
        let last = person.until("changed.").await;
        assert_eq!(last.trim(), "Nothing changed.");
    };
    let at_the_other = async |mut person: Person| {
        person.until(CODE).await;
        person.types(&typed.await.unwrap()).await;
        person.compares().await;
        person
    };
    let ended = both_while([&desk, &laptop], &plays, at_home, at_the_other).await;
    let ((pairs, ()), (joins, _person)) = ended;
    assert_eq!((pairs, end(&joins)), (Ok(()), Some(End::Cut)));
    let why = joins.unwrap_err().to_string();
    assert!(why.starts_with("The other computer left before you answered."), "{why}");
    assert_eq!((paired(&desk), paired(&laptop)), (vec![], vec![]));
}

#[tokio::test]
async fn why_two_computers_did_not_pair_is_said() {
    let place = Place::new();
    let laptop = computer(&place.0, "laptop");
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let (joining, _service) = Pairing::new(&laptop, &clock, Box::new(Tcp::default())).unwrap();
    let (mut person, mut talk) = Person::new();
    let nobodys = Some(free().to_string());
    let types = async {
        person.until(CODE).await;
        person.types("AAAAA-AAAAA-AAAAA-AAAAA").await;
    };
    let joins = joining.asks_for_a_code(nobodys, &mut talk, pending());
    let (joined, ()) = tokio::join!(joins, types);
    assert_eq!(end(&joined), Some(End::Unreachable));
    let why = joined.unwrap_err().to_string();
    assert!(why.contains("`eileen mesh pair` has to run on it"), "{why}");

    let at = free();
    let _another_program = TcpListener::bind(at).unwrap();
    let taken = listen(at, MeshError::PortTaken).err();
    assert_eq!(taken, Some(MeshError::PortTaken(at.port())));
    let folder = laptop.folder().path().join("roster.json");
    assert!(fs::read_to_string(folder).unwrap().contains("\"paired\": []"));
}
