//! What a person reads and types to pair two computers, over a real connection on this one.

use std::fs;
use std::future::pending;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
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
use eileen_cli::mesh::talk::{Talk, Typed};
use eileen_mesh::conn::End;
use eileen_mesh::link::MAX_PEERS;
use eileen_mesh::roster::{Paired, Roster, RosterError};
use eileen_mesh::serve::{Later, Listener, Network, Tcp, Way, Wire};
use eileen_rt::channel::{self, Sender};
use eileen_stdx::clock::{Clock, SystemClock};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{Notify, watch};
use tokio::time::timeout;

use super::{Folder as Place, HANG};

/// What a person is asked where they join another computer.
const CODE: &str = "Code (press only Enter to stop):";
const PLACE: &str = "Where the other computer is, as it shows it (HOST:PORT):";
/// What they are asked at both computers.
const SAME: &str = "Do both show the same? Type yes, or press only Enter if not:";
const NAME: &str = "Name for the other computer:";
/// How what they read after that ends.
const OTHER_TOO: &str = "if you have not yet.";

/// The ways to say no: what a person types, and whether their input ends after that.
const NOS: [(&[&str], bool); 7] = [
    (&[""], false),
    (&["no"], false),
    (&["N"], false),
    (&[], true),
    // At the name, which is asked for after a yes.
    (&["yes", "No"], false),
    (&["yes", "n"], false),
    (&["yes"], true),
];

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
    keys: Sender<Typed>,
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
        self.keys.send(Typed::now(answer)).await.unwrap();
    }

    /// Types nothing any more, as whoever closed the terminal.
    fn leaves(&mut self) {
        self.keys = channel::bounded("test.typed", NonZeroUsize::MIN).0;
    }

    /// Reads what they have to type on the other computer, first the command and then the code.
    async fn invited(&mut self) -> (String, String) {
        let shown = self.until("allow it.").await;
        let set_in = |words| Self::set_in(&shown, words).to_owned();
        (set_in("On the other computer, run"), set_in("good for one computer."))
    }

    /// Waits for the question about the other computer, and gives the value to compare.
    async fn compares(&mut self) -> String {
        let shown = self.until(SAME).await;
        Self::set_in(&shown, "in every group.").to_owned()
    }

    /// Says yes to the other computer and calls it `name`. Gives the value they compared.
    async fn agrees(&mut self, name: &str) -> String {
        let value = self.compares().await;
        self.types("yes").await;
        self.until(NAME).await;
        self.types(name).await;
        value
    }

    /// Says no to it in one of the [`NOS`].
    async fn refuses(&mut self, (lines, ends): (&[&str], bool)) {
        self.compares().await;
        for line in lines {
            self.types(line).await;
            if *line == "yes" {
                self.until(NAME).await;
            }
        }
        if ends {
            self.leaves();
        }
    }

    /// Types the `code` of the computer they join, and calls that one `desk` once they have the
    /// value to compare, which this gives.
    async fn joins(&mut self, code: &str) -> String {
        self.until(CODE).await;
        self.types(code).await;
        self.agrees("desk").await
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
/// port to a program that asks for any. Each is given once: the same port of UDP, which nothing here
/// uses, stays taken until this process ends, so the tests of other processes pass it over.
pub(super) fn free() -> SocketAddr {
    static GIVEN: Mutex<Vec<UdpSocket>> = Mutex::new(Vec::new());
    let first = 20_000 + u16::try_from(id() % 12_000).unwrap();
    let mut places = (first..32_000).chain(20_000..first);
    let place = places.find_map(|port| {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let given = UdpSocket::bind(at).ok()?;
        TcpListener::bind(at).ok()?;
        Some((at, given))
    });
    let (at, given) = place.expect("a port");
    GIVEN.lock().unwrap().push(given);
    at
}

#[test]
fn a_port_is_given_to_one_test_alone() {
    let (one, other) = (free(), free());
    assert_ne!(one, other);
    let taken = UdpSocket::bind(one).unwrap_err();
    assert_eq!(taken.kind(), io::ErrorKind::AddrInUse, "this is what another process sees");
}

fn paired(held: &Held) -> Vec<Paired> {
    held.folder().roster().unwrap().map(|roster| roster.paired().to_vec()).unwrap_or_default()
}

/// What a computer hears when a connection ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hears {
    /// Nothing yet. A computer that hears nothing cannot finish a pairing.
    Nothing,
    /// That it ended.
    Ends,
    /// That it broke, which finishes no pairing either.
    Breaks,
}

