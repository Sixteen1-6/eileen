//! The speech process's life through `Core::step`: the start on the first step, the 120 s load
//! deadline, the 5 s heartbeat deadline, a crash, the backoff and its reset, the wait for a
//! killed process's exit, the turn open when speech went down, and replies on the HUD while
//! speech is down or the microphone is muted, with the HUD line's limit.

use eileen_contracts::bus::{BusEvent, UserError, UserErrorKind};
use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{Effect, Input, PlaybackEvent, TimerId, UserInput};
use eileen_contracts::hud::{HudStateLine, MAX_LINE_BYTES, MicState};
use eileen_contracts::ids::{MonoTime, TurnId};
use eileen_contracts::speech::{EXIT_LIBRARY_MISSING, EXIT_MODELS_MISSING, VoiceEvent, VoiceLoss};

use super::{
    Harness, ask_brain, brain_turn, delta, done, end_of_turn, events, ports, ready, speech, spoken,
    typed,
};
use crate::hud::LINE_MAX_BYTES;
use crate::turn::Phase;
use crate::{Core, CoreConfig};

const START: Effect = Effect::Sidecar(SidecarId::Speech, SidecarCmd::Start);
const RESTART: Effect = Effect::Sidecar(SidecarId::Speech, SidecarCmd::Restart);
const KILL: Effect = Effect::Sidecar(SidecarId::Speech, SidecarCmd::HangDumpThenKill);

/// The timer set in `effects` for `at_ms` of virtual time.
pub(super) fn timer_at(effects: &[Effect], at_ms: u64) -> Option<TimerId> {
    effects.iter().find_map(|effect| {
        if let Effect::SetTimer { id, at } = effect
            && *at == MonoTime(at_ms * 1_000_000)
        {
            Some(*id)
        } else {
            None
        }
    })
}

/// Lets time pass to `at_ms` and fires the timer `id`.
pub(super) fn fire(h: &mut Harness, id: TimerId, at_ms: u64) -> Vec<Effect> {
    h.now_ms = at_ms;
    h.step(Input::Timer(id))
}

/// Lets `limit_ms` pass from `since_ms`, when the core last heard of a process, with no word from
/// it, and returns what the core does at the end. `effects` are those that set its timer.
pub(super) fn silent(
    h: &mut Harness,
    effects: &[Effect],
    since_ms: u64,
    limit_ms: u64,
) -> Vec<Effect> {
    let (half, end) = (since_ms + limit_ms / 2, since_ms + limit_ms);
    let first = timer_at(effects, half).expect("a look after half of the time");
    let effects = fire(h, first, half);
    let second = timer_at(&effects, end).expect("and one at the end");
    assert_eq!(effects.len(), 1, "nothing else before that: {effects:?}");
    fire(h, second, end)
}

pub(super) const fn exited() -> Input {
    speech(SidecarEvent::Exited { code: Some(1) })
}

/// A harness whose speech process went `Ready` at 1 s, and what the core did then.
fn up() -> (Harness, Vec<Effect>) {
    let mut h = Harness::booting(CoreConfig::default(), Vec::new());
    h.step(Input::User(UserInput::SetMute(false)));
    let effects = h.step(speech(ready()));
    (h, effects)
}

/// The same, and then it hung: it is killed at 6 s, with the effects of that.
fn hung() -> (Harness, Vec<Effect>) {
    let (mut h, effects) = up();
    let effects = silent(&mut h, &effects, 1_000, 5_000);
    assert_eq!(effects.first(), Some(&KILL), "5 s with no heartbeat: {effects:?}");
    (h, effects)
}

