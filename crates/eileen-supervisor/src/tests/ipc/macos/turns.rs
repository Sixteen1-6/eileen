//! The limits of the turn a child starts in: one deadline for a wait, however often other starts
//! take the turn first, how many may be in it at once, and the line of those that can wait for it.

use std::process::ExitStatus;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::sync_channel;
use std::task::Waker;
use std::time::Duration;

use eileen_stdx::clock::{self, Clock as _};
use tokio::time::timeout;

use super::super::super::{EXITS_WITHIN, current_thread};
use crate::ipc::macos::{ASKED, AT_ONCE, GIVING_WAY, TURN, alone, hold_turn, in_line};
use crate::{ChildSpec, spawn_in_turn};

/// The time on the process's monotonic clock.
fn mono() -> Duration {
    Duration::from_nanos(clock::system().mono().0)
}

/// A start on a slow file system ends just before the 2 s, and another takes the turn while the
/// waiter leaves it to an accept kept out (5 ms, and 200 ms under tests so that the stand-in
/// is in time). Each pass must not start the 2 s again.
#[test]
fn a_wait_for_the_turn_has_one_deadline_however_often_others_take_it() {
    hold_turn(true);
    TURN.lock().unwrap().kept_out.insert(u64::MAX, Waker::noop().clone());
    let asked = ASKED.load(Ordering::Relaxed);
    let (ended, ends) = sync_channel(1);
    let from = mono();
    let waits = eileen_stdx::thread::spawn_named("test.waits", move || {
        let waited = alone(|| Ok(()));
        ended.send((waited, mono().saturating_sub(from))).unwrap();
    });
    let waits = waits.unwrap();
    while ASKED.load(Ordering::Relaxed) == asked {
        std::thread::yield_now();
    }
    let mut end = None;
    for _ in 0..3 {
        if let Ok(done) = ends.recv_timeout(Duration::from_millis(1500)) {
            end = Some(done);
            break;
        }
        let giving = GIVING_WAY.load(Ordering::Relaxed);
        hold_turn(false);
        let within = mono() + EXITS_WITHIN;
        while GIVING_WAY.load(Ordering::Relaxed) == giving && mono() < within {
            std::thread::yield_now();
        }
        hold_turn(true);
    }
    TURN.lock().unwrap().kept_out.clear();
    hold_turn(false);
    let (waited, took) = end.unwrap_or_else(|| ends.recv_timeout(EXITS_WITHIN).unwrap());
    waits.join().unwrap();
    assert!(
        matches!(&waited, Err(error) if error.kind() == std::io::ErrorKind::TimedOut),
        "it gives up, though the turn was free now and then: {waited:?} after {took:?}"
    );
    assert!(took < Duration::from_millis(2500), "within the one 2 s, not {took:?}");
}

/// On a runtime of two workers and a blocking pool of one more thread than [`AT_ONCE`], one start
/// hangs and the most that may wait do. Three more fail at once, and a timer task still runs
/// while those wait: had they waited too, their hand-offs would take the pool, and both workers
/// would stand still until a wait gave up.
#[test]
fn starts_past_the_limit_fail_at_once_and_leave_the_pool_to_the_runtime() {
    let runtime = eileen_rt::runtime::build("test", Some(2), AT_ONCE + 1).unwrap();
    let _entered = runtime.enter();
    let (begins, begun) = sync_channel(1);
    let (end, ends) = sync_channel::<()>(1);
    let asked = ASKED.load(Ordering::Relaxed);
    let hangs = eileen_rt::task::spawn("test.hangs", async move {
        alone(|| {
            begins.send(()).unwrap();
            Ok(ends.recv_timeout(EXITS_WITHIN))
        })
    });
    begun.recv_timeout(EXITS_WITHIN).unwrap();
    let (waited, waits) = sync_channel(AT_ONCE + 3);
    for _ in 1..AT_ONCE + 3 {
        let waited = waited.clone();
        let _next = eileen_rt::task::spawn("test.next", async move {
            waited.send(alone(|| Ok(()))).unwrap();
        });
    }
    let mut busy = 0;
    for _ in 0..3 {
        let refused = waits.recv_timeout(EXITS_WITHIN).unwrap();
        let at_once = matches!(&refused, Err(error)
            if error.kind() == std::io::ErrorKind::ResourceBusy);
        assert!(at_once, "one past the limit fails at once: {refused:?}");
        busy += 1;
    }
    let within = asked + u64::try_from(AT_ONCE).unwrap();
    while ASKED.load(Ordering::Relaxed) < within {
        std::thread::yield_now();
    }
    let (ran, runs) = sync_channel(1);
    let _timer = eileen_rt::task::spawn("test.timer", async move {
        let fired = timeout(Duration::from_millis(10), std::future::pending::<()>()).await;
        ran.send(fired.is_err()).unwrap();
    });
    assert!(runs.recv_timeout(EXITS_WITHIN).unwrap(), "the timer fires");
    assert!(waits.try_recv().is_err(), "while the starts within the limit still wait");
    end.send(()).unwrap();
    for _ in busy..AT_ONCE + 2 {
        let next = waits.recv_timeout(EXITS_WITHIN).unwrap();
        assert!(next.is_ok(), "each goes in turn once the hanging start ends: {next:?}");
    }
    runtime.block_on(async { hangs.await.unwrap().unwrap().unwrap() });
}

/// More children than a computer runs agents, asked for while the turn is taken. One of them waits
/// for it in a place of [`alone`], the others in none, and all of them start.
#[test]
fn any_number_of_children_may_be_asked_for_at_the_same_moment() {
    const MANY: usize = 40;
    static CAME: AtomicUsize = AtomicUsize::new(0);
    let runtime = eileen_rt::runtime::build("test", Some(2), AT_ONCE + 1).unwrap();
    let _entered = runtime.enter();
    hold_turn(true);
    let asked = ASKED.load(Ordering::Relaxed);
    let (exited, exits) = sync_channel(MANY);
    for _ in 0..MANY {
        let exited = exited.clone();
        let _one = eileen_rt::task::spawn("test.one", async move {
            CAME.fetch_add(1, Ordering::Relaxed);
            let exit = match spawn_in_turn(&ChildSpec::new("test.child", "/usr/bin/true")).await {
                Ok(mut child) => child.wait().await.map_err(|error| error.to_string()),
                Err(refused) => Err(refused.to_string()),
            };
            exited.send(exit).unwrap();
        });
    }
    while CAME.load(Ordering::Relaxed) < MANY || ASKED.load(Ordering::Relaxed) == asked {
        std::thread::yield_now();
    }
    assert_eq!(ASKED.load(Ordering::Relaxed), asked + 1, "one place is taken, not all");
    hold_turn(false);
    for _ in 0..MANY {
        let exit = exits.recv_timeout(EXITS_WITHIN).unwrap();
        assert!(exit.as_ref().is_ok_and(ExitStatus::success), "each starts: {exit:?}");
    }
}

/// What a start that hangs holds up is told so in the end, and the line goes on after it.
#[test]
fn a_wait_in_the_line_ends_behind_a_start_that_hangs() {
    current_thread().block_on(async {
        let hangs = in_line(EXITS_WITHIN).await.unwrap();
        let late = in_line(Duration::from_millis(20)).await.map(drop);
        assert!(
            matches!(&late, Err(error) if error.kind() == std::io::ErrorKind::TimedOut),
            "it gives up: {late:?}"
        );
        drop(hangs);
        in_line(EXITS_WITHIN).await.map(drop).unwrap();
    });
}
