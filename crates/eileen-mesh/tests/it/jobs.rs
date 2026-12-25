//! A person gives agents on another computer work. Both computers are whole nodes, and the network
//! between them is the bad one of [`super::sim`], where every connection fails sooner or later. Each
//! order is carried out once, in its order, and home hears of every entry once. A failure names its
//! seed.

use std::collections::BTreeMap;
use std::future::pending;
use std::io;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, AgentInputId, Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEnd, AgentEntry, AgentEvent, AgentPage, AgentState, AnswerAgent, QuestionPart, ReadAgent,
    RouteOffer, StartAgent, TellAgent, name,
};
use eileen_mesh::agents::NO_AGENT;
use eileen_mesh::backend::{
    Carried, Carry as _, Happened, MeshBackend, MeshError, MeshEvent, Pending, Question,
};
use eileen_mesh::conn::End;
use eileen_mesh::host::{Host, Running, Session, SessionStarter, Told};
use eileen_mesh::node::MachineId;
use eileen_mesh::roster::Roster;
use eileen_mesh::serve::{Later, Listener, Network, Node, Parts, Service, Way, Wire};
use eileen_rt::task::spawn;
use eileen_stdx::clock::ManualClock;
use serde_json::Value;
use tokio::sync::broadcast::{Receiver, error::TryRecvError};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

use super::sim::{Draw, Fault, net, roster};

pub(super) const SECOND: Duration = Duration::from_secs(1);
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
            session.report(AgentEvent::Started { model: None, folder: None });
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
                    Some(told @ (Told::Permit { .. } | Told::Interrupt | Told::Mode(_))) => {
                        panic!("{told:?}")
                    }
                    None => return AgentEnd::Exited,
                };
            }
        })
    }
}

/// The network, as the computer that dials sees it.
pub(super) struct Bad {
    draw: Draw,
    home: mpsc::Sender<Wire>,
    /// Until then nobody is reached.
    away: Instant,
    /// Whether every connection fails.
    fails: bool,
    connections: Vec<JoinHandle<()>>,
}

impl Bad {
    /// From now on whoever dials gets through, and the connection stays.
    pub(super) fn mend(&mut self) {
        (self.fails, self.away) = (false, Instant::now());
    }

    /// Takes the computer away, or brings it back.
    pub(super) fn reach(&mut self, there: bool) {
        self.away = Instant::now() + if there { Duration::ZERO } else { 24 * 3600 * SECOND };
        if !there {
            self.cut();
        }
    }

    fn cut(&self) {
        self.connections.iter().for_each(JoinHandle::abort);
    }

    /// Opens the next connection, if there is a network.
    fn open(&mut self) -> Option<Wire> {
        if self.fails && Instant::now() >= self.away && self.draw.below(6) == 0 {
            // Sometimes the computer is away for longer than anybody waits for it.
            self.away = Instant::now() + Duration::from_millis(self.draw.below(150_000));
        }
        if Instant::now() < self.away {
            return None;
        }
        let faults = [Fault::Cut, Fault::Silence, Fault::Damage];
        let fault = faults[usize::try_from(self.draw.below(3)).unwrap()];
        let fault = if self.fails { fault } else { Fault::None };
        let net = net(&mut self.draw, fault, 4000);
        self.connections.push(spawn("test.net", net.run));
        self.home.try_send(Box::new(net.far)).unwrap();
        Some(Box::new(net.near))
    }
}

impl Network for Dials {
    fn ways<'a>(&'a self, _: &'a str) -> Later<'a, Vec<Way>> {
        let bad = Arc::clone(&self.0);
        let way: Way = Box::pin(async move { bad.lock().unwrap().open().ok_or(End::Unreachable) });
        Box::pin(async { vec![way] })
    }
}

pub(super) struct Dials(pub(super) Arc<Mutex<Bad>>);

pub(super) struct Listens(pub(super) mpsc::Receiver<Wire>);

impl Listener for Listens {
    fn accept(&mut self) -> Later<'_, io::Result<(Wire, IpAddr)>> {
        Box::pin(async {
            match self.0.recv().await {
                Some(wire) => Ok((wire, [10, 0, 0, 2].into())),
                None => pending().await,
            }
        })
    }
}

pub(super) fn node(
    roster: Roster,
    host: Host,
    network: Box<dyn Network>,
    mut draw: Draw,
) -> (Node, Service) {
    let random = Mutex::new(Draw(draw.next()));
    Node::new(Parts {
        roster,
        keep: Box::new(|_| Ok(())),
        host,
        release: "0.1.0".to_owned(),
        random: Box::new(move |bytes| {
            bytes.fill_with(|| random.lock().unwrap().byte());
            Ok(())
        }),
        clock: Arc::new(ManualClock::new(WallTime(5))),
        network,
    })
    .unwrap()
}

