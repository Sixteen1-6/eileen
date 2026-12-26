//! Another app using the microphone through `Core::step` (BUILD.md section 2.8).

use eileen_contracts::bus::{BusEvent, SpeakCause};
use eileen_contracts::connectors::SidecarEvent;
use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::harness::WorkerEvent;
use eileen_contracts::hud::{HudPanel, HudStateLine, MAX_LINE_BYTES, MicState};
use eileen_contracts::ids::{MonoTime, Personal, TurnId, Untrusted};
use eileen_contracts::jobs::Cost;
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};
use serde_json::json;

use super::jobs::{BRAIN, addressed, dispatch_from, finished, worker_ready};
use super::steering::{accepted_all, job_args, row, start};
use super::{
    Harness, ask_brain, brain_turn, delta, done, end_of_turn, events, ready, speech, spoken,
    timer_set,
};
use crate::CoreConfig;
use crate::hud::LINE_MAX_BYTES;

pub(super) const fn microphone(taken: bool) -> Input {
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
    assert!(timer_set(&effects).is_some(), "the final position is still owed");
    // The device played one more character after its last periodic report.
    let effects =
        h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 420 }));
    assert!(events(&effects).iter().any(|e| matches!(
        e, BusEvent::SpeakingStopped { speak: s, heard_chars: 14, interrupted: true, .. } if *s == speak
    )), "the stop report sets the count: {effects:?}");
    assert_silent(&effects);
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
fn a_call_starting_while_a_stop_report_is_owed_answers_the_waiting_request_on_the_hud() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let (speak, _) = spoken(&h.step(delta(turn, "Rivers carry water to the sea. They "))).remove(0);
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 1_000 }));
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 400 }));
    let effects = h.say("what time is it");
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "stopped at once");
    assert!(spoken(&effects).is_empty(), "the answer waits for the stop report");

    let effects = h.step(microphone(true));
    assert_silent(&effects);
    assert!(
        !effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Stop { .. }))),
        "nothing more to stop: {effects:?}"
    );
    let effects =
        h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 }));
    assert!(events(&effects).iter().any(|e| matches!(
        e, BusEvent::SpeakingStopped { speak: s, heard_chars: 15, interrupted: true, .. } if *s == speak
    )), "the device's final position: {effects:?}");
    assert_silent(&effects);
    assert_eq!(h.hud_line(), Some("It's 3:05 pm."), "the waiting answer goes to the HUD");
    assert_eq!(h.core.turns().rest(), Some("water to the sea."), "the user's stop keeps the rest");
    assert_silent(&h.step(microphone(false)));
    assert_eq!(h.hud_line(), Some("It's 3:05 pm."), "release does not say it again");
}

#[test]
fn a_go_on_during_a_call_stays_on_the_hud_when_the_stop_report_comes_after_release() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let (speak, _) = spoken(&h.step(delta(turn, "Rivers carry water to the sea. "))).remove(0);
    h.step(done(turn));
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 1_000 }));
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 400 }));
    h.step(microphone(true));
    let effects = h.say("Eileen, go on");
    assert_silent(&effects);
    assert!(h.core.turns().waiting_for_stop(), "the cut word is not known yet");
    assert_silent(&h.step(microphone(false)));
    let effects =
        h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 }));
    assert_silent(&effects);
    assert_eq!(h.hud_line(), Some("water to the sea."), "asked during the call, so on screen");
    let effects = h.say("Eileen, go on");
    let rest = Some(vec!["water to the sea.".to_owned()]);
    assert_eq!(spoken(&effects).first().map(|s| s.1.clone()), rest, "asked again, so said");
    assert_eq!(h.core.turns().rest(), None, "the rest was taken once");
}

