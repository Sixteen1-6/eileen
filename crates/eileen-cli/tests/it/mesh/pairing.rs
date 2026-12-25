//! What a person reads and types to pair two computers, over a real connection on this one.

use std::fs;
use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::num::NonZeroUsize;
use std::path::Path;
use std::process::id;
use std::sync::{Arc, Mutex};

use eileen_cli::mesh::MeshError;
use eileen_cli::mesh::folder::{Folder, Held};
use eileen_cli::mesh::paired::{forget_in, shown};
use eileen_cli::mesh::pairing::{Nobody, asks_for_a_code, listen, only_pairs, shows_a_code};
use eileen_cli::mesh::talk::Talk;
use eileen_mesh::conn::End;
use eileen_mesh::roster::Paired;
use eileen_mesh::serve::Tcp;
use eileen_rt::channel::{self, Sender};
use eileen_stdx::clock::{Clock, SystemClock};
use tokio::sync::Notify;
use tokio::time::timeout;

use super::{Folder as Place, HANG};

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

    /// Types the `code` of the computer they join, and calls that one `desk` once its fingerprint
    /// is there, which this gives.
    async fn joins(&mut self, code: &str) -> String {
        self.types(code).await;
        let shown = self.until("Name:").await;
        self.types("desk").await;
        Self::set_in(&shown, "The other computer's fingerprint is").to_owned()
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

/// `eileen mesh pair` on `home`, and `eileen mesh join` on `other`, each with a person at it.
async fn both<A, B>(
    home: &Held,
    other: &Held,
    at_home: impl AsyncFnOnce(Person) -> A,
    at_the_other: impl AsyncFnOnce(Person) -> B,
) -> ((Result<(), MeshError>, A), (Result<(), MeshError>, B)) {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let at = free();
    let (pairs, mut shows) = Person::new();
    let (joins, mut asks) = Person::new();
    let node = only_pairs(home, &clock, Box::new(Nobody)).unwrap();
    let (joining, _service) = only_pairs(other, &clock, Box::new(Tcp::default())).unwrap();
    let pair = shows_a_code(node, listen(at).unwrap(), at, &mut shows);
    let join = asks_for_a_code(&joining, Some(at.to_string()), &mut asks);
    let all = async { tokio::join!(pair, at_home(pairs), join, at_the_other(joins)) };
    let (pair, a, join, b) = timeout(HANG, all).await.expect("a hang");
    ((pair, a), (join, b))
}

/// Pairs the computers as their one person does, who calls the one that joins `name`, and the
/// other one `desk`.
pub(super) async fn pair(home: &Held, other: &Held, name: &str) -> SocketAddr {
    const OWN: &str = "This computer's fingerprint is";
    let (code, typed) = tokio::sync::oneshot::channel();
    let at_home = async |mut person: Person| {
        let shown = person.until("allow it.").await;
        let command = Person::set_in(&shown, "On the other computer, run").to_owned();
        let own = Person::set_in(&shown, OWN).to_owned();
        code.send(Person::set_in(&shown, "good for one computer.").to_owned()).unwrap();
        let shown = person.until("Name:").await;
        let others = Person::set_in(&shown, "Its fingerprint is").to_owned();
        person.types(name).await;
        ([own, others], command, person.until("leave both running.").await)
    };
    let at_the_other = async |mut person: Person| {
        let shown = person.until("Code (press only Enter to stop):").await;
        assert!(shown.starts_with("If you go on, the other computer can start agents"), "{shown}");
        let own = Person::set_in(&shown, OWN).to_owned();
        let others = person.joins(&typed.await.unwrap()).await;
        let last = person.until("leave it running.").await;
        assert!(last.contains("takes orders from desk now"), "{last}");
        [others, own]
    };
    let ((pairs, home), (joins, prints)) = both(home, other, at_home, at_the_other).await;
    let (at_home, command, last) = home;
    assert_eq!((pairs, joins), (Ok(()), Ok(())));
    assert_eq!(at_home, prints, "the person compares the two on both");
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
        let shown = person.until("allow it.").await;
        code.send(Person::set_in(&shown, "good for one computer.").to_owned()).unwrap();
        person.until("Name:").await;
        person.types("").await;
        person.until("Nothing changed.").await
    };
    let at_the_other = async |mut person: Person| {
        person.until("Code (press only Enter to stop):").await;
        person.joins(&typed.await.unwrap()).await;
    };
    let ((pairs, shown), (joins, ())) = both(&desk, &laptop, at_home, at_the_other).await;
    assert!(shown.contains("It was turned away."), "{shown}");
    assert_eq!((pairs, joins), (Ok(()), Err(MeshError::NotPaired(End::Refused))));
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
        let shown = person.until("allow it.").await;
        code.send(Person::set_in(&shown, "good for one computer.").to_owned()).unwrap();
        person.until("Name:").await;
        person.types("laptop").await;
    };
    let at_the_other = async |mut person: Person| {
        person.until("Code (press only Enter to stop):").await;
        person.types(&typed.await.unwrap()).await;
        person.until("Name:").await;
        person.types("").await;
        person.until("Nothing changed.").await;
    };
    let ((pairs, ()), (joins, ())) = both(&desk, &laptop, at_home, at_the_other).await;
    assert_eq!((pairs, joins), (Err(MeshError::NotPaired(End::Refused)), Ok(())));
    assert_eq!((paired(&desk), paired(&laptop)), (vec![], vec![]));
}

