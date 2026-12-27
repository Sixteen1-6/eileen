//! A computer whose Eileen starts again, and whose link is cut, while the person's Claude waits for its
//! agents or asked it something. The person's computer is a whole node, and the test plays the other
//! one over a real link.

use std::future::pending;

use eileen_mesh::agents::SERVES;
use eileen_mesh::conn::dial;
use eileen_mesh::link::PublicKey;
use eileen_mesh::node::{About, Heard, RunId};
use eileen_mesh::roster::Roster;
use eileen_mesh::serve::{Tcp, Wire};
use tokio::io::duplex;
use tokio::sync::mpsc;

use super::super::jobs::{Listens, node};
use super::super::sim::{Draw, about, paired};
use super::*;

/// What the other computer needs to reach the person's.
struct Home {
    events: Receiver<MeshEvent>,
    door: mpsc::Sender<Wire>,
    key: PublicKey,
    other: Roster,
    draw: Draw,
}

impl Home {
    fn new() -> (MeshTools, Self) {
        let (one, other) = paired();
        let (door, dialled) = mpsc::channel(1);
        let key = one.keys().public();
        let (home, serves) = node(one, host(), Box::new(Tcp::default()), Draw(1));
        spawn("test.home", serves.run(Some(Box::new(Listens(dialled))), pending()));
        let (events, clock) = (home.events(), Arc::new(ManualClock::new(WallTime(0))));
        let ids = Arc::new(SeqIds::new(STAMP));
        let tools = MeshTools::new(Arc::new(Carried(home)), clock, ids);
        (tools, Self { events, door, key, other, draw: Draw(2) })
    }

    /// Links `run` with the person's computer until `done` is. It does what it is asked, and when it
    /// is `mute`, only its lists arrive.
    async fn linked<T>(&mut self, run: &Run, mute: bool, done: impl Future<Output = T>) -> T {
        let Self { events, door, key, other, draw } = self;
        let (near, far) = duplex(1 << 16);
        door.try_send(Box::new(near)).unwrap();
        let id = RunId::from_random([run.number; 16]);
        let about = About { serves: SERVES, run: id, ..about() };
        let mut conn = dial(far, other, *key, about, draw.fresh()).await.unwrap();
        let serves = async {
            loop {
                let Heard::Ask { id, name, with } = conn.next().await.unwrap() else { continue };
                let answer = run.host.ask(&name, with);
                if !mute || name == name::LIST {
                    conn.answer(id, answer).unwrap();
                }
            }
        };
        let done = async {
            while events.recv().await.unwrap().what != Happened::Up {}
            done.await
        };
        tokio::select! { given = done => given, never = serves => match never {} }
    }
}

/// One run of the other computer's Eileen.
struct Run {
    number: u8,
    host: Host,
}

impl Run {
    fn new(number: u8) -> Self {
        Self { number, host: host() }
    }

    fn agents(&self) -> usize {
        self.host.ask(name::LIST, Body::new()).unwrap()["agents"].as_array().unwrap().len()
    }
}

fn host() -> Host {
    Host::new(Box::new(Player), Arc::new(ManualClock::new(WallTime(0))))
}

#[tokio::test(start_paused = true)]
async fn a_wait_goes_on_over_a_cut_link_until_the_eileen_there_starts_again() {
    let (tools, mut home) = Home::new();
    let first = Run::new(1);
    let started = async {
        let mut agents = Vec::new();
        for task in ["take 30", "work"] {
            let start = json!({"machine": "two", "route": "claude", "name": "a", "task": task});
            agents.push(call(&tools, "mesh_start", start).await.unwrap()["agent"].clone());
        }
        agents
    };
    let agents = home.linked(&first, false, started).await;
    let wait = async |agents: &[Value]| {
        let asked = Instant::now();
        let args = json!({"agents": agents, "within_s": 300});
        (call(&tools, "mesh_wait", args).await.unwrap(), asked.elapsed())
    };
    let waits = async { (wait(&agents).await, wait(&agents[1..]).await) };
    let links = async {
        for _ in 0..2 {
            sleep(SECOND * 10).await;
            home.linked(&first, false, sleep(SECOND * 30)).await;
        }
        sleep(SECOND * 10).await;
        home.linked(&Run::new(2), false, sleep(SECOND * 30)).await;
    };
    let (((ready, after), (lost, later)), ()) = tokio::join!(waits, links);
    assert_eq!((after, ids(&ready, "ready")), (SECOND * 30, vec![agents[0].clone()]));
    assert_eq!((&ready["ready"][0]["said"], &ready["lost"]), (&json!("took 30"), &json!([])));
    assert_eq!((later, ids(&lost, "lost")), (SECOND * 60, vec![agents[1].clone()]));
}

#[tokio::test(start_paused = true)]
async fn nothing_is_carried_out_again_by_an_eileen_that_started_since() {
    let (tools, mut home) = Home::new();
    let mut over = async |run: &Run, mute, tool: &str, args: &Value| {
        home.linked(run, mute, call(&tools, tool, args.clone())).await
    };
    let start = json!({"machine": "two", "route": "claude", "name": "player", "task": "work"});
    let first = Run::new(1);
    let lost = over(&first, true, "mesh_start", &start).await.unwrap_err();
    assert!(lost.contains("may have started the agent"), "{lost}");
    assert_eq!(first.agents(), 1);
    let second = Run::new(2);
    let words = over(&second, false, "mesh_start", &start).await.unwrap_err();
    assert!(words.contains("started again since it was asked this"), "{words}");
    assert!(words.contains("that agent has ended. Call again to start one"), "{words}");
    assert_eq!(second.agents(), 0);
    let started = over(&second, false, "mesh_start", &start).await.unwrap();
    assert_eq!(second.agents(), 1, "it is told so once");

    let agent = &started["agent"];
    let calls = [
        ("mesh_tell", json!({"agent": agent, "text": "two"})),
        ("mesh_interrupt", json!({"agent": agent})),
        ("mesh_stop", json!({"agent": agent})),
    ];
    for (tool, args) in &calls {
        over(&second, true, tool, args).await.unwrap_err();
    }
    let third = Run::new(3);
    for (tool, args) in &calls {
        let words = over(&third, false, tool, args).await.unwrap_err();
        assert!(words.contains("started again since it was asked this"), "{tool}: {words}");
        assert!(words.contains("mesh_start starts a new one"), "{tool}: {words}");
        let words = over(&third, false, tool, args).await.unwrap_err();
        assert!(!words.contains("may have"), "{tool}: {words}");
    }
}