/// Words said in a call are answered on the HUD, also when they reach the core after it. The answer
/// that the call cut stands there whole, so "go on" has nothing to add to it.
#[test]
fn a_go_on_from_a_call_leaves_the_answer_that_the_call_cut_whole_on_the_hud() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let (speak, _) = spoken(&h.step(delta(turn, "Rivers carry water to the sea. They "))).remove(0);
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 1_000 }));
    h.step(microphone(true));
    h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 }));
    h.step(delta(turn, "shape valleys."));
    h.step(done(turn));
    let words = TurnId::from_parts(7, 7);
    let started = VoiceEvent::SpeechStarted { turn: words, source: 0, replayed: false, frame: 0 };
    h.step(Input::Voice(started));
    h.step(microphone(false));
    assert_silent(&h.step(Input::Voice(end_of_turn(words, "Eileen, go on"))));
    assert_eq!(h.hud_line(), Some("water to the sea. They shape valleys."));
}

#[test]
fn a_call_request_waiting_for_a_stop_report_keeps_its_cue_across_release() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let (speak, _) = spoken(&h.step(delta(turn, "Rivers carry water to the sea. They "))).remove(0);
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 1_000 }));
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 400 }));
    h.step(microphone(true));
    let effects = h.say("Eileen, tell me about lakes");
    assert_silent(&effects);
    assert!(brain_turn(&effects).is_none(), "the request waits for the stop report");
    assert_silent(&h.step(microphone(false)));
    assert_eq!(h.hud_line(), Some("Thinking..."), "the cue outlasts the call");
    let effects =
        h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 }));
    assert_silent(&effects);
    let (sent, message) = brain_turn(&effects).expect("sent once the position is final");
    assert!(message.contains("[heard] Eileen, tell me about lakes"), "{message}");
    assert!(message.contains("they heard: \"Rivers carry wa\""), "{message}");
    assert_eq!(h.core.brain.live_words(), None, "the call's words are not kept once sent");
    assert_eq!(h.hud_line(), Some("Thinking..."), "the old reply is no answer to this one");
    assert_eq!(h.core.turns().rest(), Some("water to the sea."), "its rest waits for \"go on\"");
    assert_silent(&h.step(delta(sent, "Lakes hold still water. ")));
    assert_eq!(h.hud_line(), Some("Lakes hold still water."), "the new reply stays on screen");
}

#[test]
fn only_a_leading_name_passes_during_a_call_and_no_transcript_is_published() {
    let mut h = Harness::with(CoreConfig::default(), vec!["how long"]);
    h.say("Eileen, what time is it?");
    h.step(microphone(true));
    for text in ["how long", "mute", "what time is it", "what time is it, Eileen?"] {
        assert!(h.say(text).is_empty(), "ignored even inside the window: {text}");
        assert_eq!(h.greyed(), None, "nor shown greyed: what is said in a call is private");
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
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    h.step(microphone(false));
    let effects = h.step(Input::Voice(end_of_turn(turn, "mute")));
    assert!(effects.is_empty(), "call speech still needs the name: {effects:?}");
    assert!(!h.core.turns().muted(), "the microphone stays on");

    let turn = TurnId::from_parts(2, 2);
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    h.step(microphone(true));
    h.step(microphone(false));
    let effects = h.step(Input::Voice(end_of_turn(turn, "Eileen, what time is it?")));
    assert_silent(&effects);
    assert_eq!(h.hud_line(), Some("It's 3:05 pm."), "a turn spanning the call stays private");
}

#[test]
fn muting_retires_the_open_call_turn_even_after_unmute() {
    let mut h = Harness::new();
    let turn = TurnId::from_parts(1, 1);
    h.step(microphone(true));
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    h.step(Input::User(UserInput::SetMute(true)));
    assert!(h.core.handled.contains(turn), "retired before any late event");
    h.step(microphone(false));
    h.step(Input::User(UserInput::SetMute(false)));
    let late = h.step(Input::Voice(end_of_turn(turn, "mute")));
    assert!(late.is_empty(), "no command or transcript from the retired turn: {late:?}");
    assert!(!h.core.turns().muted());
}

#[test]
fn a_start_received_while_muted_cannot_reopen_after_release() {
    let mut h = Harness::new();
    let turn = TurnId::from_parts(1, 1);
    h.step(Input::User(UserInput::SetMute(true)));
    h.step(microphone(true));
    let start =
        Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 });
    h.step(start.clone());
    h.step(microphone(false));
    h.step(Input::User(UserInput::SetMute(false)));
    h.step(start);
    let effects = h.step(Input::Voice(end_of_turn(turn, "Eileen, mute")));
    assert!(effects.is_empty(), "speech while muted is retired even if named: {effects:?}");
    assert!(!h.core.turns().muted());
}

