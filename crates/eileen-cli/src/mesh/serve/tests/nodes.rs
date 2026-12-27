//! `eileen mesh serve` on one node, and another node that comes to it. Both are as they run, joined
//! in memory, and so is all that `Served` does. So this also shows that whatever opens a request has
//! the terminal look, that an answer gets to the agent as it was given, and that what the person
//! allows for a while holds there until it ends, and only where a terminal shows it.

use std::future::pending;
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::mpsc;

use eileen_contracts::core_io::EffectFamily;
use eileen_contracts::ids::{AgentId, BypassId};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEnd, AgentEvent, Bypass, BypassCovers, BypassEnds, PermitBy, RouteOffer, StartAgent, Want,
    WantCovers, WantNeed, name,
};
use eileen_mesh::backend::Happened;
use eileen_mesh::host::{Covered, Running, Session, SessionStarter, Told};
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::{Later, Network, Shows, Way, Wire};
use eileen_platform::{CheckAnswer, FakePerson};
use eileen_rt::channel::Sender;
use eileen_rt::task::spawn;
use serde_json::{Value, to_value};
use tokio::io::duplex;
use tokio::task::{JoinHandle, yield_now};
use tokio::time::{Instant, advance, pause, sleep};

use super::*;
use crate::mesh::asks::terminal::tests::{Folder, NOW, ROOM, Reader, run};
use crate::mesh::hub::tests::{part, quiet};
use crate::mesh::talk::Typed;

/// Longer than any wait here, where the clock runs, and shorter than whoever runs the tests waits.
const HANG: Duration = Duration::from_secs(20);

/// A file of the record from a month before [`NOW`].
const TOO_OLD: &str = "allowed.2026-11-24.jsonl";

/// What an agent hears of something that it wanted.
type Heard = (Option<WantCovers>, PermitBy, Option<String>);

/// Runs an agent that wants one thing after another, each of which needs this, and passes on what it
/// hears.
struct Wants(Sender<Heard>, WantNeed);

impl SessionStarter for Wants {
    fn offers(&self) -> Vec<RouteOffer> {
        vec![RouteOffer { route: Route::CLAUDE, version: None }]
    }

