//! The life of the HUD's process beside the speech process's, in a run that has one: its start, its
//! own two deadlines, that she goes on without it, and for both processes that a time in which the
//! core did not run itself is not held against them.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{Effect, Input, UserInput};
use eileen_contracts::hud::MicState;
use eileen_contracts::ids::TurnId;
use eileen_contracts::speech::{EXIT_MODELS_MISSING, VoiceEvent};

use super::life::{fire, silent, timer_at};
use super::{Harness, events, ready, speech, spoken, typed};
use crate::CoreConfig;
use crate::turn::Phase;

/// The commands in `effects` for the processes beside the core.
fn commands(effects: &[Effect]) -> Vec<(SidecarId, SidecarCmd)> {
    let command = |effect: &Effect| {
        if let Effect::Sidecar(which, cmd) = effect { Some((*which, *cmd)) } else { None }
    };
    effects.iter().filter_map(command).collect()
}

/// Why the bus says that the HUD's process was started again.
fn restarted(effects: &[Effect]) -> Vec<&str> {
    fn reason(event: &BusEvent) -> Option<&str> {
        let BusEvent::SidecarRestarted { which: SidecarId::Hud, reason } = event else {
            return None;
        };
        Some(reason)
    }
    events(effects).into_iter().filter_map(reason).collect()
}

const fn hud(event: SidecarEvent) -> Input {
    Input::Sidecar(SidecarId::Hud, event)
}

/// A core in a run with a HUD that took its first step at 1 s, and what that did.
fn booted() -> (Harness, Vec<Effect>) {
    let mut h = Harness::booting(CoreConfig { hud: true, ..CoreConfig::default() }, Vec::new());
    let effects = h.step(Input::User(UserInput::SetMute(false)));
    (h, effects)
}

/// The same with both processes ready at 1 s, and what the core did when the HUD's was.
fn up() -> (Harness, Vec<Effect>) {
    let (mut h, _) = booted();
    h.step(speech(ready()));
    let effects = h.step(hud(ready()));
    (h, effects)
}

#[test]
fn a_run_with_a_hud_starts_its_process_once_after_the_speech_process() {
    let (mut h, effects) = booted();
    let start = |which| (which, SidecarCmd::Start);
    assert_eq!(commands(&effects), [start(SidecarId::Speech), start(SidecarId::Hud)]);
    assert!(timer_at(&effects, 61_000).is_some(), "half of 120 s for the speech process");
    assert!(timer_at(&effects, 16_000).is_some(), "and of 30 s for the HUD: {effects:?}");
    assert!(h.hud.is_some(), "it has something to show at once");
    assert_eq!(commands(&h.step(typed("what time is it"))), []);
}

#[test]
fn a_run_without_a_hud_does_nothing_for_one() {
    let mut h = Harness::booting(CoreConfig::default(), Vec::new());
    let effects = h.step(Input::User(UserInput::SetMute(false)));
    assert_eq!(commands(&effects), [(SidecarId::Speech, SidecarCmd::Start)]);
    for event in [ready(), SidecarEvent::Heartbeat, SidecarEvent::Exited { code: Some(1) }] {
        assert_eq!(h.step(hud(event)), []);
    }
}

#[test]
fn a_hud_that_is_not_ready_within_30_s_is_killed_and_started_again() {
    let (mut h, effects) = booted();
    h.step(speech(ready()));
    h.step(hud(SidecarEvent::Heartbeat));
    let effects = silent(&mut h, &effects, 1_000, 30_000);
    assert_eq!(commands(&effects), [(SidecarId::Hud, SidecarCmd::HangDumpThenKill)]);
    let step = timer_at(&effects, 32_000).expect("the first step before a restart is 1 s");
    assert_eq!(h.step(hud(SidecarEvent::Exited { code: None })), []);
    let effects = fire(&mut h, step, 32_000);
    assert_eq!(commands(&effects), [(SidecarId::Hud, SidecarCmd::Restart)]);
    assert_eq!(restarted(&effects), ["not ready within 30 s"]);
    let effects = silent(&mut h, &effects, 32_000, 30_000);
    assert_eq!(commands(&effects), [(SidecarId::Hud, SidecarCmd::HangDumpThenKill)], "again 30 s");
    assert_eq!(h.mic(), Some(&MicState::Listening), "she hears all the while");
}

