//! Tests of when an app that hung is asked again, and when the process needs a restart.

use std::collections::BTreeSet;
use std::time::Duration;

use eileen_contracts::ids::MonoTime;
use proptest::prelude::*;

use super::{App, Ended, Hangs, LONGEST_PAUSE, MAX_APPS, MAX_LOST, MIN_RUN, NotAnswering, PAUSE};

const WORD: App = App { process: 40, thread: 41 };
const PAINT: App = App { process: 50, thread: 51 };
/// Two folder windows of Explorer.
const FOLDER: App = App { process: 60, thread: 61 };
const OTHER_FOLDER: App = App { process: 60, thread: 62 };

const fn secs(secs: u64) -> MonoTime {
    MonoTime(secs * 1_000_000_000)
}

const fn wait(secs: u64) -> Result<(), NotAnswering> {
    Err(NotAnswering { wait: Duration::from_secs(secs) })
}

/// An app that did not answer at 100 s.
fn hung(app: App) -> Hangs {
    let mut hangs = Hangs::new(secs(0));
    hangs.ended(app, Ended::Abandoned { worker: 1 }, secs(100));
    hangs
}

#[test]
fn an_app_that_hung_is_left_alone_and_the_others_are_not() {
    let mut hangs = hung(FOLDER);
    assert_eq!(hangs.admit(FOLDER, false, secs(100)), wait(5));
    assert_eq!(hangs.admit(FOLDER, false, MonoTime(104_000_000_001)), wait(1));
    assert_eq!(hangs.admit(WORD, false, secs(100)), Ok(()));
    assert_eq!(hangs.admit(OTHER_FOLDER, false, secs(100)), Ok(()), "it has its own thread");
    let later = App { process: 70, ..FOLDER };
    assert_eq!(hangs.admit(later, false, secs(100)), Ok(()), "a thread's number is given again");
    let refused = hangs.admit(FOLDER, false, secs(102)).unwrap_err();
    let said = "the app is not answering, so nothing was done: try again in 3 s, or ask the user \
                to look at it";
    assert_eq!(refused.to_string(), said);
    assert_eq!(hangs.admit(FOLDER, false, secs(105)), Ok(()));
    assert_eq!(hangs.admit(FOLDER, false, secs(105)), wait(5), "one call tries, not two");
}

#[test]
fn each_hang_doubles_the_pause_up_to_five_minutes() {
    let mut hangs = Hangs::new(secs(0));
    let mut now = 100;
    for pause in [5, 10, 20, 40, 80, 160, 300, 300] {
        hangs.ended(WORD, Ended::GaveUp, secs(now));
        assert_eq!(hangs.admit(WORD, false, secs(now)), wait(pause));
        now += pause;
        assert_eq!(hangs.admit(WORD, false, secs(now)), Ok(()));
        now += 5;
    }
    hangs.ended(WORD, Ended::GaveUp, secs(now));
    for (rest, pause) in [(600, 5), (599, 10)] {
        now += rest;
        assert_eq!(hangs.admit(WORD, false, secs(now)), Ok(()));
        hangs.ended(WORD, Ended::GaveUp, secs(now));
        assert_eq!(hangs.admit(WORD, false, secs(now)), wait(pause), "after {rest} s of rest");
    }
}

#[test]
fn an_answer_ends_the_pause_also_a_late_one() {
    let mut hangs = hung(WORD);
    assert_eq!(hangs.admit(WORD, false, secs(105)), Ok(()));
    hangs.ended(WORD, Ended::Answered, secs(106));
    assert_eq!(hangs.admit(WORD, false, secs(106)), Ok(()));
    assert_eq!(hangs.admit(WORD, false, secs(106)), Ok(()));

    let mut hangs = hung(WORD);
    hangs.ended(PAINT, Ended::GaveUp, secs(100));
    hangs.came_back(1, true);
    assert_eq!(hangs.admit(WORD, false, secs(101)), Ok(()), "it answered after all");
    assert_eq!(hangs.admit(PAINT, false, secs(101)), wait(4));
    hangs.came_back(1, true);
    assert_eq!(hangs.admit(PAINT, false, secs(101)), wait(4), "no such worker any more");

    let mut hangs = hung(WORD);
    hangs.came_back(1, false);
    assert_eq!(hangs.admit(WORD, false, secs(101)), wait(4), "UI Automation gave up on it");
}

#[test]
fn an_app_that_the_system_calls_hung_is_not_asked() {
    let mut hangs = Hangs::new(secs(0));
    assert_eq!(hangs.admit(WORD, true, secs(1)), wait(5));
    assert_eq!(hangs.admit(WORD, false, secs(1)), Ok(()), "it answers again");
    let mut hangs = hung(WORD);
    hangs.ended(WORD, Ended::GaveUp, secs(110));
    assert_eq!(hangs.admit(WORD, true, secs(111)), wait(9));
    assert_eq!(hangs.admit(WORD, true, secs(119)), wait(5));
    assert_eq!(hangs.admit(WORD, true, secs(300)), wait(5));
    assert_eq!(hangs.admit(WORD, false, secs(300)), Ok(()), "that was no try");
}

