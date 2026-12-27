//! What agents on another computer want a permission for, answered by the person at home. Both
//! computers are whole nodes, and the network between them is the bad one of [`super::jobs`].
//! Whatever gets lost on the way, each request ends once, the agent hears what the person said, and
//! in the end nothing is open at home. A failure names its seed.

use std::collections::BTreeMap;
use std::future::pending;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEnd, AgentEvent, AgentState, PermitAnswer, PermitBy, PermitEnd, RouteOffer, StartAgent,
    Want, WantCovers, WantNeed, WantText,
};
use eileen_mesh::agents::{ENDED, NOT_OPEN};
use eileen_mesh::backend::{Carried, Carry as _, MeshBackend as _, MeshError};
use eileen_mesh::host::{Host, Running, Session, SessionStarter, Told};
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::Node;
use eileen_stdx::clock::ManualClock;
use tokio::time::{Instant, sleep, timeout, timeout_at};

use super::jobs::{Dials, SECOND, insist, journal, node, two};
use super::sim::Draw;

const AGENTS: u128 = 3;

/// By agent and request, whether it was allowed.
type Said = BTreeMap<(AgentId, u64), bool>;

fn text(text: String) -> Untrusted<String> {
    Untrusted::new(text)
}

/// Plays agents that want one thing after the other, and wait for each for a while.
struct Asker {
    heard: Arc<Mutex<Said>>,
    seed: u64,
}

impl SessionStarter for Asker {
    fn offers(&self) -> Vec<RouteOffer> {
        vec![RouteOffer { route: Route::CLAUDE, version: None }]
    }

    fn run(&self, start: StartAgent, mut session: Session) -> Running {
        let heard = Arc::clone(&self.heard);
        let agent = start.agent;
        // Each agent has another task, and so does something else.
        let mut draw = Draw(self.seed * 100 + u64::try_from(start.task.len()).unwrap());
        Box::pin(async move {
            session.report(AgentEvent::Started { model: None, folder: None });
            for call in 0..4 + draw.below(6) {
                sleep(Duration::from_millis(draw.below(20_000))).await;
                let waits_s = 5 + u32::try_from(draw.below(90)).unwrap();
                let shows = WantText {
                    what: text("command".to_owned()),
                    text: text(format!("make {call}")),
                };
                let want = Want {
                    tool: text("Bash".to_owned()),
                    folder: text("/work".to_owned()),
                    shows: vec![shows],
                    needs: vec![WantNeed::Yes],
                    covers: WantCovers::ThisCall,
                    why: Vec::new(),
                    waits_s,
                };
                let request = session.want(want).unwrap();
                let until = Instant::now() + waits_s * SECOND;
                let told = match timeout_at(until, session.next()).await {
                    Ok(told) => told,
                    Err(_) if session.give_up(request, PermitEnd::Expired) => continue,
                    // It was answered just now.
                    Err(_) => session.next().await,
                };
                let Some(Told::Permit { request: number, allowed, by, words }) = told else {
                    panic!("{told:?}")
                };
                assert_eq!((number, by), (request, PermitBy::Person));
                assert_eq!(words, Some(format!("about make {call}")));
                let first = heard.lock().unwrap().insert((agent, request), allowed.is_some());
                assert_eq!(first, None, "it hears of each once");
            }
            AgentEnd::Exited
        })
    }
}

/// Answers whatever is open, for as long as it is polled, and writes down what was taken.
async fn answers(node: &Node, mut draw: Draw, taken: &Mutex<Said>, open: &Mutex<usize>) {
    let permits = node.permits(false).unwrap();
    let mut events = node.events();
    loop {
        let all = permits.open();
        *open.lock().unwrap() = all.len();
        for request in all {
            sleep(Duration::from_millis(draw.below(15_000))).await;
            let allow = draw.below(3) > 0;
            let answer = if allow { PermitAnswer::AllowOnce } else { PermitAnswer::Deny };
            let words = Some(format!("about {}", request.want.shows[0].text.get()));
            loop {
                let given = permits.settle(&request, answer, PermitBy::Person, words.clone()).await;
                match given {
                    Ok(_) => {
                        let key = (request.agent, request.number);
                        assert_eq!(taken.lock().unwrap().insert(key, allow), None, "asked again");
                        break;
                    }
                    // Its time was over there, or the agent has ended.
                    Err(MeshError::Refused(refusal)) => {
                        assert!([NOT_OPEN, ENDED].contains(&refusal.code.as_str()), "{refusal:?}");
                        break;
                    }
                    Err(error) => assert!(error.may_pass(), "{error}"),
                }
                sleep(SECOND).await;
            }
        }
        // Also when nothing changes, to look whether what is open is right.
        drop(timeout(10 * SECOND, events.recv()).await);
    }
}