#[test]
fn the_first_step_starts_speech_and_the_hud_says_loading() {
    let mut h = Harness::booting(CoreConfig::default(), Vec::new());
    let effects = h.step(Input::User(UserInput::SetMute(false)));
    assert_eq!(effects.first(), Some(&START), "`Start` first, whatever the input: {effects:?}");
    assert!(timer_at(&effects, 61_000).is_some(), "looked at after half of 120 s: {effects:?}");
    assert_eq!(h.mic(), Some(&MicState::LoadingSpeech), "the HUD says loading");
    let effects = h.step(typed("what time is it"));
    assert!(!effects.contains(&START), "started once");
    assert!(spoken(&effects).is_empty(), "nothing is spoken before `Ready`: {effects:?}");
    assert!(h.hud_line().is_some_and(|line| line.starts_with("It's ")), "{:?}", h.hud_line());
    h.step(speech(SidecarEvent::Heartbeat));
    assert_eq!(h.mic(), Some(&MicState::LoadingSpeech), "a heartbeat is no `Ready`");
    h.step(speech(ready()));
    assert_eq!(h.mic(), Some(&MicState::Listening), "listening once ready");
}

#[test]
fn no_ready_within_120_s_dumps_kills_and_restarts_after_a_second() {
    let mut h = Harness::booting(CoreConfig::default(), Vec::new());
    let effects = h.step(Input::User(UserInput::SetMute(false)));
    let effects = silent(&mut h, &effects, 1_000, 120_000);
    assert_eq!(effects.first(), Some(&KILL), "hang-dumped and killed: {effects:?}");
    assert!(!effects.contains(&RESTART), "not restarted at once");
    let restart = timer_at(&effects, 122_000).expect("the first backoff step is 1 s");
    assert_eq!(h.mic(), Some(&MicState::SpeechRestarting), "the HUD says restarting");
    // The killed process's exit is the core's own doing.
    let effects = h.step(exited());
    assert!(effects.is_empty(), "nothing more for the exit of a killed process: {effects:?}");
    let effects = fire(&mut h, restart, 122_000);
    assert_eq!(effects.first(), Some(&RESTART), "{effects:?}");
    assert!(
        events(&effects).iter().any(|e| matches!(
            e,
            BusEvent::SidecarRestarted { which: SidecarId::Speech, reason } if reason == "not ready within 120 s"
        )),
        "{effects:?}"
    );
    let effects = silent(&mut h, &effects, 122_000, 120_000);
    assert_eq!(effects.first(), Some(&KILL), "120 s again: {effects:?}");
}

#[test]
fn a_heartbeat_five_seconds_late_dumps_kills_and_restarts() {
    let (mut h, effects) = up();
    let look = timer_at(&effects, 3_500).expect("a look after half of the time");
    for second in 2..=3 {
        h.now_ms = second * 1_000;
        let effects = h.step(speech(SidecarEvent::Heartbeat));
        assert!(effects.is_empty(), "a heartbeat sets no timer: {effects:?}");
    }
    let effects = fire(&mut h, look, 3_500);
    let effects = silent(&mut h, &effects, 3_000, 5_000);
    assert_eq!(effects.first(), Some(&KILL), "5 s after the last heartbeat: {effects:?}");
    assert!(timer_at(&effects, 9_000).is_some(), "restarted after 1 s: {effects:?}");
    assert_eq!(h.mic(), Some(&MicState::SpeechRestarting));
}

#[test]
fn an_exit_restarts_without_a_dump() {
    let (mut h, _) = up();
    h.now_ms = 3_000;
    let effects = h.step(exited());
    assert!(!effects.contains(&KILL), "no dump for a process that exited: {effects:?}");
    let restart = timer_at(&effects, 4_000).expect("restarted after 1 s");
    let effects = fire(&mut h, restart, 4_000);
    assert_eq!(effects.first(), Some(&RESTART), "{effects:?}");
    h.step(speech(ready()));
    assert_eq!(h.mic(), Some(&MicState::Listening), "back");
}