#[test]
fn a_call_partial_without_a_start_cannot_leak_a_late_command() {
    let mut h = Harness::new();
    let turn = TurnId::from_parts(1, 1);
    h.step(microphone(true));
    h.step(Input::Voice(VoiceEvent::Partial {
        turn,
        text: Personal::new("mute".to_owned()),
        stable: true,
    }));
    assert!(h.core.partial.is_none(), "no partial words retained");
    h.step(microphone(false));
    assert!(h.core.turns().heard_during_call(turn), "the partial identified the turn");
    let late = h.step(Input::Voice(end_of_turn(turn, "mute")));
    assert!(late.is_empty(), "the partial was heard during a call: {late:?}");
    assert!(!h.core.turns().muted());
    assert_eq!(spoken(&h.say("what time is it")).len(), 1, "ordinary speech resumes");
}

#[test]
fn an_unmatched_final_cannot_close_a_private_turn_or_change_capture() {
    let mut h = Harness::new();
    let turn = TurnId::from_parts(1, 1);
    h.step(microphone(true));
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    h.step(microphone(false));
    let stray = h.step(Input::Voice(end_of_turn(TurnId::from_parts(2, 2), "mute")));
    assert!(stray.is_empty(), "unmatched final: {stray:?}");
    let effects = h.step(Input::Voice(end_of_turn(turn, "Eileen, what time is it?")));
    assert_silent(&effects);
    assert!(!events(&effects).iter().any(|e| matches!(e, BusEvent::Heard { .. })));
    assert_eq!(h.hud_line(), Some("It's 3:05 pm."));
}

#[test]
fn a_replay_after_a_call_keeps_the_new_turn_private() {
    let mut h = Harness::new();
    h.step(microphone(true));
    let old = TurnId::from_parts(1, 1);
    h.step(Input::Voice(VoiceEvent::SpeechStarted {
        turn: old,
        source: 0,
        replayed: false,
        frame: 0,
    }));
    let down = h.step(speech(SidecarEvent::Exited { code: Some(1) }));
    let (restart, _) = timer_set(&down).expect("restart scheduled");
    h.step(microphone(false));
    h.wait(1_000);
    h.step(Input::Timer(restart));
    h.step(speech(ready()));

    let turn = TurnId::from_parts(2, 2);
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: true, frame: 0 }));
    h.step(Input::Voice(VoiceEvent::Partial {
        turn,
        text: Personal::new("Eileen, use".to_owned()),
        stable: false,
    }));
    assert!(h.core.partial.is_none(), "replayed words stay private");
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    let effects = h.step(Input::Voice(end_of_turn(turn, "Eileen, use the fast model")));
    assert_eq!(brain_turn(&effects).unwrap().0, turn, "the named turn still works");
    assert!(!events(&effects).iter().any(|e| matches!(e, BusEvent::Heard { .. })));
    assert_silent(&effects);
    let mut args = job_args("research", "the price check");
    args["model"] = json!("fast");
    let dispatch = h.step(dispatch_from(BRAIN, addressed(turn), args));
    let job = row(&h, accepted_all(&dispatch)[0].0);
    assert_eq!(job.model, "fast");
    assert_eq!(job.override_words, None, "no transcript in the job");
    assert_silent(&h.step(delta(turn, "Checking now. ")));
    h.step(done(turn));
    assert_eq!(h.hud_line(), Some("Checking now."));

    let next = TurnId::from_parts(3, 3);
    h.step(Input::Voice(VoiceEvent::SpeechStarted {
        turn: next,
        source: 0,
        replayed: true,
        frame: 0,
    }));
    let replay = h.step(Input::Voice(end_of_turn(next, "mute")));
    assert!(replay.is_empty(), "the next replay still needs a leading name: {replay:?}");
    assert_eq!(spoken(&h.say("what time is it")).len(), 1, "live speech resumes");
    let later = TurnId::from_parts(4, 4);
    h.step(Input::Voice(VoiceEvent::SpeechStarted {
        turn: later,
        source: 0,
        replayed: true,
        frame: 0,
    }));
    let fresh = h.step(Input::Voice(end_of_turn(later, "Eileen, what time is it?")));
    assert_eq!(spoken(&fresh).len(), 1, "later replays no longer include the call");
}