/// How each want of an agent ended there: once each, or this panics.
fn ends(host: &Host, agent: AgentId) -> BTreeMap<(AgentId, u64), PermitEnd> {
    let (mut wants, mut ends) = (Vec::new(), BTreeMap::new());
    for entry in journal(host, agent) {
        if let AgentEvent::Permitted { request, how } = entry.event {
            assert_eq!(ends.insert((agent, request), how), None, "it ended twice");
        } else if matches!(entry.event, AgentEvent::Wants(_)) {
            wants.push((agent, entry.seq));
        }
    }
    assert!(ends.keys().eq(wants.iter()), "each ended: {wants:?} {ends:?}");
    ends
}

/// Runs one agent until it has ended.
async fn runs(home: &Carried<Node>, machine: &MachineId, number: u128) {
    let agent = AgentId::from_parts(1, number);
    let start = StartAgent {
        agent,
        route: Route::CLAUDE,
        label: "fixer".to_owned(),
        folder: "~/work".to_owned(),
        model: None,
        task: "x".repeat(usize::try_from(number).unwrap()),
    };
    insist(|| home.start(machine, start.clone())).await;
    while insist(|| home.wait(machine, agent, 60 * SECOND)).await.state != AgentState::Ended {}
}

#[tokio::test(start_paused = true)]
async fn what_the_person_says_reaches_the_agent_once_over_a_bad_network() {
    let (mut allowed, mut denied, mut expired) = (0, 0, 0);
    for seed in 0..30 {
        let mut draw = Draw(seed);
        let (one, two, bad, listener) = two(&mut draw);
        let machine = two.machine().clone();
        let dials = || Box::new(Dials(Arc::clone(&bad)));
        let heard = Arc::new(Mutex::new(Said::new()));
        let host = |heard| {
            let clock = Arc::new(ManualClock::new(WallTime(5)));
            Host::new(Box::new(Asker { heard, seed }), clock)
        };
        let there = host(Arc::clone(&heard));
        let (home, serves) = node(one, host(Arc::default()), dials(), Draw(draw.next()));
        let (_, works) = node(two, there.clone(), dials(), Draw(draw.next()));
        let (taken, open) = (Mutex::new(Said::new()), Mutex::new(0));
        let answers = answers(&home, Draw(draw.next()), &taken, &open);
        let home = Carried(home.clone());
        let person = async {
            while home.machines().await.unwrap()[0].id.is_none() {
                sleep(SECOND).await;
            }
            let all = async {
                tokio::join!(
                    runs(&home, &machine, 1),
                    runs(&home, &machine, 2),
                    runs(&home, &machine, 3),
                )
            };
            let all = timeout(24 * 3600 * SECOND, all).await;
            assert!(all.is_ok(), "seed {seed}: the work never ended");
            bad.lock().unwrap().mend();
            sleep(200 * SECOND).await;
        };
        tokio::select! {
            () = person => {}
            () = answers => {}
            ((), ()) = async {
                tokio::join!(serves.run(Some(listener), pending()), works.run(None, pending()))
            } => panic!("a node ended"),
        }
        assert_eq!(*open.lock().unwrap(), 0, "seed {seed}: something stays open at home");
        let mut said = Said::new();
        for number in 1..=AGENTS {
            for (key, how) in ends(&there, AgentId::from_parts(1, number)) {
                match how {
                    PermitEnd::Allowed => {
                        said.insert(key, true);
                        allowed += 1;
                    }
                    PermitEnd::Denied => {
                        said.insert(key, false);
                        denied += 1;
                    }
                    PermitEnd::Expired => expired += 1,
                    PermitEnd::Withdrawn | PermitEnd::Other => panic!("seed {seed}: {how:?}"),
                }
            }
        }
        assert_eq!(*taken.lock().unwrap(), said, "seed {seed}: what the person knows");
        assert_eq!(*heard.lock().unwrap(), said, "seed {seed}: what the agents know");
    }
    let enough = allowed > 100 && denied > 40 && expired > 100;
    assert!(enough, "{allowed} allowed, {denied} denied, {expired} too late");
}