/// Code 4 is a missing model, 5 a missing ONNX Runtime. An unknown code and an end by a signal,
/// which has none, say only that the process ended.
#[test]
fn a_speech_process_without_its_models_says_so_when_it_starts_again() {
    for (code, why) in [
        (Some(i32::from(EXIT_MODELS_MISSING)), "speech models missing"),
        (Some(i32::from(EXIT_LIBRARY_MISSING)), "ONNX Runtime missing"),
        (Some(1), "exited"),
        (Some(256 + i32::from(EXIT_MODELS_MISSING)), "exited"),
        (None, "exited"),
    ] {
        let mut h = Harness::booting(CoreConfig::default(), Vec::new());
        h.step(Input::User(UserInput::SetMute(false)));
        let effects = h.step(speech(SidecarEvent::Exited { code }));
        let restart = timer_at(&effects, h.now_ms + 1_000).expect("restarted after 1 s");
        let at = h.now_ms + 1_000;
        let effects = fire(&mut h, restart, at);
        let told: Vec<_> = events(&effects)
            .into_iter()
            .filter_map(|event| {
                if let BusEvent::SidecarRestarted { which: SidecarId::Speech, reason } = event {
                    Some(reason)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(told, [why], "{code:?}");
    }
}

/// The sentences of the errors about the voice in `effects`.
fn voice_errors(effects: &[Effect]) -> Vec<&str> {
    fn of_the_voice(event: &BusEvent) -> Option<&str> {
        let BusEvent::UserError(UserError { kind, sentence, fix }) = event else { return None };
        assert_eq!(*fix, None, "the sentence names what to run");
        (*kind == UserErrorKind::VoiceLost).then_some(sentence.as_str())
    }
    events(effects).into_iter().filter_map(of_the_voice).collect()
}

/// The speech process says it once in its life, so the core does too. The next process says it
/// again if it has no voice either; of one that has its voice there is nothing to say.
#[test]
fn a_speech_process_without_its_voice_is_told_once_and_after_a_restart_only_if_it_says_so() {
    for (why, says) in [
        (VoiceLoss::FilesMissing, "run `eileen-speech setup`"),
        (VoiceLoss::NotLoaded, "run `eileen-speech setup`"),
        (VoiceLoss::Stopped, "I load it again by myself"),
    ] {
        let lost = || Input::Voice(VoiceEvent::VoiceLost { why });
        let (mut h, _) = up();
        let effects = h.step(lost());
        let told = voice_errors(&effects);
        assert!(told.len() == 1 && told[0].contains(says), "{why:?}: {told:?}");
        assert!(!told[0].contains(['/', '\\']), "no path: {told:?}");
        assert_eq!(h.mic(), Some(&MicState::Listening), "{why:?}: she hears as before");
        let effects = h.step(typed("what time is it"));
        assert_eq!(voice_errors(&effects), [""; 0], "{why:?}: not at a reply");

        for again in [false, true] {
            let effects = h.step(exited());
            let at = h.now_ms + 1_000 * (1 + u64::from(again));
            let restart = timer_at(&effects, at).expect("restarted after a backoff step");
            let mut effects = fire(&mut h, restart, at);
            effects.extend(h.step(speech(ready())));
            assert_eq!(voice_errors(&effects), [""; 0], "{why:?}: the next one may have a voice");
            if again {
                assert_eq!(voice_errors(&h.step(lost())).len(), 1, "{why:?}: it has none either");
            }
        }
    }
}

#[test]
fn the_backoff_doubles_and_starts_over_after_a_minute_up() {
    let (mut h, _) = up();
    let mut steps = Vec::new();
    for _ in 0..4 {
        let down = h.now_ms;
        let effects = h.step(exited());
        let (id, at) = effects
            .iter()
            .find_map(|e| {
                if let Effect::SetTimer { id, at } = e
                    && at.0 > down * 1_000_000
                {
                    Some((*id, *at))
                } else {
                    None
                }
            })
            .expect("a restart timer");
        let at_ms = at.0 / 1_000_000;
        steps.push((at_ms - down) / 1_000);
        fire(&mut h, id, at_ms);
        h.step(speech(ready()));
    }
    assert_eq!(steps, [1, 2, 4, 8], "1 s, doubling");
    h.now_ms += 60_000;
    let down = h.now_ms;
    let effects = h.step(exited());
    assert!(timer_at(&effects, down + 1_000).is_some(), "a minute up resets it: {effects:?}");
}

#[test]
fn a_reply_while_speech_is_down_goes_to_the_hud() {
    let (mut h, _) = up();
    h.step(exited());
    let effects = h.step(typed("what time is it"));
    assert!(spoken(&effects).is_empty(), "not spoken: {effects:?}");
    assert!(h.hud_line().is_some_and(|line| line.starts_with("It's ")), "{:?}", h.hud_line());
    let effects = h.step(typed("tell me about rivers"));
    let (turn, _) = brain_turn(&effects).expect("the brain is asked");
    let effects = h.step(delta(turn, "Rivers carry water to the sea. They shape "));
    assert!(spoken(&effects).is_empty(), "not spoken: {effects:?}");
    assert_eq!(h.hud_line(), Some("Rivers carry water to the sea."), "a new line");
    h.step(delta(turn, "valleys."));
    h.step(done(turn));
    assert_eq!(
        h.hud_line(),
        Some("Rivers carry water to the sea. They shape valleys."),
        "the rest is added to it"
    );
}

#[test]
fn a_typed_request_while_muted_is_answered_on_the_hud() {
    let (mut h, _) = up();
    h.step(Input::User(UserInput::SetMute(true)));
    assert_eq!(h.mic(), Some(&MicState::Muted));
    let effects = h.step(typed("what time is it"));
    assert!(spoken(&effects).is_empty(), "nothing spoken while muted: {effects:?}");
    assert!(h.hud_line().is_some_and(|line| line.starts_with("It's ")), "{:?}", h.hud_line());
    h.step(Input::User(UserInput::SetMute(false)));
    let effects = h.say("Eileen, what time is it?");
    assert_eq!(spoken(&effects).len(), 1, "spoken again once unmuted: {effects:?}");
    assert_eq!(h.hud_line(), None, "and the line is cleared");
}

#[test]
fn a_muted_fast_reply_stays_on_the_hud_when_the_previous_stop_arrives() {
    let (mut h, _) = up();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let (speak, _) = spoken(&h.step(delta(turn, "Rivers carry water to the sea. They "))).remove(0);
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 900 }));
    h.step(Input::User(UserInput::SetMute(true)));
    let effects = h.step(typed("what time is it"));
    assert!(spoken(&effects).is_empty(), "the muted reply was spoken: {effects:?}");
    let time = h.hud_line().expect("the time is shown at once").to_owned();
    assert!(time.starts_with("It's "), "{time}");
    h.step(Input::User(UserInput::SetMute(false)));
    let effects =
        h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 450 }));
    assert!(spoken(&effects).is_empty(), "unmuting cannot replay the answer: {effects:?}");
    assert_eq!(h.hud_line(), Some(time.as_str()), "the older reply cannot replace the time");
}

