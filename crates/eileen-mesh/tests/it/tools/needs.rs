//! Agents on another computer that need the person's permission, as the person's Claude hears of
//! them. Both computers are whole nodes, and the person answers at home.

mod drawn;

use std::future::pending;
use std::slice::from_ref;

use eileen_contracts::ids::MonoTime;
use eileen_contracts::mesh::{PermitAnswer, PermitBy};
use eileen_mesh::serve::{Node, Permits};
use eileen_stdx::clock::Clock;

use super::super::jobs::{Dials, node, two};
use super::super::sim::Draw;
use super::*;

/// The computer the person sits at. The other one is called `two`, and plays agents.
struct Home {
    node: Arc<Carried<Node>>,
    tools: MeshTools,
    permits: Permits,
}

impl Home {
    async fn start(&self, task: &str) -> Value {
        let args = json!({"machine": "two", "name": "player", "task": task});
        call(&self.tools, "mesh_start", args).await.unwrap()["agent"].clone()
    }

    /// Starts an agent whose name and folder take all the room there is.
    async fn start_long(&self, task: &str) -> Value {
        let [name, folder] = ["n".repeat(1_000), format!("/{}", "f".repeat(1_000))];
        let args = json!({"machine": "two", "name": name, "folder": folder, "task": task});
        call(&self.tools, "mesh_start", args).await.unwrap()["agent"].clone()
    }

    async fn tell(&self, agent: &Value, text: &str) {
        call(&self.tools, "mesh_tell", json!({"agent": agent, "text": text})).await.unwrap();
    }

    /// Waits for 45 seconds at most, and gives how many it took too.
    async fn wait(&self, agents: &[Value]) -> (Value, u64) {
        let asked = Instant::now();
        let args = json!({"agents": agents});
        (call(&self.tools, "mesh_wait", args).await.unwrap(), asked.elapsed().as_secs())
    }

    /// The person allows so many of the requests that are open.
    async fn allow(&self, many: usize) {
        for request in self.permits.open().into_iter().take(many) {
            let answer = PermitAnswer::AllowOnce;
            self.permits.settle(&request, answer, PermitBy::Person, None).await.unwrap();
        }
    }

    /// The person allows all of it at once, for as long as this is polled.
    async fn allows(&self) -> ! {
        loop {
            sleep(Duration::from_millis(100)).await;
            self.allow(usize::MAX).await;
        }
    }
}

/// A clock that runs with the time of the test.
struct Runs(Instant);

impl Clock for Runs {
    fn mono(&self) -> MonoTime {
        MonoTime(u64::try_from(self.0.elapsed().as_nanos()).unwrap())
    }

    fn wall(&self) -> WallTime {
        WallTime(i64::try_from(self.0.elapsed().as_micros()).unwrap())
    }
}

/// Does `work` at home while both computers are connected.
async fn at_home<T>(work: impl AsyncFnOnce(&Home) -> T) -> T {
    beside(&mut Draw(1), Player, false, work).await
}

