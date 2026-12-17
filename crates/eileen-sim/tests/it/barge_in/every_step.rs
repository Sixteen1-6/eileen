//! Invariants 2, 3 and 9 in the world's check after every step, with no audio trace kept, as a
//! seeded run has it: windows sent slower than the speech process sends them, a stop report
//! ahead of the device and a core restarted from a checkpoint older than the user's mute each
//! break their invariant; a core restarted muted turns the microphone off on its first step;
//! seeded runs pace barge-in windows 32 ms apart; and a replay judges a callback as the run
//! did.

use eileen_contracts::core_io::{Input, PlaybackEvent, UserInput};
use eileen_contracts::record::SimRegression;
use eileen_contracts::speech::VoiceEvent;
use eileen_sim::invariants::{Violation, WINDOW_MS};
use eileen_sim::parts::{CALLBACK_MS, LOAD_MS};
use eileen_sim::pc::MEMORY_SAMPLE_MS;
use eileen_sim::run::{replay, run_seed};
use eileen_sim::{Profile, World};

use super::{end_of_turn, settle, speaking_a_long_answer, speech_started, step};

/// A world whose core took its first step and whose speech process is ready, keeping no audio
/// trace.
fn untraced() -> World {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS);
    world
}

/// The first broken invariant of the steps within `ms`, or of a callback after the last one.
fn broken_within(world: &mut World, ms: u64) -> Option<Violation> {
    let reported = world.settle(ms).into_iter().find_map(|outcome| outcome.violation);
    reported.or_else(|| world.pending_violation().cloned())
}

/// The `SimRegression` of `world`'s inputs, as invariant `invariant` would be filed.
fn regression_of(world: &World, invariant: &str) -> SimRegression {
    SimRegression {
        profile: world.profile().name.clone(),
        seed: Some(1),
        found_at_commit: "0000000".to_owned(),
        inputs: world.inputs().to_vec(),
        faults: Vec::new(),
        invariant: invariant.to_owned(),
    }
}

#[test]
fn windows_slower_than_the_speech_process_sends_them_break_invariant_2() {
    let mut world = untraced();
    let speak = speaking_a_long_answer(&mut world);
    speech_started(&mut world, 2);
    let onset = world.now_ms();
    for window in 1..=3 {
        settle(&mut world, 3 * WINDOW_MS);
        step(&mut world, Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
    }
    let broken = broken_within(&mut world, CALLBACK_MS).expect("silence comes too late");
    assert!(world.audio().is_empty(), "the world kept no trace");
    assert_eq!(broken.number, 2, "{broken}");
    assert!(broken.detail.contains(&format!("speech began over Eileen at {onset} ms")), "{broken}");

    // The step after the callback reports it, and any replay of the inputs through that step
    // runs the device's callbacks between them, so it breaks the same invariant.
    let reported = world.step(Input::Playback(PlaybackEvent::DeviceChanged)).violation;
    assert_eq!(reported.as_ref(), Some(&broken), "the next step reports it");
    let replayed = replay(&regression_of(&world, "none")).unwrap();
    let (_, again) = replayed.failure.expect("the replay breaks it too");
    assert_eq!(again, broken, "at the same callback");
}

#[test]
fn a_stop_report_ahead_of_the_device_breaks_invariant_3() {
    let mut world = untraced();
    let speak = speaking_a_long_answer(&mut world);
    let turn = speech_started(&mut world, 2);
    end_of_turn(&mut world, turn, "Eileen, stop");
    let Some(Input::Playback(PlaybackEvent::Stopped { speak: stopped, clause, samples_played })) =
        world.advance(0)
    else {
        panic!("the device answers the stop");
    };
    assert_eq!(stopped, speak, "the answer stopped");
    // The report claims the clause playing ended and the next began.
    let ahead = PlaybackEvent::Stopped { speak, clause: clause + 1, samples_played };
    let broken = world.step(Input::Playback(ahead)).violation.expect("the core trusts the report");
    assert!(world.audio().is_empty(), "the world kept no trace");
    assert_eq!(broken.number, 3, "{broken}");
    assert!(broken.detail.contains("characters heard"), "{broken}");
}

#[test]
fn a_core_restarted_from_a_snapshot_older_than_the_mute_breaks_invariant_9() {
    let mut world = untraced();
    let stale = world.snapshot();
    step(&mut world, Input::User(UserInput::SetMute(true)));
    world.restart_core_from(stale);
    let restarted = world.now_ms();
    // The new core holds no mute, so its first step leaves the new device capturing.
    step(&mut world, Input::Playback(PlaybackEvent::DeviceChanged));
    let broken = broken_within(&mut world, 2 * CALLBACK_MS).expect("capture stays on");
    assert_eq!(broken.number, 9, "{broken}");
    assert!(broken.detail.contains(&format!("mute since {restarted} ms")), "{broken}");
}

#[test]
fn a_core_restarted_muted_turns_the_microphone_off_on_its_first_step() {
    let mut world = untraced();
    step(&mut world, Input::User(UserInput::SetMute(true)));
    assert!(!world.device().capture(), "muted");
    world.restart_core();
    assert!(world.device().capture(), "the new process's device captures");
    step(&mut world, Input::Playback(PlaybackEvent::DeviceChanged));
    assert!(!world.device().capture(), "the new core's first step turned capture off");
    settle(&mut world, MEMORY_SAMPLE_MS + LOAD_MS);
    assert!(!world.device().capture(), "and it stays off");
}

#[test]
fn a_seeded_run_paces_barge_in_windows_32_ms_apart() {
    let heavy = Profile::load("barge-in-heavy").unwrap();
    let report = run_seed(&heavy, 1, Some(1_000)).unwrap();
    assert!(report.passed(), "{}\n{:?}", report.log, report.failure);
    // Each run of windows follows the speech start it belongs to.
    let mut runs: Vec<Vec<(u64, u8)>> = Vec::new();
    for record in &report.inputs {
        if let Input::Voice(VoiceEvent::SpeechStarted { .. }) = record.input {
            runs.push(Vec::new());
        } else if let Input::Voice(VoiceEvent::BargeInWindow { window, .. }) = record.input {
            let at = record.mono.0 / 1_000_000;
            runs.last_mut().expect("a speech start first").push((at, window));
        }
    }
    for run in &runs {
        for pair in run.windows(2) {
            let ((before, last), (at, window)) = (pair[0], pair[1]);
            assert_eq!(at - before, WINDOW_MS, "a run's windows come 32 ms apart: {run:?}");
            assert_eq!(window, last.wrapping_add(1), "and count on by one: {run:?}");
        }
    }
    let longest = runs.iter().map(Vec::len).max().unwrap_or(0);
    assert!(longest >= 3, "speech over Eileen long enough to pause her: {runs:?}");
}