type Home = Carried<Node>;

/// Asks until there is an answer, as whoever hears that none came may do.
pub(super) async fn insist<'a, T>(ask: impl Fn() -> Pending<'a, T>) -> T {
    loop {
        match ask().await {
            Ok(answer) => return answer,
            Err(error) => assert!(error.may_pass(), "{error}"),
        }
        sleep(SECOND).await;
    }
}

/// Gives one agent work from its start to its end, and what it must have been told.
async fn job(home: &Home, machine: &MachineId, number: u128, mut draw: Draw) -> Vec<String> {
    let agent = AgentId::from_parts(1, number);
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
            let question = asked(home, machine, agent).await.number;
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
async fn asked(home: &Home, machine: &MachineId, agent: AgentId) -> Question {
    loop {
        let seen = insist(|| home.wait(machine, agent, 60 * SECOND)).await;
        if seen.state == AgentState::Waiting
            && let Some(question) = insist(|| home.question(machine, agent)).await
        {
            return question;
        }
    }
}

/// Everything the host has of an agent.
pub(super) fn journal(host: &Host, agent: AgentId) -> Vec<AgentEntry> {
    let read = ReadAgent { agent, after: 0, limit: 256 };
    let read = serde_json::to_value(read).unwrap().as_object().unwrap().clone();
    let page = Value::Object(host.ask(name::READ, read).unwrap());
    let page: AgentPage = serde_json::from_value(page).unwrap();
    assert_eq!(page.entries.len() as u64, page.agent.last, "one page holds them all");
    page.entries
}

/// Adds what home was told since the last time.
fn listen(inbox: &mut Receiver<MeshEvent>, heard: &mut BTreeMap<AgentId, Vec<AgentEntry>>) {
    loop {
        match inbox.try_recv().map(|event| event.what) {
            Ok(Happened::News(news)) => heard.entry(news.agent).or_default().push(news.entry),
            Ok(Happened::Up | Happened::Away) => {}
            Ok(what) => panic!("nothing is lost: {what:?}"),
            Err(TryRecvError::Empty) => return,
            Err(error) => panic!("{error}"),
        }
    }
}

fn player(log: &Log, seed: u64) -> Host {
    let player = Player { log: Arc::clone(log), seed };
    Host::new(Box::new(player), Arc::new(ManualClock::new(WallTime(5))))
}

/// Two paired computers, of which the second dials the first, and the network between them.
pub(super) fn two(draw: &mut Draw) -> (Roster, Roster, Arc<Mutex<Bad>>, Box<dyn Listener>) {
    let (mut one, mut two) = (roster(1), roster(2));
    one.pair(two.keys().public(), "two", None).unwrap();
    two.pair(one.keys().public(), "one", Some("home:1")).unwrap();
    let (home, dialled) = mpsc::channel(16);
    let (draw, away) = (Draw(draw.next()), Instant::now());
    let bad = Bad { draw, home, away, fails: true, connections: Vec::new() };
    (one, two, Arc::new(Mutex::new(bad)), Box::new(Listens(dialled)))
}

#[tokio::test(start_paused = true)]
async fn every_order_is_carried_out_once_and_every_entry_heard_once_over_a_bad_network() {
    let mut connections = 0;
    for seed in 0..50 {
        let mut draw = Draw(seed);
        let (one, two, bad, listener) = two(&mut draw);
        let machine = two.machine().clone();
        let dials = || Box::new(Dials(Arc::clone(&bad)));
        let log = Log::default();
        let host = player(&log, seed);
        let (home, serves) = node(one, player(&Log::default(), 0), dials(), Draw(draw.next()));
        let (_, works) = node(two, host.clone(), dials(), Draw(draw.next()));
        let mut inbox = home.events();
        let home = Carried(home);
        let both = async {
            tokio::join!(serves.run(Some(listener), pending()), works.run(None, pending()));
        };
        let jobs: [_; AGENTS as usize] = [Draw(draw.next()), Draw(draw.next()), Draw(draw.next())];
        let [first, second, third] = jobs;
        let person = async {
            // It has no name for the other computer until that one greeted once.
            while home.machines().await.unwrap()[0].id.is_none() {
                sleep(SECOND).await;
            }
            let told = async {
                tokio::join!(
                    job(&home, &machine, 1, first),
                    job(&home, &machine, 2, second),
                    job(&home, &machine, 3, third),
                )
            };
            let told = timeout(24 * 3600 * SECOND, told).await;
            let (a, b, c) = told.unwrap_or_else(|_| panic!("seed {seed}: the work never ended"));
            let told: BTreeMap<_, _> =
                (1..).map(|n| AgentId::from_parts(1, n)).zip([a, b, c]).collect();
            assert_eq!(*log.lock().unwrap(), told, "seed {seed}: each once and in order");

            // Once the network is good, home has everything.
            bad.lock().unwrap().mend();
            let did: BTreeMap<_, _> = told.keys().map(|id| (*id, journal(&host, *id))).collect();
            let count = |all: &BTreeMap<_, Vec<_>>| all.values().map(Vec::len).sum::<usize>();
            let mut heard = BTreeMap::new();
            let catches_up = async {
                while count(&heard) < count(&did) {
                    sleep(SECOND).await;
                    listen(&mut inbox, &mut heard);
                }
            };
            let caught_up = timeout(200 * SECOND, catches_up).await;
            assert!(caught_up.is_ok(), "seed {seed}: something was never told");
            assert_eq!(heard, did, "seed {seed}: what home heard is what was done");
        };
        tokio::select! { () = person => {}, () = both => panic!("a node ended") }
        connections += bad.lock().unwrap().connections.len();
    }
    assert!(connections > 300, "the connections do fail: {connections}");
}

/// Gives an order until it has an answer. `None` when Eileen started anew there meanwhile.
async fn order<'a, T>(ask: impl Fn() -> Pending<'a, T>) -> Option<T> {
    loop {
        match ask().await {
            Ok(answer) => return Some(answer),
            Err(MeshError::Restarted) => return None,
            Err(MeshError::Refused(refusal)) if refusal.code == NO_AGENT => return None,
            Err(error) => assert!(error.may_pass(), "{error}"),
        }
        sleep(SECOND).await;
    }
}

