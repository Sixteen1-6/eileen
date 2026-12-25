//! Whoever connects to a node: a stranger, one of many, or a paired computer that says it is
//! another.

use std::collections::BTreeMap;
use std::io;
use std::time::Duration;

use eileen_rt::task::spawn;
use tokio::io::{AsyncReadExt as _, DuplexStream};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Instant, sleep, timeout};

use super::world::{
    self, Computer, HOME, Wires, broken, connected, id, key, paired, parts, reached_at,
};
use super::{SECOND, list, told};
use crate::backend::{Carry as _, Happened, Machine, Reach};
use crate::conn::{Conn, End, dial};
use crate::host::tests::settle;
use crate::link::{Fresh, HANDSHAKE_DEADLINE};
use crate::node::{About, RunId};
use crate::roster::Roster;
use crate::serve::{MAX_STRANGERS, Parts, Tcp};

/// A connection that the computer of `roster` opens, without a node of its own.
pub(super) async fn dialled(wires: &Wires, roster: &Roster, seed: u8) -> Conn<DuplexStream> {
    let stream = wires.open(HOME, [10, 0, 0, seed].into()).await.unwrap();
    let about = About {
        machine: roster.machine().clone(),
        run: RunId::from_random([seed; 16]),
        release: "0.1.0".to_owned(),
        can: BTreeMap::new(),
        serves: crate::agents::SERVES,
        expects: None,
    };
    dial(stream, roster, key(1), about, Fresh::new([seed; 33])).await.unwrap()
}

/// How the connection ends, whatever is heard on it before.
async fn end(conn: &mut Conn<DuplexStream>) -> End {
    loop {
        if let Err(end) = conn.next().await {
            return end;
        }
    }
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
    // Not a goodbye, after which a computer that knows of no other one dials ever more slowly.
    assert_eq!(timeout(SECOND, end(&mut first)).await, Ok(End::Cut));
    // It is told over the newer one, and only once that there is one.
    let hears = async { while second.next().await.is_ok() {} };
    assert!(timeout(SECOND, hears).await.is_err(), "the second one stays");
    assert_eq!(told(&mut events), [Happened::Up]);
}

/// Whether a paired computer at 10.0.0.2 is there within a second while somebody at the address
/// `stranger` opens so many connections `a_second`. What is sent takes 50 ms.
async fn arrives_beside(stranger: [u8; 4], a_second: u32) -> bool {
    let wires = Wires::default();
    let (home, node) = paired();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    wires.delay(HOME, Duration::from_millis(50));
    let floods = wires.clone();
    let connects = spawn("test.stranger", async move {
        let mut held = Vec::new();
        loop {
            held.push(floods.open(HOME, stranger.into()).await);
            sleep(SECOND / a_second).await;
        }
    });
    sleep(SECOND).await;
    let _node = Computer::start(parts(node, &wires, 2), None);
    let arrives = timeout(SECOND, home.is_up()).await.is_ok();
    connects.abort();
    arrives
}

#[tokio::test(start_paused = true)]
async fn a_stranger_elsewhere_keeps_no_paired_computer_out_however_fast_it_connects() {
    assert!(arrives_beside([10, 0, 0, 99], 1000).await);
}

#[tokio::test(start_paused = true)]
async fn a_stranger_at_a_paired_computers_own_address_would_have_to_be_fast() {
    assert!(arrives_beside([10, 0, 0, 2], 200).await);
}

#[tokio::test(start_paused = true)]
async fn only_so_many_strangers_wait_at_once() {
    let wires = Wires::default();
    let (_home, _node) = connected(&wires).await;
    let mut strangers = Vec::new();
    for number in 0..200 {
        strangers.push(wires.open(HOME, [10, 0, number, 99].into()).await.unwrap());
        settle().await;
    }
    let mut left = 0;
    for stranger in &mut strangers {
        left += usize::from(timeout(Duration::ZERO, stranger.read(&mut [0])).await.is_err());
    }
    assert_eq!(left, MAX_STRANGERS);
}

#[tokio::test(start_paused = true)]
async fn a_stranger_that_says_nothing_is_let_go() {
    let wires = Wires::default();
    let (_home, _node) = connected(&wires).await;
    let began = Instant::now();
    let mut stranger = wires.open(HOME, [10, 0, 0, 99].into()).await.unwrap();
    assert_eq!(stranger.read(&mut [0]).await.unwrap(), 0);
    assert_eq!(began.elapsed(), HANDSHAKE_DEADLINE);
}