#[test]
fn what_speech_had_not_synthesized_goes_to_the_hud_and_the_open_turn_is_dropped() {
    let (mut h, _) = up();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let effects = h.step(delta(turn, "Rivers carry water to the sea. They shape valleys. "));
    let (speak, _) = spoken(&effects).remove(0);
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 900 }));
    let open = TurnId::from_parts(5, 5);
    h.step(Input::Voice(VoiceEvent::SpeechStarted {
        turn: open,
        source: 0,
        replayed: false,
        frame: 0,
    }));
    let effects = h.step(exited());
    assert!(
        !events(&effects).iter().any(|e| matches!(e, BusEvent::SpeakingStopped { .. })),
        "the synthesized clause still plays: {effects:?}"
    );
    assert_eq!(h.hud_line(), Some("They shape valleys."), "the rest is on the HUD");
    h.step(delta(turn, "And they feed lakes."));
    h.step(done(turn));
    assert_eq!(
        h.hud_line(),
        Some("They shape valleys. And they feed lakes."),
        "the rest of the reply follows it"
    );
    let effects = h.step(Input::Playback(PlaybackEvent::Drained { speak }));
    assert!(
        events(&effects).iter().any(|e| matches!(
            e,
            BusEvent::SpeakingStopped { speak: s, interrupted: false, .. } if *s == speak
        )),
        "it ends once played: {effects:?}"
    );
    assert_eq!(h.core.turns().phase(), Phase::Idle, "the open turn was dropped, not left open");
}