#[test]
fn a_delayed_call_mute_stops_capture_without_an_earcon() {
    let mut h = Harness::new();
    let turn = TurnId::from_parts(1, 1);
    h.step(microphone(true));
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    h.step(microphone(false));
    let effects = h.step(Input::Voice(end_of_turn(turn, "Eileen, mute")));
    assert!(effects.contains(&Effect::Audio(AudioCmd::SetCapture(false))));
    assert_eq!(h.mic(), Some(&MicState::Muted));
    assert_silent(&effects);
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
    assert_eq!(h.hud_line(), Some("Thinking..."), "still waiting for the first clause");
    assert_silent(&h.step(delta(turn, "water. ")));
    assert_silent(&h.step(done(turn)));
    assert_eq!(h.hud_line(), Some("Rivers carry water."), "one private reply");
}

#[test]
fn a_call_request_routed_after_release_has_a_visual_cue() {
    let mut h = Harness::new();
    let turn = TurnId::from_parts(1, 1);
    h.step(microphone(true));
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    h.step(microphone(false));
    assert_silent(&h.step(Input::Voice(end_of_turn(turn, "Eileen, tell me about rivers"))));
    assert_eq!(h.hud_line(), Some("Thinking..."));
    assert_silent(&h.step(delta(turn, "Rivers carry water. ")));
    assert_eq!(h.hud_line(), Some("Rivers carry water."));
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
    assert_eq!(
        h.step(microphone(false)),
        [Effect::Audio(AudioCmd::MicElsewhere(false))],
        "no change to capture, only the release to stamp"
    );
    assert!(h.core.turns().muted(), "ending a call never unmutes");
    assert!(h.say("Eileen, what time is it?").is_empty(), "still muted");
}

#[test]
fn call_outcomes_are_summarised_once_after_a_second_of_quiet() {
    let mut h = Harness::new();
    let (_, session) = start(&mut h, "general", "the report");
    let (_, other) = start(&mut h, "research", "the price check");
    h.step(Input::Worker(session, worker_ready()));
    h.step(Input::Worker(other, worker_ready()));
    h.step(microphone(true));
    assert_silent(&h.step(Input::Worker(session, finished())));
    assert_eq!(h.hud_line(), Some("The report is done. Claude says: Done."), "on screen");
    assert_silent(&h.step(Input::Worker(other, WorkerEvent::Exited { code: Some(1) })));
    assert!(h.hud_line().unwrap().contains("failed"), "the failure is visible too");
    h.wait(2_000);
    let released = h.step(microphone(false));
    assert_silent(&released);
    let (timer, at) = timer_set(&released).expect("summary waits for quiet after release");
    assert_eq!(at, MonoTime((h.now_ms + 1_000) * 1_000_000));
    h.wait(1_000);
    let effects = h.step(Input::Timer(timer));
    assert!(
        events(&effects).iter().any(|e| matches!(
            e, BusEvent::Speaking { cause: SpeakCause::Announcement, text, .. }
            if text == "During the call, 1 job completed and 1 job failed."
        )),
        "one summary without the workers' words: {effects:?}"
    );
    let (speak, clauses) = spoken(&effects).remove(0);
    for clause in 0..u16::try_from(clauses.len()).unwrap() {
        h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause, chars: 10, samples: 100 }));
    }
    h.step(Input::Playback(PlaybackEvent::Drained { speak }));
    assert!(h.core.turns().quiet());
    h.wait(2_000);
    assert_silent(&h.step(Input::Timer(timer)));
}