#[tokio::test(start_paused = true)]
async fn a_fault_while_somebody_is_answered_ends_only_that_connection() {
    let wires = Wires::default();
    let (mut home, node) = paired();
    home.pair(key(3), "other", None).unwrap();
    let (door, listener) = wires.listen(HOME);
    let home = Computer::start(parts(home, &wires, 1), Some(listener));
    let _node = Computer::start(parts(node, &wires, 2), None);
    home.is_up().await;
    let mut events = home.node.events();
    let mut waits = wires.open(HOME, [10, 0, 0, 98].into()).await.unwrap();
    settle().await;
    door.send(Ok((broken(), [10, 0, 0, 99].into()))).await.unwrap();
    settle().await;
    assert_eq!(told(&mut events), [], "a computer that was there was left");
    list(&home, 2).await.unwrap();
    let heard = timeout(Duration::ZERO, waits.read(&mut [0])).await;
    assert!(heard.is_err(), "whoever was being answered was let go: {heard:?}");
    // Whoever comes next is answered too.
    let mut other = world::roster(3);
    other.pair(key(1), "desk", Some(HOME)).unwrap();
    let _here = dialled(&wires, &other, 13).await;
    settle().await;
    assert_eq!(told(&mut events), [Happened::Up]);
}

#[tokio::test(start_paused = true)]
async fn an_accept_that_fails_pauses_unless_only_one_connection_was_lost() {
    use io::ErrorKind::{ConnectionAborted, InvalidInput, Other};
    for (error, pause) in [
        (ConnectionAborted.into(), Duration::ZERO),
        (InvalidInput.into(), Duration::ZERO),
        // A listener that is broken. That is of the same kind, and has the system's code.
        (io::Error::from_raw_os_error(22), SECOND),
        (Other.into(), SECOND),
    ] {
        let wires = Wires::default();
        let (home, node) = paired();
        let (door, listener) = wires.listen(HOME);
        let home = Computer::start(parts(home, &wires, 1), Some(listener));
        let named = format!("{error:?}");
        door.send(Err(error)).await.unwrap();
        let began = Instant::now();
        let _here = dialled(&wires, &node, 11).await;
        home.is_up().await;
        let took = began.elapsed();
        assert!((pause..pause + SECOND / 10).contains(&took), "{named}: {took:?}");
    }
}

#[tokio::test]
async fn connections_that_are_reset_before_they_are_taken_hold_up_nobody() {
    // Over IPv6, where macOS gives no address for one of them. Not every computer has it.
    let Ok(listener) = TcpListener::bind("[::1]:0").await else { return };
    let place = listener.local_addr().unwrap().to_string();
    for _ in 0..20 {
        TcpStream::connect(&place).await.unwrap().set_zero_linger().unwrap();
    }
    let wires = Wires::default();
    let over_tcp = |(parts, disk)| (Parts { network: Box::new(Tcp::default()), ..parts }, disk);
    let (home, node) = paired();
    let home = Computer::start(over_tcp(parts(home, &wires, 1)), Some(Box::new(listener)));
    let mut events = home.node.events();
    let node = parts(reached_at(&node, &[&place]), &wires, 2);
    let _node = Computer::start(over_tcp(node), None);
    let heard = timeout(10 * SECOND, events.recv()).await.expect("it is there soon");
    assert_eq!(heard.unwrap().what, Happened::Up);
}

#[tokio::test(start_paused = true)]
async fn whoever_comes_once_this_computer_has_closed_is_told_goodbye() {
    let wires = Wires::default();
    let (mut one, two) = paired();
    // The second one gives it orders too, so it is told how the agents ended, and goodbye.
    one.pair(key(2), "worker", Some("worker:1")).unwrap();
    let one = Computer::start(parts(one, &wires, 1), Some(wires.listen(HOME).1));
    let mut first = dialled(&wires, &two, 11).await;
    one.host.close().await;
    assert_eq!(end(&mut first).await, End::Closed);
    drop(first);
    settle().await;
    let mut second = dialled(&wires, &two, 12).await;
    assert_eq!(end(&mut second).await, End::Closed);
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_takes_anothers_id_is_let_go() {
    let wires = Wires::default();
    let (mut home, node) = paired();
    // It says that it is computer 2, with the key of computer 3.
    let mut other = Roster::new([2; 16], [3; 32]).unwrap();
    home.pair(key(3), "copy", None).unwrap();
    other.pair(key(1), "desk", Some(HOME)).unwrap();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let _node = Computer::start(parts(node, &wires, 2), None);
    home.is_up().await;
    let mut other = dialled(&wires, &other, 13).await;
    assert_eq!(other.next().await, Err(End::Closed));
    let [worker, copy] = &*home.node.machines().await.unwrap() else { panic!("two are paired") };
    assert_eq!(worker.id, Some(id(2)));
    assert!(matches!(worker.reach, Reach::Up { .. }), "{worker:?}");
    let reach = Reach::Away { since: None, why: None };
    assert_eq!(*copy, Machine { id: None, label: "copy".to_owned(), reach });
}
