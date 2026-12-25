//! What the log says of a paired computer.

use std::future::Future;
use std::io;
use std::net::IpAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eileen_trace::EventRecord;
use eileen_trace::test_support::capture;
use serde_json::Value;
use tokio::runtime::Builder;
use tokio::time::{sleep, timeout};

use super::strangers::dialled;
use super::world::{Computer, HOME, Line, Wires, broken, connected, id, key, paired, parts};
use super::{Flaw, SECOND, flawed};
use crate::host::tests::settle;
use crate::roster::{Roster, RosterError};
use crate::serve::Wire;

const THERE: &str = "a paired computer is there";
const GONE: &str = "a paired computer is gone";
const CUT: &str = "the connection was cut";

/// The lines of the log about the computer that it calls `name`, or about none if that is empty,
/// while `test` runs: the level of each, what it says, and why.
fn logged(name: &str, test: impl Future<Output = ()>) -> Vec<[String; 3]> {
    let runtime = Builder::new_current_thread().enable_all().start_paused(true).build().unwrap();
    let ((), log) = capture(|| runtime.block_on(test));
    let field = |event: &EventRecord, name: &str| {
        event.fields.get(name).and_then(Value::as_str).unwrap_or_default().to_owned()
    };
    let line = |event: &EventRecord| {
        let says = [event.level.clone(), field(event, "message"), field(event, "why")];
        (field(event, "machine") == name).then_some(says)
    };
    log.events.iter().filter_map(line).collect()
}

/// Those of them that everybody sees.
fn shown(name: &str, test: impl Future<Output = ()>) -> Vec<[String; 3]> {
    let mut lines = logged(name, test);
    lines.retain(|[level, ..]| level != "DEBUG");
    lines
}

#[test]
fn the_log_says_at_once_which_computer_came_and_why_it_went() {
    let lines = shown(&id(2).to_string(), async {
        let wires = Wires::default();
        let (_home, _node) = connected(&wires).await;
        sleep(10 * SECOND).await;
        wires.dark(HOME, true);
        wires.all(HOME, Line::Cut);
        settle().await;
    });
    assert_eq!(lines, [["INFO", THERE, ""], ["INFO", GONE, CUT]]);
}

#[test]
fn a_computer_that_comes_and_goes_without_end_does_not_fill_the_log() {
    let lines = shown(&id(2).to_string(), async {
        let wires = Wires::default();
        let (home, node) = paired();
        let _home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
        for seed in 0..200 {
            drop(dialled(&wires, &node, seed).await);
            sleep(SECOND / 10).await;
        }
        sleep(10 * SECOND).await;
    });
    // One in ten seconds at the most, and the last one is true.
    assert!((2..=4).contains(&lines.len()), "{lines:?}");
    assert_eq!(lines[0], ["INFO", THERE, ""]);
    assert_eq!(lines[lines.len() - 1], ["INFO", GONE, CUT]);
}

/// Checks that each of `lines` says `says`, and that in so many `seconds` there was one at once
/// and then one every ten.
#[track_caller]
fn now_and_then(lines: &[[String; 3]], says: [&str; 3], seconds: usize) {
    let most = seconds / 10 + 1;
    assert!((most - 1..=most).contains(&lines.len()), "{} lines: {lines:?}", lines.len());
    for line in lines {
        assert_eq!(*line, says);
    }
}

#[test]
fn a_computer_that_takes_anothers_id_without_end_does_not_fill_the_log() {
    // It never greeted as itself, so it is named by its key.
    let lines = shown(&key(3).fingerprint().to_string(), async {
        let wires = Wires::default();
        let mut home = paired().0;
        home.met(key(2), &id(2)).unwrap();
        home.pair(key(3), "copy", None).unwrap();
        let mut copy = Roster::new([2; 16], [3; 32]).unwrap();
        copy.pair(key(1), "desk", Some(HOME)).unwrap();
        let _home = Computer::start(parts(home, &wires, 1), Some(wires.listen(HOME).1));
        for seed in 0..200 {
            drop(dialled(&wires, &copy, seed).await);
            sleep(SECOND / 10).await;
        }
    });
    let why = RosterError::WrongMachine.to_string();
    now_and_then(&lines, ["WARN", "a computer that connected was let go", &why], 20);
}

/// What the log says of no computer in 20 s, in which `arrives` gives what comes to the listener
/// every 100 ms.
fn arrivals(arrives: impl Fn() -> io::Result<(Wire, IpAddr)>) -> Vec<[String; 3]> {
    shown("", async {
        let wires = Wires::default();
        let (door, listener) = wires.listen(HOME);
        let _home = Computer::start(parts(paired().0, &wires, 1), Some(listener));
        let sends = async {
            loop {
                door.send(arrives()).await.unwrap();
                sleep(SECOND / 10).await;
            }
        };
        drop(timeout(20 * SECOND, sends).await);
    })
}

#[test]
fn a_listener_that_fails_without_end_does_not_fill_the_log() {
    // As when this program has too many files open.
    let lines = arrivals(|| Err(io::Error::from_raw_os_error(24)));
    now_and_then(&lines, ["WARN", "no connection from another computer could be taken", ""], 20);
}

#[test]
fn faults_without_end_while_strangers_are_answered_do_not_fill_the_log() {
    let lines = arrivals(|| Ok((broken(), [10, 0, 0, 99].into())));
    now_and_then(&lines, ["ERROR", "a fault ended a connection", ""], 20);
}

#[test]
fn a_fault_that_returns_each_time_does_not_fill_the_log() {
    let fails = || async {
        let (node, flaw) = flawed(parts(paired().1, &Wires::default(), 2));
        let _node = Computer::start(node, None);
        for _ in 0..1000 {
            *flaw.lock().unwrap() = Some(Flaw::Panics);
            sleep(SECOND / 10).await;
        }
    };
    let lines = shown(&key(1).fingerprint().to_string(), fails());
    now_and_then(&lines, ["INFO", GONE, "something went wrong on this computer"], 100);
    // Of the task that ended, which has a name and no words.
    now_and_then(&shown("", fails()), ["ERROR", "", ""], 100);
}

#[test]
fn what_cannot_be_stored_is_in_the_log_also_when_nobody_waits_for_it() {
    let lines = shown("", async {
        let home = Computer::start(parts(paired().0, &Wires::default(), 1), None);
        home.disk.full.store(true, Ordering::Relaxed);
        let forgets = timeout(Duration::ZERO, home.node.forget(key(2))).await;
        assert!(forgets.is_err(), "nobody waits for it any more");
        settle().await;
    });
    assert_eq!(lines, [["WARN", "this computer's Mesh file could not be written", ""]]);
}

#[test]
fn a_computer_that_was_forgotten_is_the_last_that_the_log_says_of_it() {
    let lines = shown(&id(2).to_string(), async {
        let wires = Wires::default();
        let (home, _node) = connected(&wires).await;
        settle().await;
        home.node.forget(key(2)).await.unwrap();
    });
    let left = "this computer has left it";
    assert_eq!(lines, [["INFO", THERE, ""], ["INFO", GONE, left]]);
}

#[test]
fn a_computer_that_never_greeted_is_named_by_its_key() {
    let lines = logged(&key(1).fingerprint().to_string(), async {
        let _node = Computer::start(parts(paired().1, &Wires::default(), 2), None);
        sleep(SECOND).await;
    });
    let says = "a paired computer was dialled and is not there";
    assert_eq!(lines[0], ["DEBUG", says, "the other computer could not be reached"]);
}