#[test]
fn a_hud_that_hangs_is_killed_10_s_after_its_last_heartbeat() {
    let (mut h, effects) = up();
    let look = timer_at(&effects, 6_000).expect("a look after half of 10 s");
    h.now_ms = 5_000;
    assert_eq!(h.step(hud(SidecarEvent::Heartbeat)), [], "a heartbeat sets no timer");
    let effects = fire(&mut h, look, 6_000);
    let effects = silent(&mut h, &effects, 5_000, 10_000);
    assert_eq!(commands(&effects), [(SidecarId::Hud, SidecarCmd::HangDumpThenKill)]);
    let step = timer_at(&effects, 16_000).unwrap();
    // The dump of a process that hangs can take longer than the step.
    let effects = fire(&mut h, step, 16_000);
    assert_eq!(commands(&effects), []);
    assert!(timer_at(&effects, 25_000).is_some(), "its end is waited for up to 10 s");
    h.now_ms = 19_000;
    let effects = h.step(hud(SidecarEvent::Exited { code: None }));
    assert_eq!(commands(&effects), [(SidecarId::Hud, SidecarCmd::Restart)]);
    assert_eq!(restarted(&effects), ["missed heartbeat"]);
}

/// She hears, speaks and works without the HUD, and the words that she is hearing count.
#[test]
fn a_hud_that_ends_takes_nothing_else_with_it() {
    let (mut h, ..) = up();
    let turn = TurnId::from_parts(5, 5);
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    // The speech process's code for missing models says nothing about the HUD.
    let effects = h.step(hud(SidecarEvent::Exited { code: Some(EXIT_MODELS_MISSING.into()) }));
    assert_eq!(commands(&effects), [], "no dump of a process that ended");
    assert!(matches!(h.core.turns().phase(), Phase::Hearing), "{:?}", h.core.turns());
    assert_eq!(h.mic(), Some(&MicState::Listening));
    assert_eq!(spoken(&h.step(typed("what time is it"))).len(), 1, "she speaks");
    let restart = timer_at(&effects, 2_000).unwrap();
    let effects = fire(&mut h, restart, 2_000);
    assert_eq!(commands(&effects), [(SidecarId::Hud, SidecarCmd::Restart)]);
    assert_eq!(restarted(&effects), ["exited"]);
}

#[test]
fn each_process_has_its_own_steps_between_restarts() {
    let (mut h, ..) = up();
    let mut waited = Vec::new();
    for _ in 0..4 {
        let down = h.now_ms;
        let effects = h.step(hud(SidecarEvent::Exited { code: Some(1) }));
        let step =
            [1, 2, 4, 8].into_iter().find(|s| timer_at(&effects, down + s * 1_000).is_some());
        let step = step.expect("a step that doubles");
        waited.push(step);
        let restart = timer_at(&effects, down + step * 1_000).unwrap();
        fire(&mut h, restart, down + step * 1_000);
        h.step(hud(ready()));
    }
    assert_eq!(waited, [1, 2, 4, 8]);
    let down = h.now_ms;
    let effects = h.step(speech(SidecarEvent::Exited { code: Some(1) }));
    assert!(timer_at(&effects, down + 1_000).is_some(), "the speech process's first: {effects:?}");
    // The HUD stays up for a minute, and its steps start over.
    h.now_ms = down + 60_000;
    let effects = h.step(hud(SidecarEvent::Exited { code: Some(1) }));
    assert!(timer_at(&effects, down + 61_000).is_some(), "{effects:?}");
}

/// What the core did when `which` became ready, at 1 s.
fn up_with(which: SidecarId) -> (Harness, Vec<Effect>) {
    let (mut h, _) = booted();
    let effects = h.step(Input::Sidecar(which, ready()));
    (h, effects)
}