/// What a test does to one of the two computers while they pair.
struct Plays {
    /// Tells its command to stop.
    stop: Notify,
    hears: watch::Sender<Hears>,
}

impl Default for Plays {
    fn default() -> Self {
        Self { stop: Notify::new(), hears: watch::Sender::new(Hears::Ends) }
    }
}

/// A connection whose end is heard once `waits` is over, which gives how.
struct LateEnd {
    wire: Wire,
    waits: Option<Later<'static, Hears>>,
}

impl LateEnd {
    fn of(wire: Wire, hears: &watch::Receiver<Hears>) -> Wire {
        let mut hears = hears.clone();
        let waits = Box::pin(async move {
            let how = hears.wait_for(|hears| *hears != Hears::Nothing).await.map(|how| *how);
            match how {
                Ok(how) => how,
                Err(_) => pending().await,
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
            let how = ready!(waits.as_mut().poll(cx));
            this.waits = None;
            if how == Hears::Breaks {
                return Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()));
            }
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
struct LateListener(Box<dyn Listener>, watch::Receiver<Hears>);

impl Listener for LateListener {
    fn accept(&mut self) -> Later<'_, io::Result<(Wire, IpAddr)>> {
        Box::pin(async {
            let (wire, from) = self.0.accept().await?;
            Ok((LateEnd::of(wire, &self.1), from))
        })
    }
}

/// What it reaches others by, with such connections.
struct LateDialer(Tcp, watch::Receiver<Hears>);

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
    let dialer = Box::new(LateDialer(Tcp::default(), other_plays.hears.subscribe()));
    let (joining, _service) = Pairing::new(other, &clock, dialer).unwrap();
    let listener = listen(at, MeshError::PortTaken).unwrap();
    let listener: Box<dyn Listener> =
        Box::new(LateListener(listener, at_home_plays.hears.subscribe()));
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
        let value = person.agrees(name).await;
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
    // What a yes allows is said once more before it is asked for.
    for (shown, says) in [
        (&all, "Your own Claude can then start agents there, and nobody there can start any here."),
        (
            &all_there,
            "Whoever sits at it can then start agents here that run programs and change files with \
             your access, and may let them do so without asking.",
        ),
    ] {
        assert!(shown.split_once(SAME).unwrap().0.contains(says), "{shown}");
    }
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
async fn a_computer_that_gets_a_no_is_turned_away() {
    let place = Place::new();
    let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
    for no in NOS {
        let (code, typed) = tokio::sync::oneshot::channel();
        let (yes, said_yes) = tokio::sync::oneshot::channel();
        let at_home = async |mut person: Person| {
            code.send(person.invited().await.1).unwrap();
            said_yes.await.unwrap();
            person.refuses(no).await;
            person.until("for a new one.").await
        };
        let at_the_other = async |mut person: Person| {
            person.joins(&typed.await.unwrap()).await;
            person.until(OTHER_TOO).await;
            yes.send(()).unwrap();
        };
        let ((pairs, shown), (joins, ())) = both(&desk, &laptop, at_home, at_the_other).await;
        assert!(shown.contains("You turned it away. Nothing changed."), "{no:?}: {shown}");
        assert!(!shown.contains(NAME), "a name comes only after a yes: {no:?}: {shown}");
        assert_eq!((pairs, end(&joins)), (Ok(()), Some(End::Refused)), "{no:?}");
        let why = joins.unwrap_err().to_string();
        assert!(why.starts_with("The other computer said no. Nothing changed on either."), "{why}");
        assert_eq!((paired(&desk), paired(&laptop)), (vec![], vec![]), "{no:?}");
    }
}

/// Somebody who saw the code can answer in the place of the computer that shows it, and would give
/// this one its orders.
#[tokio::test]
async fn a_computer_joins_none_that_its_person_says_no_to() {
    let place = Place::new();
    let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
    for no in NOS {
        let (code, typed) = tokio::sync::oneshot::channel();
        let (yes, said_yes) = tokio::sync::oneshot::channel();
        let at_home = async |mut person: Person| {
            code.send(person.invited().await.1).unwrap();
            person.agrees("laptop").await;
            person.until(OTHER_TOO).await;
            yes.send(()).unwrap();
        };
        let at_the_other = async |mut person: Person| {
            person.until(CODE).await;
            person.types(&typed.await.unwrap()).await;
            said_yes.await.unwrap();
            person.refuses(no).await;
            person.until("join it after all.").await;
        };
        let ((pairs, ()), (joins, ())) = both(&desk, &laptop, at_home, at_the_other).await;
        assert_eq!((end(&pairs), joins), (Some(End::Refused), Ok(())), "{no:?}");
        assert_eq!((paired(&desk), paired(&laptop)), (vec![], vec![]), "{no:?}");
    }
}

/// A letter that was typed too early, or a name where the yes belongs, must not pair the two.
#[tokio::test]
async fn only_the_word_yes_goes_on() {
    let place = Place::new();
    let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
    let (code, typed) = tokio::sync::oneshot::channel();
    let at_home = async |mut person: Person| {
        code.send(person.invited().await.1).unwrap();
        person.compares().await;
        for other in ["y", "8wmyp", "laptop", "yes but", "yesno"] {
            person.types(other).await;
            let again = person.until(SAME).await;
            assert!(again.contains("Only the whole word yes goes on."), "{other}: {again}");
        }
        person.types("YES").await;
        person.until(NAME).await;
        for no_name in ["", "yes", "Y"] {
            person.types(no_name).await;
            let again = person.until(NAME).await;
            assert!(again.contains("It needs a name, such as laptop."), "{no_name}: {again}");
        }
        person.types("laptop").await;
    };
    let at_the_other = async |mut person: Person| person.joins(&typed.await.unwrap()).await;
    let ((pairs, ()), (joins, _)) = both(&desk, &laptop, at_home, at_the_other).await;
    assert_eq!((pairs, joins), (Ok(()), Ok(())));
    assert_eq!(paired(&desk).iter().map(Paired::label).collect::<Vec<_>>(), ["laptop"]);
}

#[tokio::test]
async fn a_code_that_was_mistyped_is_asked_for_again() {
    let place = Place::new();
    let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
    let (code, typed) = tokio::sync::oneshot::channel();
    let at_home = async |mut person: Person| {
        code.send(person.invited().await.1).unwrap();
        person.agrees("laptop").await;
    };
    let at_the_other = async |mut person: Person| {
        person.until(CODE).await;
        person.types("ABCDE-FGHJK").await;
        let short = person.until(CODE).await;
        person.types("AAAAA-AAAAA-AAAAA-AAAAA").await;
        let wrong = person.until(CODE).await;
        person.types(&typed.await.unwrap().to_lowercase().replace('-', "")).await;
        person.agrees("desk").await;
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
        person.agrees("worker").await;
        let again = person.until(NAME).await;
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
    // Without a place it is asked for, and an Enter ends it at either question. So does the end of
    // the input.
    for (answers, ends) in
        [(&[""][..], false), (&["127.0.0.1:1", ""], false), (&[], true), (&["127.0.0.1:1"], true)]
    {
        let (mut person, mut talk) = Person::new();
        let types = async {
            for (answer, question) in answers.iter().zip([PLACE, CODE]) {
                person.until(question).await;
                person.types(answer).await;
            }
            if ends {
                person.leaves();
            }
            person.until("Nothing changed.").await;
        };
        let joins = joining.asks_for_a_code(None, &mut talk, pending());
        let (joined, ()) = tokio::join!(joins, types);
        assert_eq!(joined, Ok(()));
    }
    assert_eq!(paired(&laptop), []);
}

/// After the code it would be too late: that is good for a minute, and has to be typed again.
#[tokio::test]
async fn what_is_no_address_is_asked_for_again_before_the_code() {
    let place = Place::new();
    let laptop = computer(&place.0, "laptop");
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let (joining, _service) = Pairing::new(&laptop, &clock, Box::new(Tcp::default())).unwrap();
    let (mut person, mut talk) = Person::new();
    let nobodys = free();
    let types = async {
        person.until(PLACE).await;
        let bytes = format!("{}:1", "a".repeat(262));
        for none in
            ["127.0.0.1", "127.0.0.1:0", "eileen mesh join", "8WMYP-FGP58", "büro:1", &bytes]
        {
            person.types(none).await;
            let again = person.until(PLACE).await;
            assert!(again.contains("such as 192.0.2.7:46370."), "{none}: {again}");
        }
        // The whole command, as the other computer shows it.
        person.types(&format!("eileen mesh join {nobodys}")).await;
        person.until(CODE).await;
        person.types("AAAAA-AAAAA-AAAAA-AAAAA").await;
    };
    let joins = joining.asks_for_a_code(None, &mut talk, pending());
    let (joined, ()) = timeout(HANG, async { tokio::join!(joins, types) }).await.expect("a hang");
    assert_eq!(end(&joined), Some(End::Unreachable), "it was dialled there");
}

#[tokio::test]
async fn a_computer_that_has_no_room_for_another_says_so_before_it_asks_anything() {
    let place = Place::new();
    let desk = computer(&place.0, "desk");
    let mut roster = desk.roster().unwrap();
    for number in (1_u8..).take(MAX_PEERS) {
        let other = Roster::new([number; 16], [number; 32]).unwrap();
        roster.pair(other.keys().public(), &number.to_string(), None).unwrap();
    }
    desk.keep()(&roster.write()).unwrap();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let full = Pairing::new(&desk, &clock, Box::new(Nobody)).unwrap_err();
    assert_eq!(full, MeshError::Roster(RosterError::Full));
    let says = "16 computers are paired already; remove one first. `eileen mesh forget` does that.";
    assert!(full.to_string().ends_with(says), "{full}");
}

/// The other computer counts the two as paired from the last yes on. This one hears nothing of
/// that until the test lets it, and is told to stop meanwhile. When the connection breaks then,
/// nobody here can know what the other one counts.
#[tokio::test]
async fn a_stop_after_both_yeses_waits_until_the_two_are_paired_or_cannot_be() {
    for (stopped, how) in
        [(0, Hears::Ends), (1, Hears::Ends), (0, Hears::Breaks), (1, Hears::Breaks)]
    {
        let place = Place::new();
        let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
        let plays: [Plays; 2] = Default::default();
        plays[stopped].hears.send_replace(Hears::Nothing);
        let (code, typed) = tokio::sync::oneshot::channel();
        let ends = async |person: &mut Person, side: usize, paired: &str, broke: &str| {
            if side != stopped {
                person.until(paired).await;
                plays[stopped].stop.notify_one();
                return;
            }
            person.until("to end at once.").await;
            plays[side].hears.send_replace(how);
            if how == Hears::Ends {
                let last = person.until(paired).await;
                assert!(last.contains("You both had said yes. "), "{last}");
            } else {
                let last = person.until(broke).await;
                assert!(last.contains("\nThe connection broke before the pairing was"), "{last}");
                assert!(last.contains("the other one may count the two as paired."), "{last}");
            }
        };
        let at_home = async |mut person: Person| {
            code.send(person.invited().await.1).unwrap();
            person.agrees("laptop").await;
            ends(&mut person, 0, "leave both running.", "that it shows there.").await;
        };
        let at_the_other = async |mut person: Person| {
            person.joins(&typed.await.unwrap()).await;
            ends(&mut person, 1, "leave it running.", "and join it here.").await;
        };
        let ended = both_while([&desk, &laptop], &plays, at_home, at_the_other).await;
        assert_eq!(ended, ((Ok(()), ()), (Ok(()), ())), "{stopped}");
        let pairs = [paired(&desk).len(), paired(&laptop).len()];
        let here = usize::from(how == Hears::Ends);
        assert_eq!((pairs[stopped], pairs[1 - stopped]), (here, 1), "{stopped}");
    }
}

/// Before the other person has said yes too, whatever was typed here.
#[tokio::test]
async fn a_stop_before_that_is_a_no() {
    let taken_back = "Nothing changed here. If the other computer says that the two are paired, \
                      pair them once more, or run `eileen mesh forget` there.";
    for (typed_here, says) in
        [(&[][..], "Nothing changed."), (&["yes"], "Nothing changed."), (&["yes", "x"], taken_back)]
    {
        let place = Place::new();
        let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
        let plays: [Plays; 2] = Default::default();
        let (code, typed) = tokio::sync::oneshot::channel();
        let at_home = async |mut person: Person| {
            code.send(person.invited().await.1).unwrap();
            person.compares().await;
            for (line, next) in typed_here.iter().zip([NAME, OTHER_TOO]) {
                person.types(line).await;
                person.until(next).await;
            }
            plays[0].stop.notify_one();
            let last = person.until(says).await;
            assert_eq!(last.trim(), says);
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
        assert!(why.starts_with("The other computer left before you were done."), "{why}");
        assert_eq!((paired(&desk), paired(&laptop)), (vec![], vec![]));
    }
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
