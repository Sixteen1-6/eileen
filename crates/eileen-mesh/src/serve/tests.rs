//! Whole nodes over a network in memory, while time is paused.

mod leaving;
mod log;
mod strangers;
mod world;

use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::mesh::{AgentNews, name};
use tokio::sync::broadcast::{Receiver, error::TryRecvError};
use tokio::time::{Instant, sleep, timeout};

use self::world::{
    Computer, HOME, Line, Wires, connected, copy, id, key, paired, parts, reached_at,
};
use super::*;
use crate::backend::{Carry as _, Happened, Machine, MeshError, MeshEvent, Reach};
use crate::conn::{DOUBT_AFTER, End};
use crate::host::tests::{page, settle, start};
use crate::node::Body;
use crate::remote::AWAY_DEADLINE;

const SECOND: Duration = Duration::from_secs(1);

/// What was told since the last time.
fn told(events: &mut Receiver<MeshEvent>) -> Vec<Happened> {
    let mut told = Vec::new();
    loop {
        match events.try_recv() {
            Ok(MeshEvent { what, .. }) => told.push(what),
            Err(TryRecvError::Empty | TryRecvError::Closed) => return told,
            Err(TryRecvError::Lagged(_)) => panic!("too much was told"),
        }
    }
}

/// Whether the connection was lost or came back.
fn flickered(events: &mut Receiver<MeshEvent>) -> bool {
    told(events).iter().any(|what| matches!(what, Happened::Up | Happened::Away))
}