#[test]
fn a_reply_the_speech_process_made_no_clause_of_goes_to_the_hud() {
    let (mut h, _) = up();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let effects = h.step(delta(turn, "Rivers carry water to the sea. They "));
    let (speak, _) = spoken(&effects).remove(0);
    let effects = h.step(Input::Voice(VoiceEvent::SpeakDone { speak }));
    assert!(
        events(&effects).iter().any(|e| matches!(
            e,
            BusEvent::SpeakingStopped { speak: s, heard_chars: 0, .. } if *s == speak
        )),
        "it ends unheard: {effects:?}"
    );
    assert_eq!(h.hud_line(), Some("Rivers carry water to the sea."), "{:?}", h.hud_line());
    let effects = h.step(delta(turn, "shape valleys."));
    assert!(spoken(&effects).is_empty(), "the rest is not spoken: {effects:?}");
    h.step(done(turn));
    assert_eq!(h.hud_line(), Some("Rivers carry water to the sea. They shape valleys."));
}

#[test]
fn an_exit_that_arrives_after_the_backoff_step_restarts_once() {
    let (mut h, effects) = hung();
    let step = timer_at(&effects, 7_000).expect("the first backoff step is 1 s");
    // The hang dump outlasts the step: the killed process has not been reported gone.
    let effects = fire(&mut h, step, 7_000);
    assert!(!effects.contains(&RESTART), "no restart before the kill's exit: {effects:?}");
    assert!(timer_at(&effects, 16_000).is_some(), "waited for at most 10 s: {effects:?}");
    h.now_ms = 9_000;
    let effects = h.step(exited());
    assert_eq!(effects.first(), Some(&RESTART), "restarted with the exit: {effects:?}");
    let effects = h.step(speech(ready()));
    assert!(!effects.contains(&RESTART), "{effects:?}");
    assert_eq!(h.mic(), Some(&MicState::Listening), "the new process is kept");
}

#[test]
fn a_kill_whose_exit_never_comes_restarts_after_10_s() {
    let (mut h, effects) = hung();
    let step = timer_at(&effects, 7_000).unwrap();
    let effects = fire(&mut h, step, 7_000);
    let wait = timer_at(&effects, 16_000).unwrap();
    let effects = fire(&mut h, wait, 16_000);
    assert_eq!(effects.first(), Some(&RESTART), "{effects:?}");
}

#[test]
fn an_exit_within_the_backoff_step_restarts_at_the_step() {
    let (mut h, effects) = hung();
    let step = timer_at(&effects, 7_000).unwrap();
    h.now_ms = 6_050;
    let effects = h.step(exited());
    assert!(effects.is_empty(), "the kill's exit changes nothing yet: {effects:?}");
    let effects = fire(&mut h, step, 7_000);
    assert_eq!(effects.first(), Some(&RESTART), "{effects:?}");
}

/// A core whose speech process never sends `Ready`, killed at the 120 s deadline `kills` times
/// in a row with no minute up between, each killed process's `Exited` reported at once but the
/// last one's; with the time of the last kill in ms and that kill's effects.
fn loads_killed(kills: u32) -> (Harness, u64, Vec<Effect>) {
    let mut h = Harness::booting(CoreConfig::default(), Vec::new());
    let mut effects = h.step(Input::User(UserInput::SetMute(false)));
    for kill in 1..=kills {
        let started_ms = h.now_ms;
        effects = silent(&mut h, &effects, started_ms, 120_000);
        assert_eq!(effects.first(), Some(&KILL), "kill {kill}: {effects:?}");
        if kill == kills {
            break;
        }
        h.step(exited());
        let step_ms = h.now_ms + (1_000_u64 << (kill - 1));
        let step = timer_at(&effects, step_ms).expect("the backoff step, doubling");
        effects = fire(&mut h, step, step_ms);
        assert_eq!(effects.first(), Some(&RESTART), "after kill {kill}: {effects:?}");
    }
    let killed_ms = h.now_ms;
    (h, killed_ms, effects)
}

#[test]
fn a_kill_whose_exit_never_comes_keeps_a_16_s_step_in_full() {
    let (mut h, killed, effects) = loads_killed(5);
    let step = timer_at(&effects, killed + 16_000).expect("the fifth kill in a row waits 16 s");
    assert!(timer_at(&effects, killed + 10_000).is_none(), "not cut to 10 s: {effects:?}");
    // A late heartbeat from the killed process, 10 s after the kill, restarts nothing.
    h.now_ms = killed + 10_000;
    let effects = h.step(speech(SidecarEvent::Heartbeat));
    assert!(!effects.contains(&RESTART), "the step still runs at 10 s: {effects:?}");
    let effects = fire(&mut h, step, killed + 16_000);
    assert_eq!(effects.first(), Some(&RESTART), "at the step, with no exit seen: {effects:?}");
}

