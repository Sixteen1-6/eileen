//! A person gives agents on another computer work, over the bad network of [`super::sim`], where
//! every connection fails sooner or later. Each order is carried out once, in its order, and home
//! hears of every entry once. A failure names its seed.

use std::collections::BTreeMap;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, AgentInputId, Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEnd, AgentEntry, AgentEvent, AgentPage, AgentState, AnswerAgent, QuestionPart, ReadAgent,
    RouteOffer, StartAgent, TellAgent, name,
};
use eileen_mesh::agents::SERVES;
use eileen_mesh::backend::{
    Carried, Carry, Happened, Machine, MeshBackend, MeshEvent, Pending, Question,
};
use eileen_mesh::conn::{Accepted, End, accept, dial};
use eileen_mesh::host::{Host, Running, Session, SessionStarter, Told};
use eileen_mesh::node::{About, Body, MachineId};
use eileen_mesh::redial::Redial;
use eileen_mesh::remote::Remote;
use eileen_mesh::roster::Roster;
use eileen_mesh::serve::talk;
use eileen_stdx::clock::ManualClock;
use serde_json::Value;
use tokio::sync::broadcast::{self, Receiver, Sender, error::TryRecvError};
use tokio::time::{sleep, timeout};

use super::sim::{Draw, Fault, Net, about, net, paired};

const SECOND: Duration = Duration::from_secs(1);
const AGENTS: u128 = 3;

/// What each session was told, in order.
type Log = Arc<Mutex<BTreeMap<AgentId, Vec<String>>>>;

/// Plays agents that write down what they are told, and work on each message for a while.
struct Player {
    log: Log,
    seed: u64,
}

impl SessionStarter for Player {
    fn offers(&self) -> Vec<RouteOffer> {
        vec![RouteOffer { route: Route::CLAUDE, version: None }]
    }

    fn run(&self, start: StartAgent, mut session: Session) -> Running {
        let log = Arc::clone(&self.log);
        let agent = start.agent;
        let mut draw = Draw(self.seed);
        Box::pin(async move {
            let write = |words: String| log.lock().unwrap().entry(agent).or_default().push(words);
            session.report(AgentEvent::Started { model: None });
            let mut words = start.task;
            loop {
                write(words.clone());
                if words == "ask" {
                    let text = Untrusted::new("which?".to_owned());
                    let parts = vec![QuestionPart { text, choices: Vec::new() }];
                    session.ask(parts).unwrap();
                } else {
                    for number in 0..draw.below(6) {
                        sleep(Duration::from_millis(draw.below(3000))).await;
                        let text = Untrusted::new(format!("{words} {number}"));
                        session.report(AgentEvent::Said { text });
                    }
                    let summary = Untrusted::new(words);
                    session.report(AgentEvent::TurnEnded { failed: false, summary });
                }
                words = match session.next().await {
                    Some(Told::Message(_, words)) => words,
                    Some(Told::Answer(_, answers)) => answers.concat(),
                    Some(Told::Interrupt) => panic!("nobody interrupts"),
                    None => return AgentEnd::Exited,
                };
            }
        })
    }
}

/// The person's side: one other computer.
struct Home {
    machine: MachineId,
    remote: Remote,
    events: Sender<MeshEvent>,
}

impl Carry for Home {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn carry<'a>(&'a self, machine: &'a MachineId, name: &'a str, with: Body) -> Pending<'a, Body> {
        assert_eq!(*machine, self.machine);
        Box::pin(self.remote.carry(name, with))
    }

    fn events(&self) -> Receiver<MeshEvent> {
        self.events.subscribe()
    }
}

/// Asks until there is an answer, as whoever hears that none came may do.
async fn insist<'a, T>(ask: impl Fn() -> Pending<'a, T>) -> T {
    loop {
        match ask().await {
            Ok(answer) => return answer,
            Err(error) => assert!(error.may_pass(), "{error}"),
        }
        sleep(SECOND).await;
    }
}

/// Gives one agent work from its start to its end, and what it must have been told.
async fn job(home: &Carried<Home>, number: u128, mut draw: Draw) -> Vec<String> {
    let (machine, agent) = (&home.0.machine, AgentId::from_parts(1, number));
    let start = StartAgent {
        agent,
        route: Route::CLAUDE,
        label: "fixer".to_owned(),
        folder: "~/work".to_owned(),
        model: None,
        task: "begin".to_owned(),
    };
    insist(|| home.start(machine, start.clone())).await;
    let mut told = vec![start.task.clone()];
    for turn in 0..4 + draw.below(8) {
        sleep(Duration::from_millis(draw.below(20_000))).await;
        let asks = draw.below(4) == 0;
        let tell = TellAgent {
            agent,
            input: AgentInputId::from_parts(1, number * 1000 + u128::from(turn)),
            text: if asks { "ask".to_owned() } else { format!("turn {turn}") },
        };
        insist(|| home.tell(machine, tell.clone())).await;
        told.push(tell.text);
        if asks {
            let answer = format!("answer {turn}");
            let question = asked(home, agent).await.number;
            let answers = vec![answer.clone()];
            let answers = AnswerAgent { agent, question, answers };
            insist(|| home.answer(machine, answers.clone())).await;
            told.push(answer);
        }
    }
    insist(|| home.wait(machine, agent, 60 * SECOND)).await;
    insist(|| home.stop(machine, agent)).await;
    told
}

/// Waits until the agent asks something.
async fn asked(home: &Carried<Home>, agent: AgentId) -> Question {
    let machine = &home.0.machine;
    loop {
        let seen = insist(|| home.wait(machine, agent, 60 * SECOND)).await;
        if seen.state == AgentState::Waiting
            && let Some(question) = insist(|| home.question(machine, agent)).await
        {
            return question;
        }
    }
}