/// Does `work` at home while the other computer runs `agents`. Every connection between the two
/// `fails` sooner or later, or none.
async fn beside<T>(
    draw: &mut Draw,
    agents: impl SessionStarter + 'static,
    fails: bool,
    work: impl AsyncFnOnce(&Home) -> T,
) -> T {
    let (one, other, network, listener) = two(draw);
    if !fails {
        network.lock().unwrap().mend();
    }
    let dials = || Box::new(Dials(Arc::clone(&network)));
    let clock = Arc::new(Runs(Instant::now()));
    let clock = || Arc::<Runs>::clone(&clock);
    let hosts = [Host::new(Box::new(Player), clock()), Host::new(Box::new(agents), clock())];
    let [own, others] = hosts;
    let (home, serves) = node(one, own, dials(), Draw(draw.next()));
    let (_, works) = node(other, others, dials(), Draw(draw.next()));
    let (mut events, permits) = (home.events(), home.permits(false).unwrap());
    let node = Arc::new(Carried(home));
    let backend = Arc::<Carried<Node>>::clone(&node);
    let tools = MeshTools::new(backend, clock(), Arc::new(SeqIds::new(STAMP)));
    let work = async {
        while events.recv().await.unwrap().what != Happened::Up {}
        work(&Home { node, tools, permits }).await
    };
    tokio::select! {
        given = work => given,
        ((), ()) = async {
            tokio::join!(serves.run(Some(listener), pending()), works.run(None, pending()))
        } => panic!("a node ended"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_wait_ends_once_when_an_agent_needs_the_persons_permission() {
    Box::pin(at_home(async |home| {
        let agent = home.start("want 20 600 make all").await;
        let (waited, took) = home.wait(from_ref(&agent)).await;
        assert_eq!((took, ids(&waited, "needs_permission")), (22, vec![agent.clone()]));
        assert_eq!([&waited["ready"], &waited["working"]], [&json!([]); 2]);
        let need = &waited["needs_permission"][0];
        assert_eq!(need["agent"]["state"], "needs_permission");
        let wants = json!({
            "entry": 3, "tool": "Bash", "on": "make all", "why": "It builds.",
            "waits_another_s": 598,
        });
        assert_eq!(need["wants"], wants);
        // The entry it names has the whole of it.
        let args = json!({"agent": agent, "after": 2, "limit": 1});
        let read = call(&home.tools, "mesh_read", args).await.unwrap();
        assert_eq!(read["entries"][0]["event"]["shows"][0]["text"], "make all");
        let recap = call(&home.tools, "mesh_recap", json!({"agent": agent})).await.unwrap();
        assert_eq!((&recap["wants"], &recap["question"]), (&wants, &json!(null)));

        // Its caller knows that now, and still sees that the agent waits.
        let (waited, took) = home.wait(from_ref(&agent)).await;
        assert_eq!((took, ids(&waited, "working")), (45, vec![agent.clone()]));
        assert_eq!(waited["working"][0]["state"], "needs_permission");
        let later = async {
            sleep(SECOND * 5).await;
            home.allow(1).await;
        };
        let ((waited, took), ()) = tokio::join!(home.wait(from_ref(&agent)), later);
        assert_eq!((took, ids(&waited, "ready")), (5, vec![agent.clone()]));
        let recap = &waited["ready"][0];
        assert_eq!((&recap["said"], &recap["wants"]), (&json!("did make all"), &json!(null)));

        // What it needs after that is new.
        home.tell(&agent, "want 0 600 make more").await;
        let (waited, _) = home.wait(from_ref(&agent)).await;
        assert_eq!(waited["needs_permission"][0]["wants"]["on"], "make more");
    }))
    .await;
}

#[tokio::test(start_paused = true)]
async fn what_is_answered_at_once_ends_no_wait() {
    Box::pin(at_home(async |home| {
        let agents = [home.start("want 5 600 make all").await, home.start("take 25").await];
        let waits = async { (home.wait(&agents).await, home.wait(&agents[1..]).await) };
        let (first, second) = tokio::select! {
            waited = waits => waited,
            never = home.allows() => match never {},
        };
        // The first has done it by then, and that its turn is over is told two seconds late at most.
        for ((waited, took), after, agent) in [(first, 7, &agents[0]), (second, 17, &agents[1])] {
            assert_eq!((took, ids(&waited, "ready")), (after, vec![agent.clone()]));
            assert_eq!(waited["needs_permission"], json!([]));
        }
    }))
    .await;
}

#[tokio::test(start_paused = true)]
async fn of_two_things_that_an_agent_wants_at_once_each_is_told_in_its_turn() {
    Box::pin(at_home(async |home| {
        let agent = home.start("both build test").await;
        for (command, open) in [("build", 2), ("test", 1)] {
            let (waited, took) = home.wait(from_ref(&agent)).await;
            assert_eq!((took, ids(&waited, "needs_permission")), (2, vec![agent.clone()]));
            assert_eq!(waited["needs_permission"][0]["wants"]["on"], command);
            assert_eq!(home.permits.open().len(), open, "the person sees them all at once");
            home.allow(1).await;
        }
        let (waited, _) = home.wait(from_ref(&agent)).await;
        assert_eq!(waited["ready"][0]["said"], "did build test");
    }))
    .await;
}

#[tokio::test(start_paused = true)]
async fn of_two_waits_side_by_side_each_tells_its_caller() {
    Box::pin(at_home(async |home| {
        let agents = [home.start("want 20 600 make all").await];
        let ((one, took), (two, as_long)) = tokio::join!(home.wait(&agents), home.wait(&agents));
        assert_eq!([took, as_long], [22, 22]);
        assert_eq!([ids(&one, "needs_permission"), ids(&two, "needs_permission")], [&agents; 2]);
    }))
    .await;
}

#[tokio::test(start_paused = true)]
async fn what_the_person_is_asked_for_comes_before_long_reports() {
    Box::pin(at_home(async |home| {
        // This network carries ten thousand characters in a second, and all of these are not read in
        // time.
        let (command, report) = ("make everything ".repeat(50), "tell everything ".repeat(500));
        let mut agents = Vec::new();
        for number in 0..16 {
            let wants = format!("want 0 600 {command}");
            agents.push(home.start_long(if number % 2 == 0 { &wants } else { &report }).await);
        }
        sleep(SECOND).await;
        let (waited, _) = home.wait(&agents).await;
        let every_other =
            |first: usize| agents.iter().skip(first).step_by(2).cloned().collect::<Vec<_>>();
        assert_eq!(ids(&waited, "needs_permission"), every_other(0));
        assert_eq!(ids(&waited, "ready"), every_other(1));
        for need in waited["needs_permission"].as_array().unwrap() {
            let on = need["wants"]["on"].as_str().unwrap();
            assert!(on.starts_with("make everything") && on.len() > 100, "{need}");
        }
    }))
    .await;
}

#[tokio::test(start_paused = true)]
async fn what_sixteen_agents_want_fits_one_answer() {
    Box::pin(at_home(async |home| {
        let wants = format!("want 0 600 {}", "make everything ".repeat(25));
        let mut agents = Vec::new();
        for _ in 0..16 {
            agents.push(home.start_long(&wants).await);
        }
        sleep(SECOND).await;
        // Each call checks that the answer keeps to its room.
        let (waited, _) = home.wait(&agents).await;
        assert_eq!(ids(&waited, "needs_permission"), agents);
        for need in waited["needs_permission"].as_array().unwrap() {
            assert!(need["wants"]["on"].as_str().unwrap().len() > 100, "{need}");
        }
        let alone = home.start_long(&wants).await;
        let (waited, _) = home.wait(from_ref(&alone)).await;
        let on = &waited["needs_permission"][0]["wants"]["on"];
        assert_eq!(on, "make everything ".repeat(25).trim_end(), "one alone has more room");
    }))
    .await;
}
