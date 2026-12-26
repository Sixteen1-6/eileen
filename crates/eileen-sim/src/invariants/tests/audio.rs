//! Invariants 2, 3 and 9 on hand-built audio traces that break them, and on ones that keep them.

use eileen_contracts::bus::{BusEvent, SpeakCause};
use eileen_contracts::core_io::{
    ActivityEvent, AudioCmd, Earcon, Effect, Input, PlaybackEvent, UserInput,
};
use eileen_contracts::harness::{BrainCmd, BrainSlot};
use eileen_contracts::hud::{HudInput, MuteSeen};
use eileen_contracts::ids::{PressId, SpeakId, TurnId};
use eileen_contracts::jobs::TurnAuthority;
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};

use super::super::{
    AudioEvent, AudioRecord, HEARD_MARKER, Handed, barge_in_pauses_in_time,
    heard_prefix_matches_playback, nothing_sounds_while_muted,
};

const S: SpeakId = SpeakId::from_parts(1, 1);

fn effect(at_ms: u64, effect: Effect) -> AudioRecord {
    AudioRecord { at_ms, event: AudioEvent::Effect(effect) }
}

fn input(at_ms: u64, input: Input) -> AudioRecord {
    AudioRecord { at_ms, event: AudioEvent::Input(input) }
}

fn audio(at_ms: u64, cmd: AudioCmd) -> AudioRecord {
    effect(at_ms, Effect::Audio(cmd))
}

fn speaking(at_ms: u64) -> AudioRecord {
    let text = "One two three. Four five.".to_owned();
    effect(at_ms, Effect::Emit(BusEvent::Speaking { speak: S, cause: SpeakCause::Reply, text }))
}

fn stopped(at_ms: u64, heard_chars: u32, interrupted: bool) -> AudioRecord {
    let event = BusEvent::SpeakingStopped { speak: S, heard_chars, interrupted, resumed: false };
    effect(at_ms, Effect::Emit(event))
}

fn window(at_ms: u64, window: u8) -> AudioRecord {
    input(at_ms, Input::Voice(VoiceEvent::BargeInWindow { speak: S, window, prob_pct: 90 }))
}

/// A callback at `at_ms` that hands `samples` of clause `clause`, or nothing for 0.
fn callback(at_ms: u64, clause: u16, samples: u32) -> AudioRecord {
    let handed = if samples == 0 { Vec::new() } else { vec![Handed { speak: S, clause, samples }] };
    AudioRecord { at_ms, event: AudioEvent::Callback(handed) }
}

/// Whether `record` is the effect `cmd`.
fn is(record: &AudioRecord, cmd: &AudioCmd) -> bool {
    matches!(&record.event, AudioEvent::Effect(Effect::Audio(found)) if found == cmd)
}

/// Eileen speaks; three windows at the speech process's pace duck at the first and pause at
/// the third, and the callback after the pause plays nothing.
fn paused_in_time() -> Vec<AudioRecord> {
    vec![
        speaking(0),
        callback(10, 0, 240),
        window(32, 1),
        audio(32, AudioCmd::Duck { db: -20 }),
        callback(40, 0, 240),
        window(64, 2),
        callback(70, 0, 240),
        window(96, 3),
        audio(96, AudioCmd::Pause { speak: S }),
        callback(100, 0, 0),
    ]
}

#[test]
fn invariant_2_holds_for_a_duck_a_pause_in_time_and_a_resume() {
    let mut trace = paused_in_time();
    trace.extend([
        audio(400, AudioCmd::Resume { speak: S }),
        audio(400, AudioCmd::Unduck),
        callback(410, 0, 240),
    ]);
    assert_eq!(barge_in_pauses_in_time(&trace, 410), Ok(()), "{trace:?}");
}

#[test]
fn invariant_2_fails_on_a_window_not_ducked_by_the_next_callback() {
    let trace = vec![speaking(0), window(32, 1), callback(40, 0, 240)];
    let error = barge_in_pauses_in_time(&trace, 40).unwrap_err();
    assert_eq!(error.number, 2, "{error}");
    assert!(error.detail.contains("not ducked"), "{error}");
}