/// The agents of the computer `seed`, as a request that is answered over the connection.
async fn list(asks: &Computer, seed: u8) -> Result<Body, MeshError> {
    asks.node.carry(&id(seed), name::LIST, Body::new()).await
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_joined_dials_its_home_and_takes_its_orders() {
    let wires = Wires::default();
    let (home, node) = paired();
    let began = Instant::now();
    let node = Computer::start(parts(node, &wires, 2), None);
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let mut events = home.node.events();
    assert_eq!(home.other(), Reach::Away { since: None, why: None });
    home.is_up().await;
    node.is_up().await;
    assert!(began.elapsed() < SECOND, "{:?}", began.elapsed());

    let release = Untrusted::new("0.1.0".to_owned());
    let up = Reach::Up { since: WallTime(5), release };
    let machine = Machine { id: Some(id(2)), label: "worker".to_owned(), reach: up.clone() };
    assert_eq!(home.node.machines().await, Ok(vec![machine]));
    // Nothing can be asked of a home, so it is not among them.
    assert_eq!(node.node.machines().await, Ok(vec![]));
    let [(desk, reach)] = &*node.node.paired() else { panic!("one is paired") };
    assert_eq!((desk.label(), desk.machine(), reach), ("desk", Some(&id(1)), &up));

    home.node.carry(&id(2), name::START, start(1, "work")).await.unwrap();
    settle().await;
    let [up, first, second] = &*told(&mut events) else { panic!("something else was told") };
    let news = |what: &Happened| match what {
        Happened::News(AgentNews { entry, .. }) => entry.clone(),
        Happened::Up | Happened::Away | Happened::Lost { .. } | Happened::Gone { .. } => {
            panic!("{what:?}")
        }
    };
    assert_eq!(*up, Happened::Up);
    assert_eq!([news(first), news(second)], *page(&node.host, 1).entries);

    // The other way round nothing is asked.
    let Err(MeshError::Refused(refusal)) = list(&node, 1).await else { panic!("it was") };
    assert_eq!(refusal.code, NOT_ALLOWED);
    assert_eq!(list(&home, 3).await, Err(MeshError::NoMachine));

    // Each knows the other from now on.
    for (computer, other) in [(&home, 2), (&node, 1)] {
        assert_eq!(computer.disk.last().paired()[0].machine(), Some(&id(other)));
    }
}

/// Takes the network away for so long. What was open never returns: it is another address then.
async fn gone_for(wires: &Wires, outage: Duration) {
    wires.all(HOME, Line::Held);
    wires.dark(HOME, true);
    sleep(outage).await;
    wires.dark(HOME, false);
}

/// How long it takes until the home can ask the other computer something.
async fn back(home: &Computer) -> Duration {
    let began = Instant::now();
    while list(home, 2).await.is_err() {
        sleep(Duration::from_millis(1)).await;
    }
    began.elapsed()
}

#[tokio::test(start_paused = true)]
async fn a_computer_is_there_again_soon_after_the_network() {
    let wires = Wires::default();
    let (home, _node) = connected(&wires).await;
    for outage in (0..20).chain([61, 300]) {
        gone_for(&wires, outage * SECOND).await;
        let took = back(&home).await;
        assert!(took < 10 * SECOND, "after {outage} s it took {took:?}");
        // Until another moment between two signs.
        sleep(outage * SECOND / 3 + 100 * SECOND).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_computer_is_there_again_soon_after_the_network_went_once_more() {
    for delay in [10, 50, 100].map(Duration::from_millis) {
        // It is gone for so many seconds, and once more when so much of the next dial was sent.
        for (outage, sent) in [(60, 0), (60, 1), (60, 3), (60, 5), (20, 1), (3, 1), (3, 5)] {
            let wires = Wires::default();
            let (home, _node) = connected(&wires).await;
            wires.delay(HOME, delay);
            wires.all(HOME, Line::Cut);
            sleep(100 * SECOND).await;
            gone_for(&wires, outage * SECOND).await;
            let before = wires.opened(HOME);
            while wires.opened(HOME) == before {
                sleep(Duration::from_millis(1)).await;
            }
            sleep(sent * delay).await;
            gone_for(&wires, SECOND).await;
            let took = back(&home).await;
            assert!(took < 10 * SECOND, "{outage} s, {sent} times {delay:?}: it took {took:?}");
        }
    }
}

/// Asks the other computer something in the very moment that whoever hears the events is woken.
struct AsksAtOnce {
    node: Node,
    answers: Mutex<Vec<Poll<Result<Body, MeshError>>>>,
}

impl Wake for AsksAtOnce {
    fn wake(self: Arc<Self>) {
        let (worker, mut context) = (id(2), Context::from_waker(Waker::noop()));
        let answer = self.node.carry(&worker, name::LIST, Body::new()).as_mut().poll(&mut context);
        self.answers.lock().unwrap().push(answer);
    }
}

#[tokio::test(start_paused = true)]
async fn whoever_hears_that_a_computer_is_there_can_ask_it_something_at_once() {
    let wires = Wires::default();
    let (home, _node) = connected(&wires).await;
    wires.all(HOME, Line::Cut);
    wires.dark(HOME, true);
    // Until nobody waits for it any more.
    sleep(AWAY_DEADLINE + SECOND).await;
    let mut events = home.node.events();
    let asks = Arc::new(AsksAtOnce { node: home.node.clone(), answers: Mutex::default() });
    let waker = Waker::from(Arc::clone(&asks));
    let mut hears = pin!(events.recv());
    assert!(hears.as_mut().poll(&mut Context::from_waker(&waker)).is_pending());
    wires.dark(HOME, false);
    home.is_up().await;
    assert_eq!(*asks.answers.lock().unwrap(), [Poll::Pending], "it is on its way");
    assert_eq!(hears.await.unwrap().what, Happened::Up);
}

/// A network on which looking for a computer fails once, as a fault in this program does.
struct Faulty {
    network: Box<dyn Network>,
    fails: Arc<AtomicBool>,
}

impl Network for Faulty {
    fn ways<'a>(&'a self, place: &'a str) -> Later<'a, Vec<Way>> {
        assert!(!self.fails.swap(false, Ordering::Relaxed), "a fault in this program");
        self.network.ways(place)
    }
}

#[tokio::test(start_paused = true)]
async fn a_fault_in_this_program_costs_a_connection_and_no_computer() {
    let wires = Wires::default();
    let (home, node) = paired();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let (node, disk) = parts(node, &wires, 2);
    let fails = Arc::new(AtomicBool::new(false));
    let network = Box::new(Faulty { network: node.network, fails: Arc::clone(&fails) });
    let node = Computer::start((Parts { network, ..node }, disk), None);
    node.is_up().await;
    // Once nothing is heard any more the home is dialled anew.
    fails.store(true, Ordering::Relaxed);
    wires.all(HOME, Line::Held);
    while fails.load(Ordering::Relaxed) {
        sleep(SECOND / 100).await;
    }
    settle().await;
    let shown = node.other();
    assert!(matches!(shown, Reach::Away { since: Some(_), why: Some(_) }), "{shown:?}");
    assert!(timeout(10 * SECOND, node.is_up()).await.is_ok(), "nobody dials any more");
    list(&home, 2).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_died_is_replaced_and_nobody_notices() {
    let wires = Wires::default();
    let (home, node) = connected(&wires).await;
    let (mut home_hears, mut node_hears) = (home.node.events(), node.node.events());
    sleep(100 * SECOND).await;
    assert_eq!(wires.opened(HOME), 1, "one that is only quiet stays");

    wires.all(HOME, Line::Held);
    let asked = Instant::now();
    list(&home, 2).await.unwrap();
    assert!(asked.elapsed() <= DOUBT_AFTER + SECOND, "{:?}", asked.elapsed());
    assert_eq!(wires.opened(HOME), 2);
    // The old one ends for good.
    sleep(100 * SECOND).await;
    assert!(!flickered(&mut home_hears) && !flickered(&mut node_hears));
    assert_eq!(wires.opened(HOME), 2);
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_was_only_slow_is_kept() {
    let wires = Wires::default();
    let (home, node) = connected(&wires).await;
    wires.all(HOME, Line::Held);
    wires.dark(HOME, true);
    sleep(DOUBT_AFTER + 2 * SECOND).await;
    wires.all(HOME, Line::Open);
    sleep(2 * SECOND).await;
    wires.dark(HOME, false);
    sleep(100 * SECOND).await;
    assert_eq!(wires.opened(HOME), 1);
    list(&home, 2).await.unwrap();
    assert!(matches!(node.other(), Reach::Up { .. }));
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_returns_while_the_next_one_greets_does_not_cost_both() {
    let wires = Wires::default();
    let (home, _node) = connected(&wires).await;
    // On the next one the node greets after 880 ms, and is greeted after 1100. It looks after 1000.
    wires.delay(HOME, Duration::from_millis(220));
    wires.all(HOME, Line::Held);
    while wires.opened(HOME) == 1 {
        sleep(Duration::from_millis(1)).await;
    }
    sleep(Duration::from_millis(950)).await;
    wires.all(HOME, Line::Open);
    sleep(100 * SECOND).await;
    list(&home, 2).await.unwrap();
    assert_eq!(wires.opened(HOME), 2, "home had let go of the first one, and the second stays");
}

#[tokio::test(start_paused = true)]
async fn a_stranger_where_the_home_once_was_holds_up_nobody() {
    let wires = Wires::default();
    let (home, node) = paired();
    // It takes connections and says nothing.
    let _stranger = wires.listen("old:1");
    let node = reached_at(&node, &["old:1", "nobody:1", HOME]);
    let began = Instant::now();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let _node = Computer::start(parts(node, &wires, 2), None);
    home.is_up().await;
    assert!(began.elapsed() < SECOND, "{:?}", began.elapsed());
}

#[tokio::test(start_paused = true)]
async fn the_first_place_that_works_is_taken_and_no_later_one_is_tried() {
    for places in [&["lan:1", HOME][..], &["lan:1+home:1"]] {
        let wires = Wires::default();
        let (home, node) = paired();
        let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
        wires.also("lan:1", HOME);
        wires.delay("lan:1", Duration::from_millis(10));
        let _node = Computer::start(parts(reached_at(&node, places), &wires, 2), None);
        home.is_up().await;
        sleep(SECOND).await;
        assert_eq!(["lan:1", HOME].map(|place| wires.opened(place)), [1, 0], "{places:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_name_with_many_addresses_is_tried_at_each_side_by_side() {
    let wires = Wires::default();
    let (home, node) = paired();
    let old: Vec<_> = (0..7).map(|number| format!("old:{number}")).collect();
    for place in &old {
        wires.dark(place, true);
    }
    let name = format!("{}+{HOME}", old.join("+"));
    let began = Instant::now();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let _node = Computer::start(parts(reached_at(&node, &[&name]), &wires, 2), None);
    home.is_up().await;
    assert!(began.elapsed() < SECOND, "{:?}", began.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_home_that_is_reached_in_two_ways_at_once_is_greeted_on_one() {
    let wires = Wires::default();
    let (home, node) = paired();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let mut events = home.node.events();
    for place in ["lan:1", HOME] {
        wires.also(place, HOME);
        wires.delay(place, Duration::from_millis(200));
    }
    let node = reached_at(&node, &["lan:1", HOME]);
    let _node = Computer::start(parts(node, &wires, 2), None);
    sleep(100 * SECOND).await;
    assert_eq!(told(&mut events), [Happened::Up]);
    assert_eq!(["lan:1", HOME].map(|place| wires.opened(place)), [1, 1], "each was tried once");
}

#[tokio::test(start_paused = true)]
async fn what_somebody_answered_is_shown_before_that_nobody_was_there() {
    let wires = Wires::default();
    let (_, node) = paired();
    // The home has forgotten this computer.
    let home = parts(world::roster(1), &wires, 1);
    let _home = Computer::start(home, Some(wires.listen(HOME).1));
    let node = reached_at(&node, &["nobody:1", HOME, "nobody:2"]);
    let node = Computer::start(parts(node, &wires, 2), None);
    sleep(SECOND).await;
    for _ in 0..100 {
        let why = Some(End::TurnedAway.to_string());
        assert_eq!(node.other(), Reach::Away { since: None, why });
        sleep(SECOND).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_held_for_a_while_is_replaced_at_once_each_time_it_is_cut() {
    let wires = Wires::default();
    let (home, _node) = connected(&wires).await;
    for cut in 1..=10 {
        sleep(100 * SECOND).await;
        wires.all(HOME, Line::Cut);
        let began = Instant::now();
        list(&home, 2).await.unwrap();
        assert!(began.elapsed() < SECOND, "cut {cut} took {:?}", began.elapsed());
        assert_eq!(wires.opened(HOME), 1 + cut);
    }
}

#[tokio::test(start_paused = true)]
async fn a_home_that_refuses_is_dialled_ever_more_slowly() {
    let wires = Wires::default();
    let (_, node) = paired();
    // The home has forgotten this computer.
    let home = parts(world::roster(1), &wires, 1);
    let _home = Computer::start(home, Some(wires.listen(HOME).1));
    let _node = Computer::start(parts(node, &wires, 2), None);
    sleep(100 * SECOND).await;
    let dials = wires.opened(HOME);
    assert!((5..12).contains(&dials), "{dials} in 100 s");
}

#[tokio::test(start_paused = true)]
async fn two_copies_of_a_computer_do_not_fight_over_the_connection() {
    let wires = Wires::default();
    let (home, node) = connected(&wires).await;
    let _copy = Computer::start(parts(copy(&node.disk.last()), &wires, 3), None);
    sleep(100 * SECOND).await;
    let opened = wires.opened(HOME);
    assert!((10..100).contains(&opened), "each takes it from the other: {opened}");
    list(&home, 2).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn two_computers_that_dial_each_other_agree_on_one_connection() {
    let wires = Wires::default();
    let (mut one, two) = paired();
    // Each says that the other is its home.
    one.pair(key(2), "worker", Some("worker:1")).unwrap();
    let listen = |place| Some(wires.listen(place).1);
    let (at_home, at_worker) = (listen(HOME), listen("worker:1"));
    for place in [HOME, "worker:1"] {
        wires.delay(place, Duration::from_millis(100));
    }
    let _one = Computer::start(parts(one, &wires, 1), at_home);
    let _two = Computer::start(parts(two, &wires, 2), at_worker);
    sleep(60 * SECOND).await;
    let opened = || wires.opened(HOME) + wires.opened("worker:1");
    let before = opened();
    assert!(before < 20, "{before}");
    sleep(600 * SECOND).await;
    assert_eq!(opened(), before, "it stays");
}

#[tokio::test(start_paused = true)]
async fn what_another_computer_says_of_itself_is_shown_on_one_line() {
    let wires = Wires::default();
    let (home, node) = paired();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let (node, disk) = parts(node, &wires, 2);
    let release = "0.2\u{1b}[2J\r\nowned".to_owned();
    let _node = Computer::start((Parts { release, ..node }, disk), None);
    home.is_up().await;
    let Reach::Up { release, .. } = home.other() else { panic!("it is up") };
    assert_eq!(release.get(), "0.2[2J owned");
}
