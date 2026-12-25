//! How a node leaves the others: it closes, it forgets one, or it dies.

use std::future::pending;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, WallTime};
use eileen_contracts::mesh::{AgentEnd, AgentEvent, AgentNews, AgentState, name};
use eileen_rt::task::spawn;
use tokio::task::yield_now;
use tokio::time::{Instant, advance, sleep, timeout};

use super::world::{self, Computer, HOME, Line, Wires, connected, copy, id, key, paired, parts};
use super::{SECOND, list, told};
use crate::backend::{Carry as _, Happened, MeshError, Reach};
use crate::conn::{CLOSE_DEADLINE, End, SILENT_AFTER};
use crate::host::STOP_DEADLINE;
use crate::host::tests::{self as host, ended, page, settle, start};
use crate::node::Body;
use crate::remote::AWAY_DEADLINE;
use crate::roster::{Paired, Roster, RosterError};
use crate::serve::{NOT_ALLOWED, Node, NodeError};

fn agent(number: u128) -> AgentId {
    host::id(number)
}

/// How each agent ended, of what was told.
fn ends(told: &[Happened]) -> Vec<(AgentId, AgentEvent)> {
    let end = |what: &Happened| match what {
        Happened::News(AgentNews { agent, entry }) => {
            let over = matches!(entry.event, AgentEvent::Ended { .. });
            over.then(|| (*agent, entry.event.clone()))
        }
        Happened::Up | Happened::Away | Happened::Lost { .. } | Happened::Gone { .. } => None,
    };
    told.iter().filter_map(end).collect()
}

/// What a computer shows of one that was there until now.
fn away(why: End) -> Reach {
    Reach::Away { since: Some(WallTime(5)), why: Some(why.to_string()) }
}