#[test]
fn invariant_2_fails_on_a_third_window_not_paused_by_the_next_callback() {
    let mut trace = paused_in_time();
    trace.retain(|record| !is(record, &AudioCmd::Pause { speak: S }));
    let error = barge_in_pauses_in_time(&trace, 100).unwrap_err();
    assert!(error.detail.contains("not paused"), "{error}");
}

#[test]
fn invariant_2_fails_when_silence_comes_more_than_150_ms_after_the_onset() {
    let trace = vec![
        speaking(0),
        window(32, 1),
        audio(32, AudioCmd::Duck { db: -20 }),
        window(64, 2),
        window(96, 3),
        audio(96, AudioCmd::Pause { speak: S }),
        callback(200, 0, 0),
    ];
    let error = barge_in_pauses_in_time(&trace, 200).unwrap_err();
    assert!(error.detail.contains("fell silent at 200 ms, 200 ms later"), "{error}");
}

#[test]
fn invariant_2_measures_the_onset_from_speech_started_when_the_windows_lag() {
    let started = input(
        10,
        Input::Voice(VoiceEvent::SpeechStarted {
            turn: TurnId::from_parts(2, 2),
            source: 0,
            replayed: false,
            frame: 0,
        }),
    );
    let lagging = |silent_at: u64| {
        vec![
            speaking(0),
            started.clone(),
            window(80, 1),
            audio(80, AudioCmd::Duck { db: -20 }),
            window(112, 2),
            window(144, 3),
            audio(144, AudioCmd::Pause { speak: S }),
            callback(silent_at, 0, 0),
        ]
    };
    assert_eq!(barge_in_pauses_in_time(&lagging(160), 160), Ok(()), "150 ms after the onset");
    let error = barge_in_pauses_in_time(&lagging(170), 170).unwrap_err();
    assert!(error.detail.contains("began over Eileen at 10 ms"), "not the first window: {error}");
    assert!(error.detail.contains("160 ms later"), "{error}");
}

#[test]
fn invariant_2_fails_on_playback_while_paused() {
    let mut trace = paused_in_time();
    trace.push(callback(110, 0, 240));
    let error = barge_in_pauses_in_time(&trace, 110).unwrap_err();
    assert!(error.detail.contains("still played"), "{error}");
}

#[test]
fn invariant_2_fails_on_a_pause_left_undecided_past_600_ms() {
    let trace = paused_in_time();
    assert_eq!(barge_in_pauses_in_time(&trace, 696), Ok(()), "600 ms after the pause: in time");
    let error = barge_in_pauses_in_time(&trace, 697).unwrap_err();
    assert!(error.detail.contains("neither resumed nor stopped"), "{error}");
}

#[test]
fn invariant_2_fails_on_a_pause_resolved_after_600_ms() {
    let resumed_at = |at_ms: u64| {
        let mut trace = paused_in_time();
        trace.extend([audio(at_ms, AudioCmd::Resume { speak: S }), audio(at_ms, AudioCmd::Unduck)]);
        trace
    };
    assert_eq!(barge_in_pauses_in_time(&resumed_at(696), 5_000), Ok(()), "resumed in time");
    let error = barge_in_pauses_in_time(&resumed_at(697), 5_000).unwrap_err();
    assert_eq!(error.number, 2, "{error}");
    assert!(error.detail.contains("paused at 96 ms"), "{error}");
    assert!(error.detail.contains("still paused at 697 ms"), "judged at the resume: {error}");
}

/// Two clauses of 1,000 samples each: the first played in full, then half of the second.
fn interrupted_halfway() -> Vec<AudioRecord> {
    let clauses = vec!["One two three.".to_owned(), "Four five.".to_owned()];
    let whole_line = clauses.join(" ");
    let speak = SpeechCmd::Speak { speak: S, voice: String::new(), clauses, whole_line };
    let ready = |clause: u16, chars: u32| {
        input(0, Input::Voice(VoiceEvent::ClauseReady { speak: S, clause, chars, samples: 1_000 }))
    };
    vec![
        speaking(0),
        effect(0, Effect::Speech(speak)),
        ready(0, 14),
        ready(1, 10),
        callback(10, 0, 1_000),
        callback(20, 1, 500),
    ]
}