#[test]
fn a_job_notice_between_call_reply_clauses_keeps_the_whole_reply() {
    let mut h = Harness::new();
    let (job, session) = start(&mut h, "general", "the report");
    h.step(Input::Worker(session, worker_ready()));
    h.step(microphone(true));
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    h.step(delta(turn, "Rivers carry water. They shape "));
    assert_silent(&h.step(Input::Worker(session, finished())));
    assert_eq!(h.hud_line(), Some("Rivers carry water."));
    assert!(h.hud.as_ref().unwrap().jobs.iter().any(|notice| notice.id == job));
    assert_silent(&h.step(microphone(false)));
    h.wait(1_500);
    assert_silent(&h.step(delta(turn, "valleys.")));
    let ended = h.step(done(turn));
    assert_eq!(h.hud_line(), Some("Rivers carry water. They shape valleys."));
    let (timer, _) = timer_set(&ended).expect("the summary waits for the reply");
    h.wait(1_000);
    let summary = spoken(&h.step(Input::Timer(timer)));
    assert_eq!(summary[0].1.join(" "), "During the call, 1 job completed.");
}

/// With all that can stand beside them: greyed words, and as much news as waits for a speaker.
#[test]
fn a_full_line_and_a_call_notice_leave_the_answer_panel_room_in_one_hud_line() {
    // JSON escapes a control character to six bytes, the worst case for every field.
    let controls = |n: usize| "\u{1}".repeat(n);
    let mut h = Harness::new();
    h.step(Input::Playback(PlaybackEvent::Stalled));
    for _ in 0..5 {
        let (_, session) = start(&mut h, "general", &controls(LINE_MAX_BYTES));
        h.step(Input::Worker(session, worker_ready()));
        h.step(Input::Worker(session, finished()));
    }
    // Long enough after the last request to be talk in the room.
    h.wait(2_000);
    h.say(&format!("so {}", controls(LINE_MAX_BYTES)));
    let (_, deep) = start(&mut h, "deep_answer", "lunch options");
    let (job, other) = start(&mut h, "general", &controls(2 * LINE_MAX_BYTES));
    h.step(Input::Worker(deep, worker_ready()));
    h.step(Input::Worker(other, worker_ready()));
    h.step(microphone(true));
    let summary = Untrusted::new(format!("a{}", controls(MAX_LINE_BYTES)));
    h.step(Input::Worker(
        deep,
        WorkerEvent::TurnDone { cost: Cost::default(), is_error: false, summary },
    ));
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let sentence = format!("a{}. ", controls(60));
    for _ in 0..=LINE_MAX_BYTES / sentence.len() {
        h.step(delta(turn, &sentence));
    }
    assert_silent(&h.step(Input::Worker(other, finished())));
    let state = h.hud.clone().expect("a HUD state");
    assert!(state.speaking.as_deref().is_some_and(|line| line.ends_with(" ...")), "a full line");
    assert!(state.jobs.iter().any(|notice| notice.id == job), "the notice beside it");
    assert_eq!(state.jobs.len(), 5, "and the news");
    assert!(state.heard.as_ref().is_some_and(|h| h.text.get().ends_with(" ...")), "greyed words");
    assert!(
        matches!(&state.panel, Some(HudPanel::Markdown(text)) if text.get().ends_with(" ...")),
        "a full panel"
    );
    let wire = serde_json::to_string(&HudStateLine { v: 1, seq: Some(u64::MAX), state }).unwrap();
    assert!(wire.len() < MAX_LINE_BYTES, "{} bytes on the wire", wire.len());
}