#[tokio::test(start_paused = true)]
async fn nothing_is_started_twice_when_eileen_starts_anew_on_the_other_computer() {
    let wires = Wires::default();
    let (home, node) = paired();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    wires.delay(HOME, SECOND / 10);
    let first = Computer::start(parts(copy(&node), &wires, 2), None);
    home.is_up().await;
    home.node.carry(&id(2), name::START, start(1, "work")).await.unwrap();
    sleep(SECOND).await;
    let mut events = home.node.events();
    // It has the order, and its answer is on the way when it crashes.
    let crashes = async {
        while first.agents() == 1 {
            sleep(SECOND / 100).await;
        }
        first.crash(&wires);
        Computer::start(parts(node, &wires, 2), None)
    };
    let worker = id(2);
    let order = home.node.carry(&worker, name::START, start(2, "work"));
    let (answer, second) = tokio::join!(order, crashes);
    assert_eq!(answer, Err(MeshError::Restarted));
    let gone = Happened::Gone { agent: agent(1) };
    assert_eq!(told(&mut events), [Happened::Away, gone, Happened::Up]);
    // Nor when somebody asks once more, and a new one can start.
    let again = home.node.carry(&worker, name::START, start(2, "work")).await;
    assert_eq!((again, second.agents()), (Err(MeshError::Restarted), 0));
    home.node.carry(&worker, name::START, start(3, "work")).await.unwrap();
    assert_eq!(second.agents(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_order_whose_answer_was_lost_says_so_and_can_be_given_again() {
    let wires = Wires::default();
    let (home, node) = paired();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    wires.delay(HOME, SECOND / 10);
    let node = Computer::start(parts(node, &wires, 2), None);
    home.is_up().await;
    let worker = id(2);
    let order = home.node.carry(&worker, name::START, start(1, "work"));
    let loses = async {
        while node.agents() == 0 {
            sleep(SECOND / 100).await;
        }
        // Its answer is on the way.
        wires.all(HOME, Line::Held);
        wires.dark(HOME, true);
        Instant::now()
    };
    let (answer, since) = tokio::join!(order, loses);
    assert_eq!(answer, Err(MeshError::NoAnswer));
    assert!(since.elapsed() <= SILENT_AFTER + AWAY_DEADLINE, "{:?}", since.elapsed());
    wires.dark(HOME, false);
    home.is_up().await;
    // It is the same run, and knows that it did this.
    home.node.carry(&worker, name::START, start(1, "work")).await.unwrap();
    assert_eq!(node.agents(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_is_forgotten_is_left_at_once() {
    for line in [Line::Open, Line::Held] {
        let wires = Wires::default();
        let (home, node) = connected(&wires).await;
        let mut events = home.node.events();
        // What it is asked meanwhile is not answered any more.
        wires.all(HOME, Line::Held);
        let forgets = async {
            sleep(SECOND).await;
            wires.all(HOME, line);
            let began = Instant::now();
            let forgotten = home.node.forget(key(2)).await.unwrap();
            // It is over by then.
            let most = if line == Line::Open { Duration::ZERO } else { CLOSE_DEADLINE };
            assert_eq!((began.elapsed(), forgotten.label()), (most, "worker"));
        };
        let (answer, ()) = tokio::join!(list(&home, 2), forgets);
        assert_eq!(answer, Err(MeshError::NoAnswer));
        assert_eq!(told(&mut events), [Happened::Away]);
        assert_eq!(home.node.machines().await, Ok(vec![]));
        assert_eq!(home.disk.last().paired().len(), 0);
        assert_eq!(list(&home, 2).await, Err(MeshError::NoMachine));
        if line == Line::Open {
            settle().await;
            assert_eq!(node.other(), away(End::Closed));
        }
        // It may come again as often as it likes.
        sleep(100 * SECOND).await;
        assert_eq!(node.other(), away(End::TurnedAway));
        let again = home.node.forget(key(2)).await;
        assert!(matches!(again, Err(NodeError::Roster(RosterError::Unknown))), "{again:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_is_paired_in_another_role_is_left_and_taken_anew() {
    let wires = Wires::default();
    let (home, _node) = connected(&wires).await;
    let mut events = home.node.events();
    // From now on it gives the orders.
    let pairs = |roster: &mut Roster| roster.pair(key(2), "worker", Some("worker:1"));
    let ((), kept) = home.node.change(pairs).await.unwrap();
    kept.unwrap();
    assert_eq!(told(&mut events), [Happened::Away]);
    sleep(2 * SECOND).await;
    assert_eq!(told(&mut events), [Happened::Up]);
    let Err(MeshError::Refused(refusal)) = list(&home, 2).await else { panic!("it was asked") };
    assert_eq!(refusal.code, NOT_ALLOWED);
}

#[tokio::test(start_paused = true)]
async fn a_home_that_is_paired_anew_at_another_place_is_dialled_there() {
    let wires = Wires::default();
    let (_home, node) = connected(&wires).await;
    wires.also("other:1", HOME);
    let pairs = |roster: &mut Roster| roster.pair(key(1), "desk", Some("other:1"));
    node.node.change(pairs).await.unwrap().1.unwrap();
    node.is_up().await;
    assert_eq!([HOME, "other:1"].map(|place| wires.opened(place)), [1, 1]);
}

#[tokio::test(start_paused = true)]
async fn whoever_waits_for_a_computer_that_is_forgotten_hears_so_at_once() {
    // Also before the node runs, when nothing else would tell them.
    let (mut home, _) = paired();
    home.met(key(2), &id(2)).unwrap();
    let (node, _service) = Node::new(parts(home, &Wires::default(), 1).0).unwrap();
    let (worker, began) = (id(2), Instant::now());
    let asks = node.carry(&worker, name::LIST, Body::new());
    let (answer, forgotten) = tokio::join!(asks, node.forget(key(2)));
    assert!(forgotten.is_ok() && matches!(answer, Err(MeshError::Away(_))), "{answer:?}");
    assert_eq!(began.elapsed(), Duration::ZERO);
}

/// Lets every task go on, while a disk that takes long keeps the time from passing.
pub(super) async fn go_on() {
    for _ in 0..1000 {
        yield_now().await;
    }
}

/// The first computer, paired with 2, 3 and 4, none of which is there.
fn of_three() -> Computer {
    let mut home = world::roster(1);
    for seed in [2, 3, 4] {
        home.pair(key(seed), "worker", None).unwrap();
    }
    Computer::start(parts(home, &Wires::default(), 1), None)
}

#[tokio::test(start_paused = true)]
async fn a_computer_is_forgotten_at_once_however_long_the_disk_takes() {
    let wires = Wires::default();
    let (mut home, node) = paired();
    home.pair(key(3), "other", None).unwrap();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let node = Computer::start(parts(node, &wires, 2), None);
    home.is_up().await;
    list(&home, 2).await.unwrap();
    let written = home.disk.takes_long();
    let forgets = async { tokio::join!(home.node.forget(key(3)), home.node.forget(key(2))) };
    let looks = async {
        go_on().await;
        assert_eq!(home.node.paired().len(), 0);
        assert_eq!(list(&home, 2).await, Err(MeshError::NoMachine));
        assert_eq!(node.other(), away(End::Closed));
        written.wait();
    };
    let ((other, worker), ()) = tokio::join!(forgets, looks);
    assert_eq!((other.unwrap().label(), worker.unwrap().label()), ("other", "worker"));
    assert_eq!(home.disk.last().paired().len(), 0);
}

#[tokio::test(start_paused = true)]
async fn what_is_forgotten_is_stored_also_when_nobody_waits_for_it() {
    let home = of_three();
    let written = home.disk.takes_long();
    for seed in [2, 3] {
        let forgets = timeout(Duration::ZERO, home.node.forget(key(seed))).await;
        assert!(forgets.is_err(), "{seed} is stored already");
        go_on().await;
    }
    written.wait();
    settle().await;
    let left: Vec<_> = home.disk.last().paired().iter().filter_map(Paired::key).collect();
    assert_eq!(left, [key(4)]);
}

#[tokio::test(start_paused = true)]
async fn each_change_is_told_whether_it_was_stored() {
    let home = of_three();
    let written = home.disk.takes_long();
    let later = async {
        written.begun().await;
        // The first one is written, and the disk is full from now on.
        home.disk.full.store(true, Ordering::Relaxed);
        let opens = async {
            go_on().await;
            written.wait();
        };
        tokio::join!(home.node.forget(key(3)), opens).0
    };
    let (first, second) = tokio::join!(home.node.forget(key(2)), later);
    assert!(first.is_ok(), "{first:?}");
    assert!(matches!(second, Err(NodeError::NotKept(_))), "{second:?}");
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_forgets_its_home_takes_no_more_orders() {
    let wires = Wires::default();
    let (home, node) = connected(&wires).await;
    home.node.carry(&id(2), name::START, start(1, "work")).await.unwrap();
    node.node.forget(key(1)).await.unwrap();
    let asked = Instant::now();
    let answer = home.node.carry(&id(2), name::START, start(2, "work")).await;
    assert_eq!(answer, Err(MeshError::Away(End::Closed.to_string())));
    assert!(asked.elapsed() <= AWAY_DEADLINE, "{:?}", asked.elapsed());
    assert_eq!((node.agents(), wires.opened(HOME)), (1, 1), "it does not dial any more");
    assert_eq!(page(&node.host, 1).agent.state, AgentState::Working, "that one goes on");
}

#[tokio::test(start_paused = true)]
async fn a_home_closes_in_time_though_nobody_gives_it_orders() {
    for line in [Line::Open, Line::Held] {
        let wires = Wires::default();
        let (home, node) = connected(&wires).await;
        wires.all(HOME, line);
        let began = Instant::now();
        home.close().await;
        assert!(began.elapsed() <= CLOSE_DEADLINE, "{line:?}: {:?}", began.elapsed());
        if line == Line::Open {
            settle().await;
            assert_eq!(node.other(), away(End::Closed));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_closes_tells_its_home_how_each_agent_ended() {
    let wires = Wires::default();
    let (home, node) = connected(&wires).await;
    for (number, task) in [(1, "work"), (2, "hang")] {
        home.node.carry(&id(2), name::START, start(number, task)).await.unwrap();
    }
    settle().await;
    let mut events = home.node.events();
    let began = Instant::now();
    node.close().await;
    // The second one does not end when it is told to.
    assert!(began.elapsed() < STOP_DEADLINE + SECOND, "{:?}", began.elapsed());
    settle().await;
    let told = told(&mut events);
    let both = [1, 2].map(|number| (agent(number), ended(AgentEnd::NodeClosed)));
    assert_eq!(ends(&told), both);
    assert_eq!(told.last(), Some(&Happened::Away));
    assert_eq!(home.other(), away(End::Closed));
}

#[tokio::test(start_paused = true)]
async fn what_cannot_be_stored_counts_until_eileen_ends() {
    let wires = Wires::default();
    let (home, node) = paired();
    let (home, disk) = parts(home, &wires, 1);
    disk.full.store(true, Ordering::Relaxed);
    let home = Computer::start((home, disk), Some(wires.listen(HOME).1));
    let node = Computer::start(parts(node, &wires, 2), None);
    home.is_up().await;
    list(&home, 2).await.unwrap();
    let forgot = home.node.forget(key(2)).await;
    assert!(matches!(forgot, Err(NodeError::NotKept(_))), "{forgot:?}");
    assert_eq!(home.node.paired().len(), 0);
    assert_eq!(home.disk.stored.lock().unwrap().len(), 0);
    settle().await;
    assert_eq!(node.other(), away(End::Closed));
}

#[tokio::test(start_paused = true)]
async fn a_node_that_has_ended_has_stored_what_was_forgotten() {
    let home = of_three();
    let (disk, written) = (home.disk.clone(), home.disk.takes_long());
    let forgets = timeout(Duration::ZERO, home.node.forget(key(2))).await;
    assert!(forgets.is_err(), "nobody waits for it any more");
    let closes = async {
        home.close().await;
        disk.stored.lock().unwrap().len()
    };
    let opens = async {
        go_on().await;
        written.wait();
    };
    let (stored, ()) = tokio::join!(closes, opens);
    assert_eq!(stored, 1, "it is stored, and only once");
    assert_eq!(disk.last().paired().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_disk_that_does_not_answer_holds_up_the_end_of_a_node_for_a_second() {
    let home = of_three();
    let written = home.disk.takes_long();
    let forgets = timeout(Duration::ZERO, home.node.forget(key(2))).await;
    assert!(forgets.is_err(), "nobody waits for it any more");
    let (closes, moment) = (spawn("test.closes", home.close()), Duration::from_millis(1));
    go_on().await;
    for (passes, over) in [(SECOND - moment, false), (moment, true)] {
        advance(passes).await;
        go_on().await;
        assert_eq!(closes.is_finished(), over);
    }
    written.wait();
}

#[tokio::test(start_paused = true)]
async fn a_node_that_ends_stores_only_what_is_not_stored_yet() {
    for full in [true, false] {
        let home = of_three();
        let disk = home.disk.clone();
        if full {
            disk.full.store(true, Ordering::Relaxed);
            let forgot = home.node.forget(key(2)).await;
            assert!(matches!(forgot, Err(NodeError::NotKept(_))), "{forgot:?}");
            disk.full.store(false, Ordering::Relaxed);
        }
        home.close().await;
        assert_eq!(disk.stored.lock().unwrap().len(), usize::from(full));
    }
}

#[tokio::test(start_paused = true)]
async fn a_node_that_has_ended_has_said_goodbye() {
    let wires = Wires::default();
    wires.delay(HOME, SECOND / 100);
    let (home, node) = connected(&wires).await;
    // Whoever ran it may end the process at that moment.
    home.close().await;
    assert_eq!(node.other(), away(End::Closed));
}

#[tokio::test(start_paused = true)]
async fn a_node_dials_and_answers_nobody_before_it_runs() {
    let wires = Wires::default();
    let (home, node) = paired();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let (node, service) = Node::new(parts(node, &wires, 2).0).unwrap();
    sleep(10 * SECOND).await;
    assert_eq!((wires.opened(HOME), node.paired().len()), (0, 1));
    let runs = spawn("test.node", service.run(None, pending()));
    home.is_up().await;
    runs.abort();
}

#[tokio::test(start_paused = true)]
async fn a_node_that_no_longer_runs_dials_nobody() {
    let wires = Wires::default();
    let (home, mut node) = paired();
    node.pair(key(3), "other", Some("other:1")).unwrap();
    let home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
    let node = Computer::start(parts(node, &wires, 2), None);
    home.is_up().await;
    node.stops_running();
    settle().await;
    node.node.forget(key(3)).await.unwrap();
    sleep(100 * SECOND).await;
    assert_eq!(wires.opened(HOME), 1);
    assert!(matches!(home.other(), Reach::Away { .. }));
}

#[tokio::test(start_paused = true)]
async fn a_node_that_no_longer_runs_has_left_every_computer() {
    let wires = Wires::default();
    let (home, node) = connected(&wires).await;
    home.stops_running();
    settle().await;
    assert_eq!(node.other(), away(End::Closed));
    let asks = timeout(SECOND, list(&home, 2)).await.expect("nobody waits for it");
    assert!(matches!(asks, Err(MeshError::Away(_))), "{asks:?}");
}
