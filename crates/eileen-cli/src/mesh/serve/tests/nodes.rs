//! `eileen mesh serve` on one node, and another node that comes to it. Both are as they run, joined
//! in memory, and so is all that `Served` does. So this also shows that whatever opens a request has
//! the terminal look, and that an answer gets to the agent as it was given.

use std::future::pending;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::mpsc;

use eileen_contracts::core_io::EffectFamily;
use eileen_contracts::ids::AgentId;
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEnd, AgentEvent, PermitBy, RouteOffer, StartAgent, Want, WantCovers, name,
};
use eileen_mesh::backend::Happened;
use eileen_mesh::host::{Running, Session, SessionStarter, Told};
use eileen_mesh::serve::{Later, Network, Way, Wire};
use eileen_platform::{CheckAnswer, FakePerson};
use eileen_rt::channel::Sender;
use eileen_rt::task::spawn;
use serde_json::{Value, to_value};
use tokio::io::duplex;
use tokio::time::{Instant, advance, pause, sleep};

use super::*;
use crate::mesh::asks::terminal::tests::{ROOM, Reader, run};
use crate::mesh::hub::tests::{part, quiet};
use crate::mesh::talk::Typed;

/// How long a test waits for what comes at once.
const HANG: Duration = Duration::from_secs(10);

/// What an agent hears of something that it wanted.
type Heard = (Option<WantCovers>, PermitBy, Option<String>);

/// Runs an agent that wants one thing after another, and passes on what it hears.
struct Wants(Sender<Heard>);

impl SessionStarter for Wants {
    fn offers(&self) -> Vec<RouteOffer> {
        vec![RouteOffer { route: Route::CLAUDE, version: None }]
    }

    fn run(&self, _start: StartAgent, mut session: Session) -> Running {
        let hears = self.0.clone();
        Box::pin(async move {
            session.report(AgentEvent::Started { model: None, folder: None });
            let mut number = 0;
            let mut wants = |session: &mut Session| {
                number += 1;
                session.want(Want { covers: WantCovers::SameCall, ..run(number).want })
            };
            let mut open = wants(&mut session);
            while let Some(told) = session.next().await {
                if let Told::Permit { request, allowed, by, words } = told {
                    assert_eq!(Ok(request), open);
                    hears.send((allowed, by, words)).await.unwrap();
                    open = wants(&mut session);
                }
            }
            AgentEnd::Stopped
        })
    }
}

/// The one way from a computer to its home.
struct Cable(Sender<Wire>);

impl Network for Cable {
    fn ways<'a>(&'a self, _place: &'a str) -> Later<'a, Vec<Way>> {
        let there = self.0.clone();
        let way: Way = Box::pin(async move {
            let (here, end) = duplex(1 << 16);
            if there.send(Box::new(end)).await.is_err() {
                pending::<()>().await;
            }
            let here: Wire = Box::new(here);
            Ok(here)
        });
        Box::pin(async { vec![way] })
    }
}

struct Socket(Receiver<Wire>);

impl Listener for Socket {
    fn accept(&mut self) -> Later<'_, io::Result<(Wire, IpAddr)>> {
        Box::pin(async {
            match self.0.recv().await {
                Some(wire) => Ok((wire, Ipv4Addr::LOCALHOST.into())),
                None => pending().await,
            }
        })
    }
}

/// What every agent of a hub sends, for a hub without any.
const NOTHING: &[EffectFamily] =
    &[EffectFamily::Worker, EffectFamily::Hook, EffectFamily::ToolReply];

/// `eileen mesh serve` over this node, which takes what comes through `socket`.
fn served(node: Node, service: Service, socket: Receiver<Wire>) -> Served {
    let hub = Hub::new(vec![quiet("quiet", NOTHING)], None).unwrap();
    let (data_dir, session) = (PathBuf::new(), SessionId::from_parts(1, 1));
    let at = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 46370);
    let listener: Box<dyn Listener> = Box::new(Socket(socket));
    Served { hub, data_dir, session, node, service, listener: Some(listener), door: None, at }
}