fn brain_turn(at_ms: u64, heard: Option<&str>) -> AudioRecord {
    let message = match heard {
        Some(heard) => format!("[heard] what about rivers\n        {HEARD_MARKER}{heard}\""),
        None => "[heard] what about rivers".to_owned(),
    };
    let turn = TurnId::from_parts(2, 2);
    let (slot, authority) = (BrainSlot::Primary, TurnAuthority::Addressed);
    effect(at_ms, Effect::Brain(BrainCmd::Turn { slot, turn, message, authority }))
}

#[test]
fn invariant_3_holds_when_the_brain_is_told_the_played_prefix() {
    let mut trace = interrupted_halfway();
    trace.extend([stopped(30, 19, true), brain_turn(30, Some("One two three. Four"))]);
    assert_eq!(heard_prefix_matches_playback(&trace), Ok(()), "{trace:?}");
}

#[test]
fn invariant_3_fails_when_the_brain_is_told_more_than_was_played() {
    let mut trace = interrupted_halfway();
    trace.extend([stopped(30, 19, true), brain_turn(30, Some("One two three. Four five."))]);
    let error = heard_prefix_matches_playback(&trace).unwrap_err();
    assert_eq!(error.number, 3, "{error}");
    assert!(error.detail.contains("One two three. Four five."), "{error}");
}

#[test]
fn invariant_3_fails_when_the_stop_counts_other_characters() {
    let mut trace = interrupted_halfway();
    trace.push(stopped(30, 24, true));
    let error = heard_prefix_matches_playback(&trace).unwrap_err();
    assert!(error.detail.contains("24 characters heard"), "{error}");
}

/// A device that is gone never says where it stopped, so what it reported last is the least that
/// counts as heard, and the samples it was given are the most.
#[test]
fn invariant_3_takes_what_a_lost_device_reported_last() {
    let lost_after = |samples_played: u32| {
        let mut trace = interrupted_halfway();
        let played = PlaybackEvent::Played { speak: S, clause: 1, samples_played };
        trace.extend(
            [played, PlaybackEvent::Stalled].map(|event| input(25, Input::Playback(event))),
        );
        trace
    };
    let ended = |mut trace: Vec<AudioRecord>, heard_chars: u32, told: &str| {
        trace.extend([stopped(125, heard_chars, true), brain_turn(125, Some(told))]);
        heard_prefix_matches_playback(&trace).map_err(|error| error.detail)
    };
    // 200 of the 1,000 samples of "Four five." were reported, and 500 were handed over.
    assert_eq!(ended(lost_after(200), 17, "One two three. Fo"), Ok(()), "the last report");
    assert_eq!(ended(lost_after(200), 19, "One two three. Four"), Ok(()), "all it was given");
    let error = ended(lost_after(200), 16, "One two three. F").unwrap_err();
    assert!(error.contains("16 characters heard"), "less than it reported: {error}");
    let error = ended(lost_after(200), 20, "One two three. Four").unwrap_err();
    assert!(error.contains("20 characters heard"), "more than it was given: {error}");
    let error = ended(lost_after(200), 17, "One two three. Four").unwrap_err();
    assert!(error.contains("One two three. Fo"), "the brain is told the same: {error}");
    // A device that is there says where it stopped, also after another was lost.
    let mut after = lost_after(200);
    after.extend([stopped(125, 17, true), brain_turn(125, Some("One two three. Fo"))]);
    for before in [Vec::new(), after] {
        let mut there = [before, interrupted_halfway()].concat();
        let played = PlaybackEvent::Played { speak: S, clause: 1, samples_played: 200 };
        there.push(input(25, Input::Playback(played)));
        let error = ended(there, 17, "One two three. Fo").unwrap_err();
        assert!(error.contains("17 characters heard"), "{error}");
    }
}

#[test]
fn invariant_3_fails_when_the_brain_is_told_of_an_interruption_that_did_not_happen() {
    let mut trace = interrupted_halfway();
    trace.extend([stopped(30, 25, false), brain_turn(30, Some("One two three."))]);
    let error = heard_prefix_matches_playback(&trace).unwrap_err();
    assert!(error.detail.contains("carry None"), "{error}");
}