    fn run(&self, _start: StartAgent, mut session: Session) -> Running {
        let (hears, needs) = (self.0.clone(), self.1);
        Box::pin(async move {
            session.report(AgentEvent::Started { model: None, folder: None });
            let mut number = 0;
            let mut wants = |session: &mut Session| {
                number += 1;
                let (covers, needs) = (WantCovers::SameCall, vec![needs]);
                session.want(Want { covers, needs, ..run(number).want })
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

/// Runs an agent that passes on what it hears of the bypass mode.
struct Hears(Sender<Covered>);

impl SessionStarter for Hears {
    fn offers(&self) -> Vec<RouteOffer> {
        vec![RouteOffer { route: Route::CLAUDE, version: None }]
    }

    fn run(&self, _start: StartAgent, mut session: Session) -> Running {
        let hears = self.0.clone();
        Box::pin(async move {
            session.report(AgentEvent::Started { model: None, folder: None });
            while let Some(told) = session.next().await {
                if let Told::Mode(covered) = told {
                    hears.send(covered).await.unwrap();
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
fn served(node: Node, service: Service, socket: Receiver<Wire>, folder: &Folder) -> Served {
    let hub = Hub::new(vec![quiet("quiet", NOTHING)], None).unwrap();
    let (data_dir, session) = (PathBuf::new(), SessionId::from_parts(1, 1));
    // One that stands still, or the record could begin another day meanwhile.
    let (folder, clock) = (folder.0.clone(), Arc::new(ManualClock::new(NOW)));
    let at = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 46370);
    let listener: Option<Box<dyn Listener>> = Some(Box::new(Socket(socket)));
    Served { hub, data_dir, folder, clock, session, node, service, listener, door: None, at }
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

/// Has `desk` start an agent on the computer that takes its orders, and gives that computer.
async fn starts(desk: &Node) -> MachineId {
    let start = StartAgent {
        agent: AgentId::from_parts(1, 1),
        route: Route::CLAUDE,
        label: "fix-login".to_owned(),
        folder: String::new(),
        model: None,
        task: "Fix the login.".to_owned(),
    };
    let Ok(Value::Object(start)) = to_value(start) else { panic!("a request is an object") };
    let there = desk.paired()[0].0.machine().unwrap().clone();
    desk.carry(&there, name::START, start).await.unwrap();
    there
}

/// The person's computer, called desk, and the other one, called studio, with an agent that desk
/// started there.
struct Two {
    person: Reader,
    keys: Sender<Typed>,
    heard: Receiver<Heard>,
    /// Where desk keeps its record.
    folder: Folder,
    studio: Node,
    runs: [JoinHandle<()>; 2],
    shutdown: Shutdown,
    /// The system's check, which this person passes each time.
    _asked: Asked,
}

impl Two {
    async fn new() -> Self {
        Self::whose_agent_needs(WantNeed::Yes).await
    }

    async fn whose_agent_needs(needs: WantNeed) -> Self {
        let (tells, heard) = channel::bounded("test.heard", ROOM);
        let ((desk, desks), (studio, studios), socket) = desk_and_studio(Wants(tells, needs));
        let studios = spawn("test.studio", studios.run(None, pending()));

        let (mut person, asked, folder) = (Reader::default(), Asked::new(), Folder::new());
        fs::write(folder.0.join(TOO_OLD), "").unwrap();
        asked.check.set_person(FakePerson::Answers(CheckAnswer::Allowed));
        let (keys, typed) = channel::bounded("test.typed", ROOM);
        let talk = Talk::new(typed, person.screen.clone());
        let desks = served(desk.clone(), desks, socket, &folder);
        let (shutdown, system) = (Shutdown::new(), asked.person());
        let runs = desks.run(shutdown.clone(), talk, Some(system));
        let desks = spawn("test.desk", async { runs.await.unwrap() });

        read(&mut person, ASKED_HERE).await;
        read(&mut person, "studio is connected.").await;
        starts(&desk).await;
        let runs = [desks, studios];
        Self { person, keys, heard, folder, studio, runs, shutdown, _asked: asked }
    }

    async fn until(&mut self, words: &str) {
        read(&mut self.person, words).await;
    }

    /// Types a line once a request can be read. The terminal has a thread of its own, so its clock
    /// runs on.
    async fn types(&self, line: &str) {
        let at = Instant::now() + Duration::from_mins(1);
        self.keys.send(Typed { line: line.to_owned(), at }).await.unwrap();
    }

    /// What the agent hears next.
    async fn hears(&mut self) -> Heard {
        let hears = timeout(HANG, self.heard.recv()).await;
        hears.ok().flatten().unwrap_or_else(|| panic!("nothing: {:?}", self.person.screen.shown()))
    }

    /// Ends both, and gives the folder with the record, from which the old part has gone by then.
    async fn ends(self) -> Folder {
        let goes = async {
            while self.folder.names().iter().any(|name| name == TOO_OLD) {
                yield_now().await;
            }
        };
        timeout(HANG, goes).await.unwrap();
        self.shutdown.trigger();
        let [desks, studios] = self.runs;
        timeout(HANG, desks).await.unwrap().unwrap();
        studios.abort();
        self.folder
    }
}

/// Reads on until `words` are there.
async fn read(person: &mut Reader, words: &str) {
    let screen = person.screen.clone();
    let reads = timeout(HANG, person.until(words)).await;
    assert!(reads.is_ok(), "no {words:?} in {:?}", screen.shown());
}

#[tokio::test]
async fn an_agent_on_another_computer_hears_what_the_person_here_answers() {
    let mut two = Two::new().await;
    let by = PermitBy::Person;
    for (number, line, hears, said) in [
        (1, "yes", (Some(WantCovers::ThisCall), by, None), "yes"),
        (2, "always", (Some(WantCovers::SameCall), by, None), "`always`"),
        (3, "no, use the tests", (None, by, Some("use the tests".to_owned())), "no"),
        (4, "no", (None, by, None), "no"),
    ] {
        two.until(&format!("  command        | run {number}\n")).await;
        two.until("a few words for the agent.").await;
        two.types(line).await;
        assert_eq!(two.hears().await, hears);
        two.until(&format!("Claude on studio (fix-login) was told {said}.")).await;
    }
    let on_record = two.ends().await.names();
    assert!(on_record.is_empty(), "only what the mode let through is: {on_record:?}");
}

#[tokio::test]
async fn an_agent_there_goes_on_without_a_yes_while_everything_is_allowed_and_shown() {
    let mut two = Two::new().await;
    let mut modes = two.studio.modes().unwrap();
    two.until("a few words for the agent.").await;
    two.types("allow everything on studio").await;
    two.until("From now on everything is allowed on studio, for 1 hour.").await;
    timeout(HANG, modes.changed()).await.unwrap();
    let [shown] = modes.now().try_into().unwrap();
    assert_eq!((shown.computer.as_str(), &shown.agent), ("desk", &None));
    assert!(shown.left.is_some_and(|left| left <= Duration::from_hours(1)), "{shown:?}");
    modes.stands(shown.id);
    // What waited goes on too.
    let by_mode = (Some(WantCovers::ThisCall), PermitBy::Bypass, None);
    for _ in 0..3 {
        assert_eq!(two.hears().await, by_mode);
    }

    // Whoever sits there ends it.
    modes.end(shown.id);
    timeout(HANG, modes.changed()).await.unwrap();
    assert_eq!(modes.now(), []);
    two.until("no longer allowed on studio: somebody ended it there").await;
    // The agent first hears of what went through by then.
    while two.heard.try_recv().is_ok() {}
    two.until("a few words for the agent.").await;
    two.types("no").await;
    let mut hears = two.hears().await;
    while hears == by_mode {
        hears = two.hears().await;
    }
    assert_eq!(hears, (None, PermitBy::Person, None));
    let rows = two.ends().await.rows();
    let [began, let_through @ .., ended] = rows.as_slice() else { panic!("{rows:?}") };
    assert_eq!((began.as_str(), ended.as_str()), ("began", "ended there"));
    assert!(let_through.len() >= 3, "{rows:?}");
    assert!(let_through.iter().all(|row| row.starts_with("allowed ")), "{rows:?}");
}

/// Its computer lets it want that only where the Eileen here says that it knows the mode.
#[tokio::test]
async fn what_eileen_blocks_there_runs_once_everything_is_allowed() {
    let mut two = Two::whose_agent_needs(WantNeed::Bypass).await;
    let mut modes = two.studio.modes().unwrap();
    two.until("wants something that Eileen blocks unless you\nallow everything").await;
    let (allowed, by, words) = two.hears().await;
    assert_eq!((allowed, by), (None, PermitBy::Rule));
    assert!(words.unwrap().contains("allows everything"), "it can tell its person what helps");
    assert!(ASKED_HERE.contains("`allow everything`"), "and they read what to type");
    two.types("allow everything").await;
    timeout(HANG, modes.changed()).await.unwrap();
    modes.stands(modes.now()[0].id);
    let mut hears = two.hears().await;
    while hears.1 == PermitBy::Rule {
        hears = two.hears().await;
    }
    assert_eq!(hears, (Some(WantCovers::ThisCall), PermitBy::Bypass, None));
    two.ends().await;
}

#[tokio::test]
async fn where_nothing_there_shows_the_mode_the_person_is_asked_as_before() {
    let mut two = Two::new().await;
    two.until("a few words for the agent.").await;
    two.types("allow everything").await;
    two.until("It cannot begin on studio, since nothing there would show it.").await;
    two.until("a few words for the agent.").await;
    two.types("no").await;
    assert_eq!(two.hears().await, (None, PermitBy::Person, None));
    assert_eq!(two.ends().await.rows(), ["began", "ended not_shown"]);
}

/// Its agents are another computer's, and that one asks its own person.
#[tokio::test]
async fn a_computer_that_gives_no_orders_asks_nobody() {
    let (_desk, (studio, studios), socket) = desk_and_studio(Nobody);
    let (mut person, asked) = (Reader::default(), Asked::new());
    let (_keys, typed) = channel::bounded("test.typed", ROOM);
    let talk = Talk::new(typed, person.screen.clone());
    let (shutdown, folder) = (Shutdown::new(), Folder::new());
    let runs = Served { listener: None, ..served(studio.clone(), studios, socket, &folder) };
    let runs = spawn("test.studio", runs.run(shutdown.clone(), talk, Some(asked.person())));
    person.until("Agents started from desk run here").await;
    assert!(studio.permits(false).is_some(), "it offers to ask somebody");
    shutdown.trigger();
    timeout(HANG, runs).await.unwrap().unwrap().unwrap();
}

#[tokio::test]
async fn whoever_sits_at_a_computer_sees_the_bypass_mode_there_and_ends_it() {
    let id = BypassId::from_parts(1, 1);
    let ends = BypassEnds::After { seconds: 3_600 };
    let mode = || vec![Bypass { id, covers: BypassCovers::All, ends }];
    for is_seen in [true, false] {
        let (tells, mut heard) = channel::bounded("test.heard", ROOM);
        let ((desk, desks), (studio, studios), socket) = desk_and_studio(Hears(tells));
        let permits = desk.permits(true).unwrap();
        let desks = spawn("test.desk", desks.run(Some(Box::new(Socket(socket))), pending()));
        let (mut person, folder) = (Reader::default(), Folder::new());
        let (keys, typed) = channel::bounded("test.typed", ROOM);
        let talk = Talk::new(typed, person.screen.clone());
        let talk = if is_seen { talk.seen() } else { talk };
        // It only joined another, so nobody comes to it.
        let (_, nobody) = channel::bounded("test.cable", ROOM);
        let studios = Served { listener: None, ..served(studio, studios, nobody, &folder) };
        let shutdown = Shutdown::new();
        let studios = spawn("test.studio", studios.run(shutdown.clone(), talk, None));

        read(&mut person, "desk is connected.").await;
        let there = starts(&desk).await;
        permits.mode(&there, mode());
        if is_seen {
            let begins = "The bypass mode is on for the agents from desk, for 1 hour from now.";
            read(&mut person, begins).await;
            let covered = timeout(HANG, heard.recv()).await.unwrap();
            assert!(matches!(covered, Some(Covered::For(_))), "{covered:?}");
            until_it_says(&permits, &there, id, Shows::Yes).await;
            keys.send(Typed::now("off")).await.unwrap();
            read(&mut person, "The bypass mode is over for the agents from desk.").await;
            assert_eq!(timeout(HANG, heard.recv()).await.unwrap(), Some(Covered::No));
        }
        until_it_says(&permits, &there, id, Shows::No).await;
        assert!(heard.try_recv().is_err(), "nothing else is told");
        shutdown.trigger();
        timeout(HANG, studios).await.unwrap().unwrap().unwrap();
        desks.abort();
    }
}

/// Waits until `there` has said this of the mode `id`.
async fn until_it_says(permits: &Permits, there: &MachineId, id: BypassId, says: Shows) {
    let said = async {
        while permits.shown(there, id) != says {
            permits.turned().await;
        }
    };
    timeout(HANG, said).await.unwrap();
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
    let folder = Folder::new();
    let runs = served(desk, desks, socket, &folder).run(shutdown.clone(), talk, None);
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
    let folder = Folder::new();
    let runs = served(desk, desks, socket, &folder);
    let runs = runs.run(Shutdown::new(), Talk::nobody(Breaks), None);
    let ended = timeout(HANG, runs).await.expect("it goes on without a terminal");
    assert_eq!(ended.unwrap_err().to_string(), "Eileen stopped: the terminal component ended.");
}

/// The clock stands still while the terminal's thread runs, so a wait for that one never ends.
#[tokio::test(start_paused = true)]
async fn a_node_that_fails_does_not_wait_for_a_terminal_that_nobody_told_to_stop() {
    let ((desk, desks), _studio, socket) = desk_and_studio(Nobody);
    let hub = Hub::new(vec![part("ends", NOTHING, |_| async { Ok(()) })], None).unwrap();
    let starts = Instant::now();
    let folder = Folder::new();
    let fails = Served { hub, ..served(desk, desks, socket, &folder) };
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