#[test]
fn to_look_whether_an_app_is_left_alone_is_no_try() {
    let mut hangs = hung(WORD);
    assert_eq!(hangs.check(WORD, false, secs(103)), wait(2));
    assert_eq!(hangs.check(PAINT, false, secs(103)), Ok(()));
    assert_eq!(hangs.check(PAINT, true, secs(103)), wait(5));
    for _ in 0..2 {
        assert_eq!(hangs.check(WORD, false, secs(105)), Ok(()));
    }
    assert_eq!(hangs.admit(WORD, false, secs(105)), Ok(()), "nobody has tried yet");
    assert_eq!(hangs.check(WORD, false, secs(105)), wait(5));
}

#[test]
fn three_apps_or_32_calls_that_never_came_back_need_a_restart() {
    let mut hangs = hung(WORD);
    hangs.ended(FOLDER, Ended::Abandoned { worker: 2 }, secs(110));
    hangs.ended(OTHER_FOLDER, Ended::Abandoned { worker: 3 }, secs(120));
    hangs.ended(PAINT, Ended::GaveUp, secs(130));
    assert!(!hangs.needs_restart(secs(900)), "two apps, and one that UI Automation gave up on");
    hangs.ended(PAINT, Ended::Abandoned { worker: 4 }, secs(9_000));
    assert!(hangs.needs_restart(secs(9_000)), "three apps, however long ago");
    hangs.came_back(1, false);
    assert!(!hangs.needs_restart(secs(9_000)), "a call that came back holds no worker");

    let mut hangs = Hangs::new(secs(0));
    for worker in 1..=32 {
        assert!(!hangs.needs_restart(secs(9_000)), "{worker}");
        hangs.ended(WORD, Ended::Abandoned { worker }, secs(9_000));
    }
    assert!(hangs.needs_restart(secs(9_000)));
}

#[test]
fn a_restart_that_did_not_help_is_not_repeated_at_once() {
    // The process has just started again, and the network drive is still gone.
    let mut hangs = Hangs::new(secs(1_000));
    for (worker, app) in (1..).zip([WORD, PAINT, FOLDER]) {
        hangs.ended(app, Ended::Abandoned { worker }, secs(1_015));
    }
    assert!(!hangs.needs_restart(secs(1_015)));
    assert!(!hangs.needs_restart(secs(1_179)));
    assert!(hangs.needs_restart(secs(1_180)), "after three minutes");
}

/// A model that asks for two folders every second, on a network drive that is gone.
#[test]
fn one_dead_app_restarts_nothing_for_half_an_hour() {
    let mut hangs = Hangs::new(secs(0));
    let mut now = 0;
    let mut worker = 0;
    while !hangs.needs_restart(secs(now)) {
        now += 1;
        for folder in [FOLDER, OTHER_FOLDER] {
            if hangs.admit(folder, false, secs(now)).is_ok() {
                now += 5;
                worker += 1;
                hangs.ended(folder, Ended::Abandoned { worker }, secs(now));
            }
        }
    }
    assert!(now > 1_800, "{now}");
}

proptest! {
    /// Whatever the apps do, one that hung is not asked before the first pause is over unless it
    /// answered, one that did not hang is always asked, no app waits longer than five minutes, and
    /// the process needs a restart exactly when too many calls are lost.
    #[test]
    fn an_app_waits_only_for_its_own_hangs(
        steps in proptest::collection::vec((0_u32..6, 0_u8..4, 0_u64..200), 0..60),
    ) {
        let mut hangs = Hangs::new(secs(0));
        let mut now = 0;
        let mut worker = 0;
        let mut hung: [Option<u64>; 6] = [None; 6];
        let mut lost: Vec<(u64, usize)> = Vec::new();
        for (thread, what, gap) in steps {
            now += gap;
            let app = App { process: thread / 2, thread };
            let at = usize::try_from(thread).unwrap();
            match hangs.admit(app, false, secs(now)) {
                Ok(()) => {
                    prop_assert!(hung[at].is_none_or(|last| now - last >= PAUSE.as_secs()));
                    let ended = match what {
                        0 => Ended::Answered,
                        1 => Ended::GaveUp,
                        _ => {
                            worker += 1;
                            lost.push((worker, at));
                            Ended::Abandoned { worker }
                        }
                    };
                    hung[at] = (ended != Ended::Answered).then_some(now);
                    hangs.ended(app, ended, secs(now));
                }
                Err(NotAnswering { wait }) => {
                    prop_assert!(hung[at].is_some());
                    prop_assert!(!wait.is_zero() && wait <= LONGEST_PAUSE);
                }
            }
            if what == 3 && !lost.is_empty() {
                let (worker, at) = lost.remove(0);
                hangs.came_back(worker, gap % 2 == 0);
                if gap % 2 == 0 {
                    hung[at] = None;
                }
            }
            let apps: BTreeSet<usize> = lost.iter().map(|(_, at)| at / 2).collect();
            let is_ours = apps.len() >= MAX_APPS || lost.len() >= MAX_LOST;
            let expected = is_ours && now >= MIN_RUN.as_secs();
            prop_assert_eq!(hangs.needs_restart(secs(now)), expected);
        }
    }
}