/// The computer slept, or something held the core up: what a process said in that time still waits
/// to be read when the core looks for it.
#[test]
fn a_core_that_did_not_run_ends_no_process_for_that() {
    for (which, limit) in [(SidecarId::Speech, 5_000), (SidecarId::Hud, 10_000)] {
        // From a moment to a night after the look was due, and with no more than that until the
        // process's time was over.
        for woke in [1, limit / 2 - 1, limit / 2, limit / 2 + 1, 8 * 3_600_000] {
            let woke = 1_000 + limit / 2 + woke;
            let (mut h, effects) = up_with(which);
            let look = timer_at(&effects, 1_000 + limit / 2).unwrap();
            let effects = fire(&mut h, look, woke);
            assert_eq!(commands(&effects), [], "{which:?} at {woke}");
            assert_eq!(h.step(Input::Sidecar(which, SidecarEvent::Heartbeat)), []);
            let again = timer_at(&effects, woke + limit / 2).expect("half of its time from now");
            let effects = fire(&mut h, again, woke + limit / 2);
            assert_eq!(commands(&effects), [], "{which:?} at {woke}: it has been heard since");
            let end = timer_at(&effects, woke + limit).expect("its whole time from then");
            let kill = [(which, SidecarCmd::HangDumpThenKill)];
            assert_eq!(commands(&fire(&mut h, end, woke + limit)), kill, "{which:?} at {woke}");
        }
    }
}

/// As on a computer that is always behind.
#[test]
fn a_process_that_hangs_is_killed_at_the_second_look_however_late_each_is() {
    for (which, limit) in [(SidecarId::Speech, 5_000), (SidecarId::Hud, 10_000)] {
        for late in [1, 300, limit, 8 * 3_600_000] {
            let (mut h, effects) = up_with(which);
            let (due, half) = (1_000 + limit / 2, limit / 2);
            let first = timer_at(&effects, due).unwrap();
            let effects = fire(&mut h, first, due + late);
            assert_eq!(commands(&effects), [], "{which:?}, {late} ms late");
            let second = timer_at(&effects, due + late + half).expect("half of its time from now");
            let effects = fire(&mut h, second, due + late + half + late);
            assert_eq!(commands(&effects), [(which, SidecarCmd::HangDumpThenKill)]);
        }
    }
}

#[test]
fn a_heartbeat_between_the_two_looks_starts_the_count_again() {
    let (mut h, effects) = up();
    let first = timer_at(&effects, 6_000).unwrap();
    let effects = fire(&mut h, first, 6_000);
    let second = timer_at(&effects, 11_000).unwrap();
    h.now_ms = 6_000;
    assert_eq!(h.step(hud(SidecarEvent::Heartbeat)), []);
    let effects = fire(&mut h, second, 11_000);
    assert_eq!(commands(&effects), [], "it was heard of 5 s ago");
    let end = timer_at(&effects, 16_000).expect("10 s after the heartbeat");
    let effects = fire(&mut h, end, 16_000);
    assert_eq!(commands(&effects), [(SidecarId::Hud, SidecarCmd::HangDumpThenKill)]);
}

/// A process that loads was asleep with the computer.
#[test]
fn a_load_has_half_of_its_time_again_after_a_late_look() {
    for (which, limit) in [(SidecarId::Speech, 120_000), (SidecarId::Hud, 30_000)] {
        let (mut h, effects) = booted();
        let look = timer_at(&effects, 1_000 + limit / 2).unwrap();
        let effects = fire(&mut h, look, 500_000);
        assert_eq!(commands(&effects), [], "{which:?}");
        let end = timer_at(&effects, 500_000 + limit / 2).expect("half of its time from now");
        let effects = fire(&mut h, end, 500_000 + limit / 2);
        assert_eq!(commands(&effects), [(which, SidecarCmd::HangDumpThenKill)]);
    }
}