/// A desk that gives the orders, a studio that takes them and runs its agents with this, and what
/// goes from one to the other.
fn desk_and_studio(
    starter: impl SessionStarter + 'static,
) -> ((Node, Service), (Node, Service), Receiver<Wire>) {
    let [mut desk, mut studio] =
        [1, 2].map(|number| Roster::new([number; 16], [number; 32]).unwrap());
    studio.pair(desk.keys().public(), "desk", Some("desk:46370")).unwrap();
    desk.pair(studio.keys().public(), "studio", None).unwrap();
    let (cable, socket) = channel::bounded("test.cable", ROOM);
    (node(desk, Nobody, Nobody), node(studio, starter, Cable(cable)), socket)
}

#[tokio::test]
async fn an_agent_on_another_computer_hears_what_the_person_here_answers() {
    let (tells, mut heard) = channel::bounded("test.heard", ROOM);
    let ((desk, desks), (_studio, studios), socket) = desk_and_studio(Wants(tells));
    let studios = spawn("test.studio", studios.run(None, pending()));

    let (mut person, asked) = (Reader::default(), Asked::new());
    asked.check.set_person(FakePerson::Answers(CheckAnswer::Allowed));
    let (keys, typed) = channel::bounded("test.typed", ROOM);
    let talk = Talk::new(typed, person.screen.clone());
    let (desks, shutdown) = (served(desk.clone(), desks, socket), Shutdown::new());
    let desks = spawn("test.desk", desks.run(shutdown.clone(), talk, Some(asked.person())));

    person.until(ASKED_HERE).await;
    person.until("studio is connected.").await;
    let agent = AgentId::from_parts(1, 1);
    let start = StartAgent {
        agent,
        route: Route::CLAUDE,
        label: "fix-login".to_owned(),
        folder: String::new(),
        model: None,
        task: "Fix the login.".to_owned(),
    };
    let Ok(Value::Object(start)) = to_value(start) else { panic!("a request is an object") };
    let there = desk.paired()[0].0.machine().unwrap().clone();
    desk.carry(&there, name::START, start).await.unwrap();
    let by = PermitBy::Person;
    for (number, line, hears, said) in [
        (1, "yes", (Some(WantCovers::ThisCall), by, None), "yes"),
        (2, "always", (Some(WantCovers::SameCall), by, None), "`always`"),
        (3, "no, use the tests", (None, by, Some("use the tests".to_owned())), "no"),
        (4, "no", (None, by, None), "no"),
    ] {
        person.until(&format!("  command        | run {number}\n")).await;
        person.until("a few words for the agent.").await;
        // The terminal has a thread of its own, so its clock runs on. By then it can be read.
        let at = Instant::now() + Duration::from_mins(1);
        keys.send(Typed { line: line.to_owned(), at }).await.unwrap();
        assert_eq!(timeout(HANG, heard.recv()).await.unwrap(), Some(hears));
        person.until(&format!("Claude on studio (fix-login) was told {said}.")).await;
    }
    shutdown.trigger();
    timeout(HANG, desks).await.unwrap().unwrap().unwrap();
    studios.abort();
}

/// Its agents are another computer's, and that one asks its own person.
#[tokio::test]
async fn a_computer_that_gives_no_orders_asks_nobody() {
    let (_desk, (studio, studios), socket) = desk_and_studio(Nobody);
    let (mut person, asked) = (Reader::default(), Asked::new());
    let (_keys, typed) = channel::bounded("test.typed", ROOM);
    let talk = Talk::new(typed, person.screen.clone());
    let shutdown = Shutdown::new();
    let runs = Served { listener: None, ..served(studio.clone(), studios, socket) };
    let runs = spawn("test.studio", runs.run(shutdown.clone(), talk, Some(asked.person())));
    person.until("Agents started from desk run here").await;
    assert!(studio.permits(false).is_some(), "it offers to ask somebody");
    shutdown.trigger();
    timeout(HANG, runs).await.unwrap().unwrap().unwrap();
}

/// A terminal that somebody stopped with Ctrl+S: it takes nothing until the test is over.
struct Stopped(mpsc::Receiver<()>);

