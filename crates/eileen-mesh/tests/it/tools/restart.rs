//! A computer whose Eileen starts again after a call whose answer was lost. The person's computer is
//! a whole node, and the test plays the other one over a real link.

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

/// The person's computer, and what the other one needs to reach it.
struct Home {
    tools: MeshTools,
    events: Receiver<MeshEvent>,
    door: mpsc::Sender<Wire>,
    key: PublicKey,
    other: Roster,
    draw: Draw,
}

impl Home {
    fn new() -> Self {
        let (one, other) = paired();
        let (door, dialled) = mpsc::channel(1);
        let key = one.keys().public();
        let (home, serves) = node(one, host(), Box::new(Tcp::default()), Draw(1));
        spawn("test.home", serves.run(Some(Box::new(Listens(dialled))), pending()));
        let (events, clock) = (home.events(), Arc::new(ManualClock::new(WallTime(0))));
        let ids = Arc::new(SeqIds::new(STAMP));
        let tools = MeshTools::new(Arc::new(Carried(home)), clock, ids);
        Self { tools, events, door, key, other, draw: Draw(2) }
    }

    /// Calls a tool while `run` is linked. It does what it is asked, and when it is `mute`, only its
    /// lists arrive.
    async fn call(
        &mut self,
        run: &Run,
        mute: bool,
        tool: &str,
        args: &Value,
    ) -> Result<Value, String> {
        let Self { tools, events, door, key, other, draw } = self;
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
        let calls = async {
            while events.recv().await.unwrap().what != Happened::Up {}
            call(tools, tool, args.clone()).await
        };
        tokio::select! { answer = calls => answer, never = serves => match never {} }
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
async fn nothing_is_carried_out_again_by_an_eileen_that_started_since() {
    let mut home = Home::new();
    let start = json!({"machine": "two", "route": "claude", "name": "player", "task": "work"});
    let first = Run::new(1);
    let lost = home.call(&first, true, "mesh_start", &start).await.unwrap_err();
    assert!(lost.contains("may have started the agent"), "{lost}");
    assert_eq!(first.agents(), 1);
    let second = Run::new(2);
    let words = home.call(&second, false, "mesh_start", &start).await.unwrap_err();
    assert!(words.contains("started again since it was asked this"), "{words}");
    assert!(words.contains("that agent has ended. Call again to start one"), "{words}");
    assert_eq!(second.agents(), 0);
    let started = home.call(&second, false, "mesh_start", &start).await.unwrap();
    assert_eq!(second.agents(), 1, "it is told so once");

    let agent = &started["agent"];
    let calls = [
        ("mesh_tell", json!({"agent": agent, "text": "two"})),
        ("mesh_interrupt", json!({"agent": agent})),
        ("mesh_stop", json!({"agent": agent})),
    ];
    for (tool, args) in &calls {
        home.call(&second, true, tool, args).await.unwrap_err();
    }
    let third = Run::new(3);
    for (tool, args) in &calls {
        let words = home.call(&third, false, tool, args).await.unwrap_err();
        assert!(words.contains("started again since it was asked this"), "{tool}: {words}");
        assert!(words.contains("mesh_start starts a new one"), "{tool}: {words}");
        let words = home.call(&third, false, tool, args).await.unwrap_err();
        assert!(!words.contains("may have"), "{tool}: {words}");
    }
}