#[test]
fn a_kill_whose_exit_never_comes_restarts_at_10_s_after_a_4_s_step() {
    let (mut h, killed, effects) = loads_killed(3);
    let step = timer_at(&effects, killed + 4_000).expect("the third kill in a row waits 4 s");
    let effects = fire(&mut h, step, killed + 4_000);
    assert!(!effects.contains(&RESTART), "no restart at 4 s before the kill's exit: {effects:?}");
    let wait = timer_at(&effects, killed + 10_000).expect("the exit is waited for up to 10 s");
    let effects = fire(&mut h, wait, killed + 10_000);
    assert_eq!(effects.first(), Some(&RESTART), "at 10 s from the kill: {effects:?}");
}

#[test]
fn a_turn_open_when_speech_went_down_is_never_routed() {
    let (mut h, _) = up();
    let open = TurnId::from_parts(5, 5);
    h.step(Input::Voice(VoiceEvent::SpeechStarted {
        turn: open,
        source: 0,
        replayed: false,
        frame: 0,
    }));
    h.step(exited());
    let late = [
        Input::Voice(VoiceEvent::SpeechStarted {
            turn: open,
            source: 0,
            replayed: false,
            frame: 0,
        }),
        Input::Voice(end_of_turn(open, "Eileen, what time is it?")),
    ];
    for input in late {
        let effects = h.step(input);
        assert!(
            !events(&effects).iter().any(|e| matches!(e, BusEvent::TurnRouted { .. })),
            "the dropped turn is not routed: {effects:?}"
        );
        assert!(brain_turn(&effects).is_none(), "{effects:?}");
    }
    assert_eq!(h.hud_line(), None, "and not answered on the HUD");
    assert_eq!(h.core.turns().phase(), Phase::Idle, "nor heard");
}

#[test]
fn muting_mid_reply_shows_the_unheard_rest_and_the_rest_of_the_reply_on_the_hud() {
    let (mut h, _) = up();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let effects = h.step(delta(turn, "Rivers carry water to the sea. They shape valleys. "));
    let (speak, _) = spoken(&effects).remove(0);
    for clause in 0..2 {
        h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause, chars: 20, samples: 900 }));
    }
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 850 }));
    h.step(Input::User(UserInput::SetMute(true)));
    let effects = h.step(delta(turn, "And they feed lakes. And they end."));
    assert!(spoken(&effects).is_empty(), "nothing spoken while muted: {effects:?}");
    // The device reached the second clause between the periodic report and the mute.
    let effects =
        h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 1, samples_played: 0 }));
    assert!(
        events(&effects).iter().any(|e| matches!(
            e,
            BusEvent::SpeakingStopped { speak: s, interrupted: true, .. } if *s == speak
        )),
        "muting stops it: {effects:?}"
    );
    assert_eq!(h.hud_line(), Some("They shape valleys. And they feed lakes."), "in order");
    h.step(done(turn));
    assert_eq!(
        h.hud_line(),
        Some("They shape valleys. And they feed lakes. And they end."),
        "the rest of the reply follows it"
    );
}

#[test]
fn a_reply_longer_than_the_hud_line_is_cut_and_sent_no_more_once_full() {
    let (mut h, _) = up();
    h.step(Input::User(UserInput::SetMute(true)));
    let effects = h.step(typed("tell me about rivers"));
    let (turn, _) = brain_turn(&effects).expect("the brain is asked");
    let clause = "Rivers carry water from the hills down to the sea, through every valley. ";
    let mut streamed = 0;
    let mut sent_when_full = None;
    while streamed <= MAX_LINE_BYTES + clause.len() {
        h.step(delta(turn, clause));
        streamed += clause.len();
        let state = h.hud.clone().expect("a HUD state");
        let line = state.speaking.clone().unwrap_or_default();
        assert!(line.len() <= LINE_MAX_BYTES, "{} bytes after {streamed}", line.len());
        let wire =
            serde_json::to_string(&HudStateLine { v: 1, seq: Some(u64::MAX), state }).unwrap();
        assert!(wire.len() < MAX_LINE_BYTES, "{} bytes on the wire", wire.len());
        if line.ends_with(" ...") && sent_when_full.is_none() {
            sent_when_full = Some(h.hud_sent);
        }
    }
    h.step(done(turn));
    assert!(sent_when_full.is_some(), "the line was cut");
    assert_eq!(Some(h.hud_sent), sent_when_full, "a full line is not sent again");
}

