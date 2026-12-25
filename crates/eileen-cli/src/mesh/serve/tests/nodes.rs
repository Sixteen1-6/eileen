//! An agent on one node, and the person at the terminal of `eileen mesh serve` on the node that
//! started it. Both nodes are as they run, joined in memory, and so is all that `Served` does. So
//! this shows that whatever opens a request has the terminal look, and that an answer gets to the
//! agent as it was given.

use std::future::pending;
use std::net::{IpAddr, Ipv4Addr};

use eileen_contracts::core_io::EffectFamily;
use eileen_contracts::ids::AgentId;
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEnd, AgentEvent, PermitBy, RouteOffer, StartAgent, Want, WantCovers, name,
};
use eileen_mesh::host::{Running, Session, SessionStarter, Told};
use eileen_mesh::serve::{Later, Network, Way, Wire};
use eileen_platform::{CheckAnswer, FakePerson};
use eileen_rt::channel::Sender;
use eileen_rt::task::spawn;
use serde_json::{Value, to_value};
use tokio::io::duplex;
use tokio::time::Instant;

use super::*;
use crate::mesh::asks::terminal::tests::{HANG, ROOM, Reader, run};
use crate::mesh::hub::tests::quiet;
use crate::mesh::talk::Typed;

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

/// The one way from the agent's computer to the other.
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

#[tokio::test]
async fn an_agent_on_another_computer_hears_what_the_person_here_answers() {
    let [mut desk, mut studio] =
        [1, 2].map(|number| Roster::new([number; 16], [number; 32]).unwrap());
    let there = studio.machine().clone();
    studio.pair(desk.keys().public(), "desk", Some("desk:46370")).unwrap();
    desk.pair(studio.keys().public(), "studio", None).unwrap();
    let (cable, socket) = channel::bounded("test.cable", ROOM);
    let (tells, mut heard) = channel::bounded("test.heard", ROOM);
    let (desk, desks) = node(desk, Nobody, Nobody);
    let (_studio, studios) = node(studio, Wants(tells), Cable(cable));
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