/// The user mutes, and the core answers the way the turn-taking machine does: the earcon,
/// capture off, then the change.
fn muted() -> Vec<AudioRecord> {
    vec![
        input(0, Input::User(UserInput::SetMute(true))),
        audio(0, AudioCmd::Earcon(Earcon::Muted)),
        audio(0, AudioCmd::SetCapture(false)),
        effect(0, Effect::Emit(BusEvent::MuteChanged { muted: true })),
        callback(10, 0, 0),
    ]
}

/// The user unmutes at `at_ms`: capture on, the change, then its earcon.
fn unmuted(at_ms: u64) -> Vec<AudioRecord> {
    vec![
        input(at_ms, Input::User(UserInput::SetMute(false))),
        audio(at_ms, AudioCmd::SetCapture(true)),
        effect(at_ms, Effect::Emit(BusEvent::MuteChanged { muted: false })),
        audio(at_ms, AudioCmd::Earcon(Earcon::Unmuted)),
    ]
}

#[test]
fn invariant_9_holds_for_a_mute_and_an_unmute_with_their_earcons() {
    let mut trace = muted();
    trace.extend(unmuted(20));
    trace.extend([speaking(20), callback(30, 0, 240)]);
    assert_eq!(quiet(&trace), Ok(()), "{trace:?}");
}

#[test]
fn invariant_9_fails_on_a_mute_or_unmute_earcon_inside_the_mute() {
    let mut stray = muted();
    stray.push(audio(20, AudioCmd::Earcon(Earcon::Muted)));
    let error = quiet(&stray).unwrap_err();
    assert!(error.detail.contains("Muted earcon"), "{error}");
    let mut early = muted();
    let mut unmute = unmuted(20);
    unmute.swap(2, 3);
    early.extend(unmute);
    let error = quiet(&early).unwrap_err();
    assert!(error.detail.contains("Unmuted earcon played at 20 ms"), "before the change: {error}");
}

#[test]
fn invariant_9_fails_when_a_mute_asked_for_leaves_capture_on_past_one_frame() {
    let ignored = vec![input(0, Input::User(UserInput::SetMute(true))), callback(10, 0, 0)];
    assert_eq!(quiet(&ignored), Ok(()), "one frame later: in time");
    let mut late = ignored;
    late.push(callback(20, 0, 0));
    let error = quiet(&late).unwrap_err();
    assert_eq!(error.number, 9, "{error}");
    assert!(
        error.detail.contains("for the user's mute since 0 ms, was still on at 20 ms"),
        "{error}"
    );
}

#[test]
fn invariant_9_fails_on_samples_after_a_mute_the_core_never_announced() {
    let trace = vec![
        speaking(0),
        input(5, Input::User(UserInput::SetMute(true))),
        audio(5, AudioCmd::SetCapture(false)),
        callback(10, 0, 240),
    ];
    let error = quiet(&trace).unwrap_err();
    assert!(error.detail.contains("240 samples"), "{error}");
}

#[test]
fn invariant_9_fails_when_capture_is_left_on_past_the_next_callback() {
    let mut trace = muted();
    trace.retain(|record| !is(record, &AudioCmd::SetCapture(false)));
    let error = quiet(&trace).unwrap_err();
    assert_eq!(error.number, 9, "{error}");
    assert!(error.detail.contains("still captured"), "{error}");
}

#[test]
fn invariant_9_fails_on_speech_or_an_earcon_while_muted() {
    let mut speech = muted();
    speech.push(speaking(20));
    let error = quiet(&speech).unwrap_err();
    assert!(error.detail.contains("began at 20 ms while muted"), "{error}");
    let mut earcon = muted();
    earcon.push(audio(20, AudioCmd::Earcon(Earcon::Routed)));
    let error = quiet(&earcon).unwrap_err();
    assert!(error.detail.contains("Routed earcon"), "{error}");
}

#[test]
fn invariant_9_fails_on_samples_played_while_another_app_uses_the_microphone() {
    let trace = vec![
        input(0, Input::Activity(ActivityEvent::MicInUseElsewhere(true))),
        callback(10, 0, 240),
    ];
    let error = quiet(&trace).unwrap_err();
    assert!(error.detail.contains("another app used the microphone"), "{error}");
}