#[test]
fn a_core_resumed_from_a_snapshot_starts_speech_again() {
    let (h, _) = up();
    let snapshot = h.core.snapshot();
    let mut resumed = Harness::booting(CoreConfig::default(), Vec::new());
    resumed.core = Core::new(CoreConfig::default(), ports(Vec::new()), Some(snapshot));
    let effects = resumed.step(speech(SidecarEvent::Heartbeat));
    assert_eq!(effects.first(), Some(&START), "the life is not in the snapshot: {effects:?}");
    assert_eq!(resumed.mic(), Some(&MicState::LoadingSpeech));
}

#[test]
fn words_with_no_sound_go_before_the_rest_of_the_reply_on_the_hud() {
    for drained_first in [false, true] {
        let (mut h, _) = up();
        let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
        let text = "Rivers carry water to the sea. And so on. Lakes are still. ";
        let (speak, _) = spoken(&h.step(delta(turn, text))).remove(0);
        let ready = |clause, samples| {
            Input::Voice(VoiceEvent::ClauseReady { speak, clause, chars: 20, samples })
        };
        h.step(ready(0, 900));
        h.step(ready(1, 0));
        let drained = Input::Playback(PlaybackEvent::Drained { speak });
        if drained_first {
            h.step(drained.clone());
        }
        h.step(exited());
        h.step(delta(turn, "Ponds are small."));
        h.step(done(turn));
        if !drained_first {
            h.step(drained);
        }
        assert_eq!(
            h.hud_line(),
            Some("And so on. Lakes are still. Ponds are small."),
            "in the reply's order, nothing lost (drained first: {drained_first})"
        );
        assert_eq!(h.core.turns().speaking(), None, "it ended");
    }
}

#[test]
fn muting_after_speech_went_down_keeps_what_was_lost_on_the_hud() {
    let (mut h, _) = up();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let text = "Rivers carry water to the sea. They shape valleys. They feed lakes. ";
    let effects = h.step(delta(turn, text));
    let (speak, _) = spoken(&effects).remove(0);
    for clause in 0..2 {
        h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause, chars: 20, samples: 900 }));
    }
    h.step(exited());
    assert_eq!(h.hud_line(), Some("They feed lakes."), "the clause never synthesized");
    h.step(Input::User(UserInput::SetMute(true)));
    h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 0 }));
    assert_eq!(
        h.hud_line(),
        Some("Rivers carry water to the sea. They shape valleys. They feed lakes."),
        "what was not heard comes first, and nothing is lost"
    );
    h.step(delta(turn, "And they end."));
    h.step(done(turn));
    assert_eq!(
        h.hud_line(),
        Some("Rivers carry water to the sea. They shape valleys. They feed lakes. And they end.")
    );
}

/// Asked before the device has reported where the mute cut her, "go on" is about words that are on
/// the HUD by then, with the end that her speech process lost after them.
#[test]
fn go_on_right_after_a_mute_leaves_what_speech_lost_on_the_hud() {
    let (mut h, _) = up();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let effects = h.step(delta(turn, "Rivers carry water to the sea. They shape valleys. "));
    let (speak, _) = spoken(&effects).remove(0);
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 20, samples: 900 }));
    h.step(done(turn));
    h.step(exited());
    h.step(Input::User(UserInput::SetMute(true)));
    h.step(typed("go on"));
    h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 0 }));
    assert_eq!(h.hud_line(), Some("Rivers carry water to the sea. They shape valleys."));
}