/// Gives one agent work until it is gone. Gives all that it may have been told, and whether it was
/// there at all.
async fn work(
    home: &Home,
    machine: &MachineId,
    agent: AgentId,
    mut draw: Draw,
) -> (Vec<String>, bool) {
    let mut words = vec!["begin".to_owned()];
    let start = StartAgent {
        agent,
        route: Route::CLAUDE,
        label: "fixer".to_owned(),
        folder: "~/work".to_owned(),
        model: None,
        task: "begin".to_owned(),
    };
    if order(|| home.start(machine, start.clone())).await.is_none() {
        return (words, false);
    }
    for turn in 0.. {
        sleep(Duration::from_millis(draw.below(9000))).await;
        let text = format!("turn {turn}");
        words.push(text.clone());
        let input = AgentInputId::from_parts(turn, draw.next().into());
        if order(|| home.tell(machine, TellAgent { agent, input, text: text.clone() }))
            .await
            .is_none()
        {
            break;
        }
    }
    (words, true)
}

#[tokio::test(start_paused = true)]
async fn no_order_is_carried_out_twice_though_eileen_crashes_there_again_and_again() {
    let (mut never_there, mut all) = (0, 0);
    for seed in 0..50 {
        let mut draw = Draw(seed);
        let (one, two, bad, listener) = two(&mut draw);
        let machine = two.machine().clone();
        let dials = || Box::new(Dials(Arc::clone(&bad)));
        // What every run there was told.
        let log = Log::default();
        let (home, serves) = node(one, player(&Log::default(), 0), dials(), Draw(draw.next()));
        let home = Carried(home);
        let [first, second, third, mut crashes] = [(); 4].map(|()| Draw(draw.next()));
        let crashes = async {
            loop {
                let (two, host) = (Roster::read(&two.write()).unwrap(), player(&log, seed));
                let (_, works) = node(two, host, dials(), Draw(crashes.next()));
                let lasts = Duration::from_millis(crashes.below(60_000));
                assert!(timeout(lasts, works.run(None, pending())).await.is_err(), "it ended");
                // It has no time for a goodbye.
                bad.lock().unwrap().cut();
            }
        };
        let person = async {
            while home.machines().await.unwrap()[0].id.is_none() {
                sleep(SECOND).await;
            }
            let ids = [1, 2, 3].map(|number| AgentId::from_parts(1, number));
            let [one, two, three] = ids;
            let words = tokio::join!(
                work(&home, &machine, one, first),
                work(&home, &machine, two, second),
                work(&home, &machine, three, third),
            );
            for (id, (words, there)) in ids.into_iter().zip([words.0, words.1, words.2]) {
                let told = log.lock().unwrap().get(&id).cloned().unwrap_or_default();
                assert!(words.starts_with(&told), "seed {seed}: {told:?} of {words:?}");
                assert!(!there || !told.is_empty(), "seed {seed}: it never began");
                (never_there, all) = (never_there + usize::from(!there), all + 1);
            }
        };
        tokio::select! {
            () = person => {}
            () = crashes => {}
            () = serves.run(Some(listener), pending()) => panic!("a node ended"),
        }
    }
    assert!((10..all / 2).contains(&never_there), "some crashes hit a start: {never_there}");
}