/// A mute press at `at_ms` that saw the mute numbered `epoch`.
fn press(at_ms: u64, epoch: u64) -> AudioRecord {
    let seen = Some(MuteSeen { muted: true, epoch });
    input(at_ms, Input::User(UserInput::MutePress { press: PressId(1), seen }))
}

/// A click on the HUD's "Muted" at `at_ms`, which showed the mute numbered `epoch`.
fn click(at_ms: u64, epoch: u64, physical: bool) -> AudioRecord {
    input(at_ms, Input::User(UserInput::Hud { input: HudInput::Unmute { epoch }, physical }))
}

/// The core answers a press with an unmute at `at_ms`.
fn unmutes(at_ms: u64) -> Vec<AudioRecord> {
    let mut answer = unmuted(at_ms);
    answer.remove(0);
    answer
}

#[test]
fn invariant_9_holds_when_a_press_unmutes_the_very_mute_it_saw() {
    let mut trace = muted();
    trace.push(press(20, 1));
    trace.extend(unmutes(20));
    trace.push(callback(30, 0, 0));
    assert_eq!(quiet(&trace), Ok(()), "the first mute is number 1: {trace:?}");
}

#[test]
fn invariant_9_fails_when_a_press_that_saw_another_mute_turns_capture_on() {
    let mut trace = muted();
    trace.extend(unmuted(20));
    trace.extend(muted().into_iter().map(|record| AudioRecord { at_ms: 30, ..record }));
    trace.push(press(40, 1));
    let kept = trace.clone();
    assert_eq!(quiet(&kept), Ok(()), "a press that saw mute 1 of a core at 3 mutes, as it is");
    trace.extend(unmutes(40));
    let error = quiet(&trace).unwrap_err();
    assert!(error.detail.contains("did not see this mute turned capture on at 40 ms"), "{error}");
}

#[test]
fn invariant_9_fails_when_a_stale_press_leaves_capture_on() {
    let mut trace = muted();
    trace.extend(unmuted(20));
    trace.extend([press(30, 1), callback(40, 0, 0), callback(50, 0, 0)]);
    let error = quiet(&trace).unwrap_err();
    assert!(error.detail.contains("for the user's mute since 30 ms"), "it mutes: {error}");
}

#[test]
fn invariant_9_lets_only_a_hand_s_click_end_the_mute_it_names() {
    let mut trace = muted();
    trace.push(click(20, 1, true));
    trace.extend(unmutes(20));
    trace.push(callback(30, 0, 0));
    assert_eq!(quiet(&trace), Ok(()), "the first mute is number 1: {trace:?}");
    for (epoch, physical) in [(1, false), (2, true)] {
        let mut trace = muted();
        trace.push(click(20, epoch, physical));
        trace.push(callback(30, 0, 0));
        assert_eq!(quiet(&trace), Ok(()), "it changes nothing: {trace:?}");
        trace.truncate(trace.len() - 1);
        trace.extend(unmutes(20));
        let error = quiet(&trace).unwrap_err();
        assert!(error.detail.contains("turned capture on at 20 ms"), "{physical}: {error}");
    }
}

#[test]
fn invariant_9_fails_when_a_click_on_the_mic_button_leaves_capture_on() {
    let mute = UserInput::Hud { input: HudInput::Mute, physical: false };
    let trace = [input(30, Input::User(mute)), callback(40, 0, 0), callback(50, 0, 0)];
    let error = quiet(&trace).unwrap_err();
    assert!(error.detail.contains("for the user's mute since 30 ms"), "it mutes: {error}");
}

#[test]
fn invariant_9_owes_no_capture_off_for_a_click_that_came_too_late() {
    let trace = [click(30, 1, true), callback(40, 0, 0), callback(500, 0, 0)];
    assert_eq!(quiet(&trace), Ok(()), "the microphone listens, as the click asked");
}

/// Invariant 9 over `trace`, ending at its last record.
fn quiet(trace: &[AudioRecord]) -> Result<(), super::super::Violation> {
    nothing_sounds_while_muted(trace, trace.last().map_or(0, |record| record.at_ms))
}
