//! Another app using the microphone through `Core::step` (BUILD.md section 2.8).

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::hud::MicState;
use eileen_contracts::ids::TurnId;
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};

use super::jobs::{finished, init};
use super::steering::{announcements, start};
use super::{Harness, ask_brain, brain_turn, delta, done, end_of_turn, events, spoken};
use crate::CoreConfig;

const fn microphone(taken: bool) -> Input {
    Input::Activity(ActivityEvent::MicInUseElsewhere(taken))
}

fn assert_silent(effects: &[Effect]) {
    for effect in effects {
        assert!(
            !matches!(
                effect,
                Effect::Audio(
                    AudioCmd::Earcon(_) | AudioCmd::PlayPhrase { .. } | AudioCmd::Resume { .. }
                ) | Effect::Speech(SpeechCmd::Speak { .. } | SpeechCmd::Resume { .. })
                    | Effect::Emit(BusEvent::Speaking { .. })
            ),
            "unexpected sound: {effect:?}"
        );
    }
}

#[test]
fn a_call_stops_playback_and_moves_the_unheard_reply_to_the_hud() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let effects = h.step(delta(turn, "Rivers carry water to the sea. They shape valleys. "));
    let (speak, _) = spoken(&effects).remove(0);
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 900 }));
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 390 }));

    let effects = h.step(microphone(true));
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "playback stops");
    assert!(effects.contains(&Effect::Speech(SpeechCmd::Cancel { speak })), "synthesis stops");
    assert!(!effects.contains(&Effect::Audio(AudioCmd::SetCapture(false))), "capture stays on");
    assert_eq!(h.mic(), Some(&MicState::Listening), "still listening for the name");
    assert_eq!(h.core.turns().speaking(), None, "the floor is free");
    assert_eq!(h.hud_line(), Some("water to the sea. They shape valleys."), "only the rest");
    assert!(h.step(microphone(true)).is_empty(), "already silent");
    assert_silent(&h.step(delta(turn, "They feed lakes. ")));
    assert_silent(&h.step(microphone(false)));
    assert_silent(&h.step(delta(turn, "Some freeze.")));
    assert_silent(&h.step(done(turn)));
    assert_eq!(
        h.hud_line(),
        Some("water to the sea. They shape valleys. They feed lakes. Some freeze."),
        "the same answer stays on the HUD across release"
    );
    assert_eq!(spoken(&h.say("what time is it")).len(), 1, "the next reply is spoken");
}

#[test]
fn only_a_leading_name_passes_during_a_call_and_no_transcript_is_published() {
    let mut h = Harness::with(CoreConfig::default(), vec!["how long"]);
    h.say("Eileen, what time is it?");
    h.step(microphone(true));
    for text in ["how long", "mute", "what time is it", "what time is it, Eileen?"] {
        assert!(h.say(text).is_empty(), "ignored even inside the window: {text}");
    }
    let effects = h.say("Aileen, what time is it?");
    assert_silent(&effects);
    let bus = events(&effects);
    assert!(bus.iter().any(|e| matches!(e, BusEvent::TurnRouted { .. })), "routed");
    assert!(!bus.iter().any(|e| matches!(e, BusEvent::Heard { .. })), "private");
    assert_eq!(h.hud_line(), Some("It's 3:05 pm."), "the fast path replies on screen");
}

#[test]
fn a_call_ending_before_the_final_transcript_does_not_authorize_an_unnamed_command() {
    let mut h = Harness::new();
    let turn = TurnId::from_parts(1, 1);
    h.step(microphone(true));
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false }));
    h.step(microphone(false));
    let effects = h.step(Input::Voice(end_of_turn(turn, "mute")));
    assert!(effects.is_empty(), "call speech still needs the name: {effects:?}");
    assert!(!h.core.turns().muted(), "the microphone stays on");

    let turn = TurnId::from_parts(2, 2);
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false }));
    h.step(microphone(true));
    h.step(microphone(false));
    let effects = h.step(Input::Voice(end_of_turn(turn, "Eileen, what time is it?")));
    assert_silent(&effects);
    assert_eq!(h.hud_line(), Some("It's 3:05 pm."), "a turn spanning the call stays private");
}

#[test]
fn a_new_brain_reply_during_a_call_is_silent_from_routing_to_its_last_clause() {
    let mut h = Harness::new();
    h.step(microphone(true));
    let effects = h.say("Eileen, tell me about rivers");
    assert_silent(&effects);
    assert_eq!(h.hud_line(), Some("Thinking..."), "visual cue instead of the routing earcon");
    let (turn, _) = brain_turn(&effects).expect("a named request reaches the brain");
    assert_silent(&h.step(delta(turn, "Rivers carry water. They shape ")));
    assert_eq!(h.hud_line(), Some("Rivers carry water."), "the first clause");
    assert_silent(&h.step(delta(turn, "valleys.")));
    assert_silent(&h.step(done(turn)));
    assert_eq!(h.hud_line(), Some("Rivers carry water. They shape valleys."), "the full reply");
}

#[test]
fn a_reply_to_a_call_request_stays_on_screen_when_its_first_clause_arrives_after_release() {
    let mut h = Harness::new();
    h.step(microphone(true));
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    h.step(delta(turn, "Rivers carry "));
    h.step(microphone(false));
    assert_silent(&h.step(delta(turn, "water. ")));
    assert_silent(&h.step(done(turn)));
    assert_eq!(h.hud_line(), Some("Rivers carry water."), "one private reply");
}

#[test]
fn mute_and_unmute_during_a_call_change_capture_silently() {
    let mut h = Harness::new();
    h.step(microphone(true));
    for muted in [true, false, true] {
        let effects = h.step(Input::User(UserInput::SetMute(muted)));
        assert_silent(&effects);
        assert!(effects.contains(&Effect::Audio(AudioCmd::SetCapture(!muted))), "capture");
        assert_eq!(h.core.snapshot().muted, muted, "the user's setting");
        let mic = if muted { MicState::Muted } else { MicState::Listening };
        assert_eq!(h.mic(), Some(&mic), "the HUD confirms the change");
    }
    assert!(h.step(microphone(false)).is_empty(), "no change to capture");
    assert!(h.core.turns().muted(), "ending a call never unmutes");
    assert!(h.say("Eileen, what time is it?").is_empty(), "still muted");
}

#[test]
fn a_completion_during_a_call_is_shown_instead_of_queued_for_speech() {
    let mut h = Harness::new();
    let (_, session) = start(&mut h, "general", "the report");
    h.step(Input::Worker(session, init()));
    h.step(microphone(true));
    assert_silent(&h.step(Input::Worker(session, finished())));
    assert_eq!(h.hud_line(), Some("The report is done. Claude says: Done."), "on screen");
    assert!(announcements(&mut h).is_empty(), "no replay of the line after the call");
    assert_silent(&h.step(microphone(false)));
}