impl Write for Stopped {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        // Long after the test would have failed.
        _ = self.0.recv_timeout(3 * HANG);
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_terminal_that_stands_still_holds_up_neither_the_node_nor_its_end() {
    let ((desk, desks), (studio, studios), socket) = desk_and_studio(Nobody);
    let mut events = studio.events();
    let studios = spawn("test.studio", studios.run(None, pending()));
    let (_holds, stands_still) = mpsc::sync_channel(0);
    let shutdown = Shutdown::new();
    let talk = Talk::nobody(Stopped(stands_still));
    let runs = served(desk, desks, socket).run(shutdown.clone(), talk, None);
    let desk = spawn("test.desk", runs);
    let came = timeout(HANG, events.recv()).await.expect("nobody came").unwrap();
    assert_eq!(came.what, Happened::Up);

    // While a thread stands still, a clock that was stopped goes on only by hand.
    pause();
    shutdown.trigger();
    let stops = Instant::now();
    while !desk.is_finished() {
        assert!(stops.elapsed() < 2 * TERMINAL_ENDS, "the end waits for the terminal");
        advance(Duration::from_millis(50)).await;
    }
    assert!(stops.elapsed() >= TERMINAL_ENDS, "a line on its way has time to get there");
    desk.await.unwrap().unwrap();
    studios.abort();
}

/// A terminal whose thread fails at the first line.
struct Breaks;

impl Write for Breaks {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        panic!("a fault of the terminal's thread")
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_fault_of_the_terminals_thread_ends_the_rest_and_is_told() {
    let ((desk, desks), _studio, socket) = desk_and_studio(Nobody);
    let runs = served(desk, desks, socket).run(Shutdown::new(), Talk::nobody(Breaks), None);
    let ended = timeout(HANG, runs).await.expect("it goes on without a terminal");
    assert_eq!(ended.unwrap_err().to_string(), "Eileen stopped: the terminal component ended.");
}

/// The clock stands still while the terminal's thread runs, so a wait for that one never ends.
#[tokio::test(start_paused = true)]
async fn a_node_that_fails_does_not_wait_for_a_terminal_that_nobody_told_to_stop() {
    let ((desk, desks), _studio, socket) = desk_and_studio(Nobody);
    let hub = Hub::new(vec![part("ends", NOTHING, |_| async { Ok(()) })], None).unwrap();
    let starts = Instant::now();
    let fails = Served { hub, ..served(desk, desks, socket) };
    let fails = fails.run(Shutdown::new(), Talk::nobody(io::sink()), None);
    assert!(timeout(HANG, fails).await.expect("a hang").is_err());
    assert!(starts.elapsed() < TERMINAL_ENDS);
}

#[tokio::test(start_paused = true)]
async fn a_person_reads_who_comes_and_goes_and_of_no_home_that_was_there() {
    let ((_desk, desks), (studio, studios), socket) = desk_and_studio(Nobody);
    let news = || News::new(&studio, "Hello.".to_owned());
    let (mut news, mut late) = (news(), news());
    assert_eq!((news.next().await, late.next().await), ("Hello.".to_owned(), "Hello.".to_owned()));
    let stop = Shutdown::new();
    let studios = spawn("test.studio", studios.run(None, pending()));
    let ends = stop.clone();
    let listener: Box<dyn Listener> = Box::new(Socket(socket));
    let desks = spawn("test.desk", async move { desks.run(Some(listener), ends.wait()).await });
    let mut comes = studio.events();
    timeout(HANG, comes.recv()).await.expect("it did not come").unwrap();
    // The terminal stood still until long after the look for the homes was due.
    sleep(Duration::from_mins(1)).await;
    let next = timeout(HANG, news.next()).await;
    assert_eq!(next.as_deref(), Ok("desk is connected."));
    assert!(timeout(HANG, news.next()).await.is_err(), "nothing else happened");
    stop.trigger();
    desks.await.unwrap();
    let next = timeout(HANG, news.next()).await;
    assert_eq!(next.as_deref(), Ok("desk is away."));
    // And who reads only now does not read that it never came.
    assert_eq!(late.next().await, "desk is connected.");
    studios.abort();
}
