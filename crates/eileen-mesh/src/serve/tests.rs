//! Whole nodes over a network in memory, while time is paused.

mod leaving;
mod log;
mod modes;
mod pairing;
mod permits;
mod strangers;
mod world;

use std::future::pending;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::mesh::{AgentNews, name};
use eileen_stdx::clock::ManualClock;
use serde_json::{Value, json};
use tokio::sync::broadcast::{Receiver, error::TryRecvError};
use tokio::time::{Instant, advance, sleep, timeout};

use self::leaving::go_on;
use self::world::{
    Computer, Disk, HOME, Line, Wires, connected, copy, id, key, paired, parts, reached_at,
};
use super::*;
use crate::backend::{Carry as _, Happened, Machine, MeshError, MeshEvent, Reach};
use crate::conn::{DOUBT_AFTER, End, OPEN_DEADLINE};
use crate::host::tests::{page, settle, start};
use crate::node::Body;
use crate::remote::AWAY_DEADLINE;
use crate::roster::Roster;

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

#[tokio::test(start_paused = true)]
async fn two_computers_that_meet_wait_for_no_disk() {
    let wires = Wires::default();
    let (home, node) = paired();
    let (home, node) = (parts(home, &wires, 1), parts(node, &wires, 2));
    let disks = [&home, &node].map(|(_, disk)| disk.takes_long());
    let home = Computer::start(home, Some(wires.listen(HOME).1));
    let node = Computer::start(node, None);
    // The disks keep the time from passing by itself.
    for _ in 0..10 {
        advance(SECOND / 10).await;
        go_on().await;
    }
    for computer in [&home, &node] {
        assert!(matches!(computer.other(), Reach::Up { .. }), "{:?}", computer.other());
    }
    for disk in disks {
        disk.wait();
    }
    settle().await;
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

/// What goes wrong once when a computer is looked for.
#[derive(Clone, Copy)]
enum Flaw {
    /// It takes for ever.
    Hangs,
    /// This program has a fault.
    Panics,
}

struct Flawed {
    network: Box<dyn Network>,
    flaw: Arc<Mutex<Option<Flaw>>>,
}

impl Network for Flawed {
    fn ways<'a>(&'a self, place: &'a str) -> Later<'a, Vec<Way>> {
        let flaw = self.flaw.lock().unwrap().take();
        match flaw {
            Some(Flaw::Hangs) => Box::pin(pending()),
            Some(Flaw::Panics) => panic!("a fault in this program"),
            None => self.network.ways(place),
        }
    }
}

/// A computer on whose network something can go wrong.
fn flawed((parts, disk): (Parts, Disk)) -> ((Parts, Disk), Arc<Mutex<Option<Flaw>>>) {
    let flaw = Arc::<Mutex<_>>::default();
    let network = Box::new(Flawed { network: parts.network, flaw: Arc::clone(&flaw) });
    ((Parts { network, ..parts }, disk), flaw)
}

#[tokio::test(start_paused = true)]
async fn a_fault_in_this_program_costs_a_connection_and_no_computer() {
    let wires = Wires::default();
    let (home, node) = paired();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let (node, flaw) = flawed(parts(node, &wires, 2));
    let node = Computer::start(node, None);
    node.is_up().await;
    // Once nothing is heard any more the home is dialled anew.
    *flaw.lock().unwrap() = Some(Flaw::Panics);
    wires.all(HOME, Line::Held);
    while flaw.lock().unwrap().is_some() {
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
async fn a_computer_is_there_since_the_first_of_its_connections() {
    let wires = Wires::default();
    let (home, node) = paired();
    let clock = Arc::new(ManualClock::new(WallTime(5)));
    let wall = Arc::clone(&clock);
    let (home, disk) = parts(home, &wires, 1);
    let home = Computer::start((Parts { clock, ..home }, disk), Some(wires.listen(HOME).1));
    let _node = Computer::start(parts(node, &wires, 2), None);
    home.is_up().await;
    wall.set_wall(WallTime(6));
    // In the place of one that is in doubt, and then after one that is cut.
    for (line, since) in [(Line::Held, 5), (Line::Cut, 6)] {
        wires.all(HOME, line);
        settle().await;
        list(&home, 2).await.unwrap();
        let Reach::Up { since: shown, .. } = home.other() else { panic!("it is up") };
        assert_eq!(shown, WallTime(since), "{line:?}");
    }
    assert_eq!(wires.opened(HOME), 3);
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
async fn of_a_name_with_very_many_addresses_only_the_first_are_tried() {
    let wires = Wires::default();
    let (_, node) = paired();
    let places: Vec<_> = (0..12).map(|number| format!("old:{number}")).collect();
    // Each of them takes connections and says nothing.
    let _strangers: Vec<_> = places.iter().map(|place| wires.listen(place)).collect();
    let _node = Computer::start(parts(reached_at(&node, &[&places.join("+")]), &wires, 2), None);
    sleep(SECOND).await;
    let opened: Vec<_> = places.iter().map(|place| wires.opened(place)).collect();
    assert_eq!(opened, [1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0]);
}

#[tokio::test(start_paused = true)]
async fn a_name_that_is_not_found_in_time_is_looked_up_again() {
    let wires = Wires::default();
    let (home, node) = paired();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let (node, flaw) = flawed(parts(node, &wires, 2));
    *flaw.lock().unwrap() = Some(Flaw::Hangs);
    let _node = Computer::start(node, None);
    let began = Instant::now();
    home.is_up().await;
    assert!(began.elapsed() < OPEN_DEADLINE + SECOND, "{:?}", began.elapsed());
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
    // At several places, and at several addresses of one name.
    for places in [&["nobody:1", HOME, "nobody:2"][..], &["nobody:1+home:1+nobody:2"]] {
        let wires = Wires::default();
        let (_, node) = paired();
        // The home has forgotten this computer.
        let home = parts(world::roster(1), &wires, 1);
        let _home = Computer::start(home, Some(wires.listen(HOME).1));
        let node = Computer::start(parts(reached_at(&node, places), &wires, 2), None);
        sleep(SECOND).await;
        for _ in 0..100 {
            let why = Some(End::TurnedAway.to_string());
            assert_eq!(node.other(), Reach::Away { since: None, why }, "{places:?}");
            sleep(SECOND).await;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_computer_whose_key_is_of_a_later_kind_is_shown_and_cannot_be_asked() {
    let (mut home, _) = paired();
    home.met(key(2), &id(2)).unwrap();
    let mut file: Value = serde_json::from_slice(&home.write()).unwrap();
    file["paired"][0]["keys"] = json!([{"type": "ml-kem", "public": "a later kind"}]);
    let home = Roster::read(&serde_json::to_vec(&file).unwrap()).unwrap();
    let home = Computer::start(parts(home, &Wires::default(), 1), None);
    sleep(SECOND).await;
    let why = "this Eileen has no key for it that it can use".to_owned();
    assert_eq!(home.other(), Reach::Away { since: None, why: Some(why.clone()) });
    assert_eq!(list(&home, 2).await, Err(MeshError::Away(why)));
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
    assert_eq!(home.disk.stored.lock().unwrap().len(), 1, "its id was new only once");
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
