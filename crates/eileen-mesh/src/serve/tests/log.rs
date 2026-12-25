//! What the log says of a paired computer.

use std::future::Future;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eileen_trace::EventRecord;
use eileen_trace::test_support::capture;
use serde_json::Value;
use tokio::runtime::Builder;
use tokio::time::{sleep, timeout};

use super::SECOND;
use super::strangers::dialled;
use super::world::{Computer, HOME, Line, Wires, connected, id, key, paired, parts};
use crate::host::tests::settle;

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
