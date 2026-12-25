//! An agent on one node, and the person at the terminal of the node that started it. The two are as
//! they run, joined in memory. So this shows that whatever opens a request has the terminal look,
//! and that an answer gets to the agent as it was given.

use std::future::pending;
use std::net::{IpAddr, Ipv4Addr};

use eileen_contracts::ids::AgentId;
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{AgentEnd, AgentEvent, RouteOffer, StartAgent, name};
use eileen_mesh::backend::Carry as _;
use eileen_mesh::host::{Host, Running, Session, SessionStarter, Told};
use eileen_mesh::roster::Roster;
use eileen_mesh::serve::{Later, Listener, Network, Node, Parts, Service, Way, Wire};
use eileen_stdx::clock::{Clock, SystemClock};
use serde_json::{Value, to_value};
use tokio::io::duplex;

use super::*;
use crate::mesh::folder::draw;
use crate::mesh::pairing::Nobody;

/// What an agent hears of something that it wanted.
type Heard = (bool, PermitBy, Option<String>);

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
            let mut number = 1;
            let mut open = session.want(run(number).want).unwrap();
            while let Some(told) = session.next().await {
                if let Told::Permit { request, allowed, by, words } = told {
                    assert_eq!(request, open);
                    hears.send((allowed, by, words)).await.unwrap();
                    number += 1;
                    open = session.want(run(number).want).unwrap();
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

fn node(
    roster: Roster,
    starter: impl SessionStarter + 'static,
    network: impl Network + 'static,
) -> (Node, Service) {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let parts = Parts {
        roster,
        keep: Box::new(|_| Ok(())),
        host: Host::new(Box::new(starter), Arc::clone(&clock)),
        release: "0.1.0".to_owned(),
        random: Box::new(draw),
        clock,
        network: Box::new(network),
    };
    Node::new(parts).unwrap()
}

fn comes(event: &MeshEvent) -> Option<String> {
    matches!(event.what, Happened::Up).then(|| "studio is connected.".to_owned())
}

#[tokio::test(start_paused = true)]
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

    let (mut person, asked) = (Reader::default(), Asked::new());
    asked.check.set_person(FakePerson::Answers(CheckAnswer::Allowed));
    let (keys, typed) = channel::bounded("test.typed", ROOM);
    let (over, ended) = oneshot::channel::<()>();
    let terminal = runs(
        Talk::new(typed, person.screen.clone()),
        Some((desk.permits(false).unwrap(), asked.person())),
        desk.events(),
        comes,
        async { drop(ended.await) },
    );
    let terminal = spawn("test.terminal", terminal);
    let desks = spawn("test.desk", desks.run(Some(Box::new(Socket(socket))), pending()));
    let studios = spawn("test.studio", studios.run(None, pending()));

    person.until("studio is connected.").await;
    let agent = AgentId::from_parts(1, 1);
    let (label, task) = ("fix-login".to_owned(), "Fix the login.".to_owned());
    let (route, folder) = (Route::CLAUDE, String::new());
    let start = to_value(StartAgent { agent, route, label, folder, model: None, task });
    let Ok(Value::Object(start)) = start else { panic!("a request is an object") };
    desk.carry(&there, name::START, start).await.unwrap();
    let by = PermitBy::Person;
    for (number, line, hears, said) in [
        (1, "yes", (true, by, None), "yes"),
        (2, "no, use the tests", (false, by, Some("use the tests".to_owned())), "no"),
        (3, "no", (false, by, None), "no"),
    ] {
        person.until(&format!("  command        | run {number}\n")).await;
        person.until("that the agent is to hear.").await;
        sleep(READ).await;
        keys.send(Typed::now(line)).await.unwrap();
        assert_eq!(timeout(HANG, heard.recv()).await.unwrap(), Some(hears));
        person.until(&format!("Claude on studio (fix-login) was told {said}.")).await;
    }
    over.send(()).unwrap();
    timeout(HANG, terminal).await.unwrap().unwrap();
    desks.abort();
    studios.abort();
}
