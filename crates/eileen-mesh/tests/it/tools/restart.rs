//! A computer whose Eileen starts again after a call whose answer was lost, over a real link.

use eileen_mesh::agents::SERVES;
use eileen_mesh::conn::{Accepted, accept, dial};
use eileen_mesh::node::{About, Heard, RunId};
use eileen_mesh::remote::Remote;
use eileen_mesh::roster::Roster;
use eileen_mesh::serve::talk;
use tokio::io::duplex;

use super::super::sim::{Draw, about, paired};
use super::*;

/// The person's side of the link.
struct Home {
    machine: Machine,
    remote: Remote,
    events: Sender<MeshEvent>,
}

impl Carry for Home {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        Box::pin(async { Ok(vec![self.machine.clone()]) })
    }

    fn carry<'a>(&'a self, _: &'a MachineId, name: &'a str, with: Body) -> Pending<'a, Body> {
        Box::pin(self.remote.carry(name, with))
    }

    fn events(&self) -> Receiver<MeshEvent> {
        self.events.subscribe()
    }
}

/// The computer's side: one run of its Eileen.
struct Node {
    run: u8,
    host: Host,
}

impl Node {
    fn new(run: u8) -> Self {
        Self { run, host: Host::new(Box::new(Player), Arc::new(ManualClock::new(WallTime(0)))) }
    }

    fn agents(&self) -> usize {
        self.host.ask(name::LIST, Body::new()).unwrap()["agents"].as_array().unwrap().len()
    }

    /// Links with it until `call` has its answer. It does what it is asked, and when it is `mute`,
    /// only its lists arrive.
    async fn linked<T>(
        &self,
        remote: &Remote,
        (home, node): &(Roster, Roster),
        mute: bool,
        call: impl Future<Output = T>,
    ) -> T {
        let (near, far) = duplex(1 << 16);
        let mut draw = Draw(self.run.into());
        let (fresh_near, fresh_far) = (draw.fresh(), draw.fresh());
        let about = |run| About { serves: SERVES, run: RunId::from_random([run; 16]), ..about() };
        // With both ends of a link in it, a future is too large for the stack.
        let dials = Box::pin(async {
            let peer = node.keys().public();
            let mut conn = dial(near, home, peer, about(0), fresh_near).await.unwrap();
            talk(&mut conn, None, Some(remote)).await
        });
        let listens = async {
            let linked = accept(far, node, about(self.run), || None, fresh_far).await.unwrap();
            let Accepted::Linked(mut conn) = linked else { panic!("it asked to link") };
            if !mute {
                return talk(&mut conn, Some(&self.host), None).await;
            }
            loop {
                let Heard::Ask { id, name, with } = conn.next().await.unwrap() else { continue };
                let answer = self.host.ask(&name, with);
                if name == name::LIST {
                    conn.answer(id, answer).unwrap();
                }
            }
        };
        // The answer ends the link, and the person's side runs until it has seen that.
        let listens = async {
            tokio::select! {
                answer = call => answer,
                end = listens => panic!("{end}"),
            }
        };
        tokio::join!(dials, listens).1
    }
}

/// The computer as the person's side has it, and the tools over that.
fn home((_, node): &(Roster, Roster)) -> (Remote, MeshTools) {
    let (events, _) = broadcast::channel(64);
    let id = node.machine().clone();
    let remote = Remote::new(id.clone(), events.clone());
    let reach = Reach::Up { since: WallTime(0), release: Untrusted::new("0.1.0".to_owned()) };
    let machine = Machine { id: Some(id), label: "Desk".to_owned(), reach };
    let home = Carried(Home { machine, remote: remote.clone(), events });
    let clock = Arc::new(ManualClock::new(WallTime(0)));
    (remote, MeshTools::new(Arc::new(home), clock, Arc::new(SeqIds::new(STAMP))))
}

#[tokio::test(start_paused = true)]
async fn a_wait_goes_on_over_a_cut_link_until_the_eileen_there_starts_again() {
    let rosters = paired();
    let (remote, tools) = home(&rosters);
    let first = Node::new(1);
    let started = first.linked(&remote, &rosters, false, async {
        let mut agents = Vec::new();
        for task in ["take 30", "work"] {
            let start = json!({"machine": "Desk", "route": "claude", "name": "a", "task": task});
            agents.push(call(&tools, "mesh_start", start).await.unwrap()["agent"].clone());
        }
        agents
    });
    let agents = started.await;
    let wait = async |agents: &[Value]| {
        let asked = Instant::now();
        let args = json!({"agents": agents, "within_s": 300});
        (call(&tools, "mesh_wait", args).await.unwrap(), asked.elapsed())
    };
    let waits = async { (wait(&agents).await, wait(&agents[1..]).await) };
    let links = async {
        for _ in 0..2 {
            sleep(SECOND * 10).await;
            first.linked(&remote, &rosters, false, sleep(SECOND * 30)).await;
        }
        sleep(SECOND * 10).await;
        Node::new(2).linked(&remote, &rosters, false, sleep(SECOND * 30)).await;
    };
    let (((ready, after), (lost, later)), ()) = tokio::join!(waits, links);
    assert_eq!((after, ids(&ready, "ready")), (SECOND * 30, vec![agents[0].clone()]));
    assert_eq!((&ready["ready"][0]["said"], &ready["lost"]), (&json!("took 30"), &json!([])));
    assert_eq!((later, ids(&lost, "lost")), (SECOND * 60, vec![agents[1].clone()]));
}

#[tokio::test(start_paused = true)]
async fn nothing_is_carried_out_again_by_an_eileen_that_started_since() {
    let rosters = paired();
    let (remote, tools) = home(&rosters);
    let over = async |node: &Node, mute, tool: &str, args: &Value| {
        node.linked(&remote, &rosters, mute, call(&tools, tool, args.clone())).await
    };

    let start = json!({"machine": "Desk", "route": "claude", "name": "player", "task": "work"});
    let first = Node::new(1);
    let lost = over(&first, true, "mesh_start", &start).await.unwrap_err();
    assert!(lost.contains("may have started the agent"), "{lost}");
    assert_eq!(first.agents(), 1);
    let second = Node::new(2);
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
    let third = Node::new(3);
    for (tool, args) in &calls {
        let words = over(&third, false, tool, args).await.unwrap_err();
        assert!(words.contains("started again since it was asked this"), "{tool}: {words}");
        assert!(words.contains("mesh_start starts a new one"), "{tool}: {words}");
        let words = over(&third, false, tool, args).await.unwrap_err();
        assert!(!words.contains("may have"), "{tool}: {words}");
    }
}
