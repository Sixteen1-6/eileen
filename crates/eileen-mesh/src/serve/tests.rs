//! Whole nodes over a network in memory, while time is paused.

mod world;

use std::io;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_contracts::mesh::{AgentEnd, AgentEvent, AgentNews, name};
use eileen_rt::task::spawn;
use tokio::io::{AsyncReadExt as _, DuplexStream};
use tokio::sync::broadcast::{Receiver, error::TryRecvError};
use tokio::time::{Instant, sleep, timeout};

use self::world::{
    Computer, HOME, Line, Wires, connected, copy, id, key, paired, parts, reached_at, roster,
};
use super::*;
use crate::backend::{Carry as _, Happened, Machine, MeshError, MeshEvent, Reach};
use crate::conn::{CLOSE_DEADLINE, Conn, DOUBT_AFTER, OPEN_DEADLINE, SIGN_EVERY, dial};
use crate::host::HOST_CLOSE_DEADLINE;
use crate::host::tests::{ended, one, page, settle, start, tell};
use crate::link::Fresh;
use crate::node::{About, Body, MachineId, RunId};
use crate::remote::AWAY_DEADLINE;
use crate::roster::{Roster, RosterError};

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

/// The agents of the other computer, as a request that is answered over the connection.
async fn list(asks: &Computer, machine: &MachineId) -> Result<Body, MeshError> {
    asks.node.carry(machine, name::LIST, Body::new()).await
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_joined_dials_its_home_and_takes_its_orders() {
    let wires = Wires::default();
    let (home, node) = paired();
    let began = Instant::now();
    let node = Computer::start(parts(node, &wires, 2), None);
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let mut events = home.node.events();
    assert_eq!(home.other().await.reach, Reach::Away { since: None, why: None });
    home.is_up().await;
    node.is_up().await;
    assert!(began.elapsed() < SECOND, "{:?}", began.elapsed());

    let up = Reach::Up { since: WallTime(5), release: "0.1.0".to_owned() };
    let machine = Machine { id: Some(id(2)), label: "worker".to_owned(), reach: up.clone() };
    assert_eq!(home.node.machines().await, Ok(vec![machine]));
    let machine = Machine { id: Some(id(1)), label: "desk".to_owned(), reach: up };
    assert_eq!(node.node.machines().await, Ok(vec![machine]));

    home.node.carry(&id(2), name::START, start(1, "work")).await.unwrap();
    settle().await;
    let [up, first, second] = &*told(&mut events) else { panic!("something else was told") };
    let news = |what: &Happened| match what {
        Happened::News(AgentNews { entry, .. }) => entry.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(*up, Happened::Up);
    assert_eq!([news(first), news(second)], *page(&node.host, 1).entries);

    // The other way round nothing is asked.
    let Err(MeshError::Refused(refusal)) = list(&node, &id(1)).await else { panic!("it was") };
    assert_eq!(refusal.code, NOT_ALLOWED);
    assert_eq!(list(&home, &id(3)).await, Err(MeshError::NoMachine));

    // Each knows the other from now on.
    for (computer, other) in [(&home, 2), (&node, 1)] {
        assert_eq!(computer.disk.last().paired()[0].machine(), Some(&id(other)));
    }
}

#[tokio::test(start_paused = true)]
async fn a_computer_is_there_again_soon_after_the_network() {
    let wires = Wires::default();
    let (home, _node) = connected(&wires).await;
    for outage in [1, 7, 13, 20, 61, 300] {
        // What was open never returns: the network comes back with another address.
        wires.all(HOME, Line::Held);
        wires.dark(HOME, true);
        sleep(outage * SECOND).await;
        wires.dark(HOME, false);
        let back = Instant::now();
        while list(&home, &id(2)).await.is_err() {
            sleep(Duration::from_millis(1)).await;
        }
        let took = back.elapsed();
        assert!(took < DOUBT_AFTER.max(10 * SECOND), "after {outage} s it took {took:?}");
        sleep(100 * SECOND).await;
    }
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
    list(&home, &id(2)).await.unwrap();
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
    list(&home, &id(2)).await.unwrap();
    assert!(matches!(node.other().await.reach, Reach::Up { .. }));
}

/// A connection that the computer of `roster` opens, without a node of its own.
async fn dialled(wires: &Wires, roster: &Roster, seed: u8) -> Conn<DuplexStream> {
    let stream = wires.open(HOME, [10, 0, 0, seed].into()).await.unwrap();
    let about = About {
        machine: roster.machine().clone(),
        run: RunId::from_random([seed; 16]),
        release: "0.1.0".to_owned(),
        can: std::collections::BTreeMap::new(),
        serves: crate::agents::SERVES,
        expects: None,
    };
    dial(stream, roster, key(1), about, Fresh::new([seed; 33])).await.unwrap()
}

#[tokio::test(start_paused = true)]
async fn the_newest_connection_of_a_computer_ends_the_one_before() {
    let wires = Wires::default();
    let (home, node) = paired();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let mut events = home.node.events();
    let mut first = dialled(&wires, &node, 11).await;
    home.is_up().await;
    let mut second = dialled(&wires, &node, 12).await;
    let ends = async { while first.next().await.is_ok() {} };
    assert!(timeout(SECOND, ends).await.is_ok(), "the first one was cut");
    // It is told over the newer one, and only once that there is one.
    let hears = async { while second.next().await.is_ok() {} };
    assert!(timeout(SECOND, hears).await.is_err(), "the second one stays");
    assert_eq!(told(&mut events), [Happened::Up]);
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
    list(&home, &id(2)).await.unwrap();
    assert_eq!(wires.opened(HOME), 2, "home had let go of the first one, and the second stays");
}