#[tokio::test]
async fn a_code_that_was_mistyped_is_asked_for_again() {
    let place = Place::new();
    let (desk, laptop) = (computer(&place.0, "desk"), computer(&place.0, "laptop"));
    let (code, typed) = tokio::sync::oneshot::channel();
    let at_home = async |mut person: Person| {
        let shown = person.until("allow it.").await;
        code.send(Person::set_in(&shown, "good for one computer.").to_owned()).unwrap();
        person.until("Name:").await;
        person.types("laptop").await;
    };
    let at_the_other = async |mut person: Person| {
        let asks = "Code (press only Enter to stop):";
        person.until(asks).await;
        person.types("ABCDE-FGHJK").await;
        let short = person.until(asks).await;
        person.types("AAAAA-AAAAA-AAAAA-AAAAA").await;
        let wrong = person.until(asks).await;
        person.joins(&typed.await.unwrap().to_lowercase().replace('-', "")).await;
        (short, wrong)
    };
    let ((pairs, ()), (joins, (short, wrong))) = both(&desk, &laptop, at_home, at_the_other).await;
    assert!(short.contains("That is no code: it needs 20 letters and digits."), "{short}");
    assert!(wrong.contains("The code did not match."), "{wrong}");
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
        let shown = person.until("allow it.").await;
        code.send(Person::set_in(&shown, "good for one computer.").to_owned()).unwrap();
        person.until("Name:").await;
        person.types("worker").await;
        let again = person.until("Name:").await;
        person.types("tower").await;
        again
    };
    let at_the_other = async |mut person: Person| {
        person.until("Code (press only Enter to stop):").await;
        person.joins(&typed.await.unwrap()).await
    };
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
    let (node, _service) = only_pairs(&laptop, &clock, Box::new(Tcp::default())).unwrap();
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
        let (joined, ()) = tokio::join!(asks_for_a_code(&node, None, &mut talk), types);
        assert_eq!(joined, Ok(()));
    }
    assert_eq!(paired(&laptop), []);
}

#[tokio::test]
async fn why_two_computers_did_not_pair_is_said() {
    let place = Place::new();
    let laptop = computer(&place.0, "laptop");
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let (node, _service) = only_pairs(&laptop, &clock, Box::new(Tcp::default())).unwrap();
    let (mut person, mut talk) = Person::new();
    let nobodys = Some(free().to_string());
    let types = async {
        person.until("Code (press only Enter to stop):").await;
        person.types("AAAAA-AAAAA-AAAAA-AAAAA").await;
    };
    let (joined, ()) = tokio::join!(asks_for_a_code(&node, nobodys, &mut talk), types);
    let why = joined.unwrap_err();
    assert_eq!(why, MeshError::NotPaired(End::Unreachable));
    assert!(why.to_string().contains("`eileen mesh pair` has to run on the other one"), "{why}");

    let at = free();
    let _another_program = TcpListener::bind(at).unwrap();
    assert_eq!(listen(at).err(), Some(MeshError::PortTaken(at.port())));
    let folder = laptop.folder().path().join("roster.json");
    assert!(fs::read_to_string(folder).unwrap().contains("\"paired\": []"));
}