/// One connection from its first byte to its end, whichever computer dials. Gives what the dialer
/// saw.
async fn connection(
    net: Net,
    (home, node): (&Roster, &Roster),
    (remote, host): (&Remote, &Host),
    draw: &mut Draw,
) -> End {
    let home_dials = draw.below(2) == 0;
    let (near, far) = if home_dials { (home, node) } else { (node, home) };
    let about = || About { serves: SERVES, ..about() };
    let (fresh_near, fresh_far) = (draw.fresh(), draw.fresh());
    let dials = async {
        let peer = far.keys().public();
        match dial(net.near, near, peer, about(), fresh_near).await {
            Ok(mut conn) if home_dials => talk(&mut conn, None, Some(remote)).await,
            Ok(mut conn) => talk(&mut conn, Some(host), None).await,
            Err(end) => end,
        }
    };
    let listens = async {
        match accept(net.far, far, about(), || None, fresh_far).await {
            Ok(Accepted::Linked(mut conn)) if home_dials => talk(&mut conn, Some(host), None).await,
            Ok(Accepted::Linked(mut conn)) => talk(&mut conn, None, Some(remote)).await,
            Ok(Accepted::Meeting(_)) => panic!("it asked to link"),
            Err(end) => end,
        }
    };
    let mut ends = pin!(async { tokio::join!(dials, listens).0 });
    tokio::select! {
        end = &mut ends => end,
        () = net.run => ends.await,
    }
}

/// Everything the host has of an agent.
fn journal(host: &Host, agent: AgentId) -> Vec<AgentEntry> {
    let read = ReadAgent { agent, after: 0, limit: 256 };
    let read = serde_json::to_value(read).unwrap().as_object().unwrap().clone();
    let page = Value::Object(host.ask(name::READ, read).unwrap());
    let page: AgentPage = serde_json::from_value(page).unwrap();
    assert_eq!(page.entries.len() as u64, page.agent.last, "one page holds them all");
    page.entries
}

/// Adds what home was told since the last time.
fn listen(events: &mut Receiver<MeshEvent>, heard: &mut BTreeMap<AgentId, Vec<AgentEntry>>) {
    loop {
        match events.try_recv().map(|event| event.what) {
            Ok(Happened::News(news)) => heard.entry(news.agent).or_default().push(news.entry),
            Ok(what) => panic!("nothing is lost: {what:?}"),
            Err(TryRecvError::Empty) => return,
            Err(error) => panic!("{error}"),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn every_order_is_carried_out_once_and_every_entry_heard_once_over_a_bad_network() {
    let mut connections = 0;
    for seed in 0..50 {
        let mut draw = Draw(seed);
        let (one, two) = paired();
        let (events, mut hears) = broadcast::channel(4096);
        let machine = two.machine().clone();
        let remote = Remote::new(machine.clone(), events.clone());
        let home = Carried(Home { machine, remote: remote.clone(), events });
        let log = Log::default();
        let player = Player { log: Arc::clone(&log), seed };
        let host = Host::new(Box::new(player), Arc::new(ManualClock::new(WallTime(5))));

        let jobs: [_; AGENTS as usize] = [Draw(draw.next()), Draw(draw.next()), Draw(draw.next())];
        let [first, second, third] = jobs;
        let jobs = async {
            tokio::join!(job(&home, 1, first), job(&home, 2, second), job(&home, 3, third))
        };
        let network = async {
            let mut redial = Redial::default();
            loop {
                connections += 1;
                let fault = [Fault::Cut, Fault::Silence, Fault::Damage]
                    [usize::try_from(draw.below(3)).unwrap()];
                let net = net(&mut draw, fault, 4000);
                let end = connection(net, (&one, &two), (&remote, &host), &mut draw).await;
                redial.up();
                sleep(redial.after(end, draw.byte())).await;
                if draw.below(6) == 0 {
                    // Sometimes the computer is away for longer than anybody waits for it.
                    sleep(Duration::from_millis(draw.below(150_000))).await;
                }
            }
        };
        let told = tokio::select! {
            told = timeout(24 * 3600 * SECOND, jobs) => told,
            never = network => never,
        };
        let (a, b, c) = told.unwrap_or_else(|_| panic!("seed {seed}: the work never ended"));
        let told: BTreeMap<_, _> =
            (1..).map(|n| AgentId::from_parts(1, n)).zip([a, b, c]).collect();
        assert_eq!(*log.lock().unwrap(), told, "seed {seed}: each once and in order");

        // One good connection, and home has everything.
        let net = net(&mut draw, Fault::None, 1);
        let mut heard = BTreeMap::new();
        let did: BTreeMap<_, _> = told.keys().map(|id| (*id, journal(&host, *id))).collect();
        let catches_up = async {
            while listen_until(&mut hears, &mut heard, &did) {
                sleep(SECOND).await;
            }
        };
        tokio::select! {
            caught_up = timeout(60 * SECOND, catches_up) => {
                assert!(caught_up.is_ok(), "seed {seed}: something was never told");
            }
            end = connection(net, (&one, &two), (&remote, &host), &mut draw) => {
                panic!("seed {seed}: {end}")
            }
        }
        assert_eq!(heard, did, "seed {seed}: what home heard is what was done");
    }
    assert!(connections > 300, "the connections do fail: {connections}");
}

/// Hears what there is, and says whether more is to come.
fn listen_until(
    hears: &mut Receiver<MeshEvent>,
    heard: &mut BTreeMap<AgentId, Vec<AgentEntry>>,
    did: &BTreeMap<AgentId, Vec<AgentEntry>>,
) -> bool {
    listen(hears, heard);
    let count = |all: &BTreeMap<_, Vec<_>>| all.values().map(Vec::len).sum::<usize>();
    count(heard) < count(did)
}
