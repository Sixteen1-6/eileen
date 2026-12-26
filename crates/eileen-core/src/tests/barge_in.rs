//! Barge-in through `Core::step`: the duck, the pause at the third window and the decision
//! after it (stop, a new addressed turn told what was heard, a backchannel, room talk at the
//! deadline), and "go on" after a stop.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::harness::{BrainCmd, BrainSlot};
use eileen_contracts::ids::{Personal, SpeakId, TurnId};
use eileen_contracts::jobs::TurnAuthority;
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};

use super::{
    Harness, ask_brain, brain_turn, cli, delta, done, end_of_turn, events, spoken, timer_set, typed,
};
use crate::CoreConfig;

/// A streamed reply with its first 30 characters ready to play.
fn answering() -> (Harness, SpeakId) {
    let mut h = Harness::with(CoreConfig::default(), vec!["and streams"]);
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let speak = spoken(&h.step(delta(turn, "Rivers carry water to the sea. They "))).remove(0).0;
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 1_000 }));
    (h, speak)
}

#[test]
fn stop_while_eileen_speaks_ducks_pauses_and_stops() {
    let (mut h, speak) = answering();
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 400 }));
    let barge = |window| Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 });
    let effects = h.step(barge(1));
    assert!(
        effects.contains(&Effect::Audio(AudioCmd::Duck { db: -20 })),
        "ducked at the first window"
    );
    h.wait(32);
    h.step(barge(2));
    h.wait(32);
    let effects = h.step(barge(3));
    assert!(effects.contains(&Effect::Audio(AudioCmd::Pause { speak })), "paused at the third");
    h.step(Input::Playback(PlaybackEvent::Paused { speak, clause: 0, samples_played: 500 }));
    h.wait(200);
    let effects = h.say("stop");
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "playback stops");
    assert!(
        effects.contains(&Effect::Speech(SpeechCmd::Cancel { speak })),
        "synthesis is cancelled"
    );
    assert!(
        effects.contains(&Effect::Brain(BrainCmd::Interrupt { slot: BrainSlot::Primary })),
        "the brain turn is interrupted"
    );
    assert!(
        events(&effects).iter().any(|e| matches!(
            e,
            BusEvent::SpeakingStopped { interrupted: true, heard_chars: 15, .. }
        )),
        "half of the first clause was heard: {effects:?}"
    );
}

#[test]
fn an_addressed_barge_in_is_taken_and_the_brain_is_told_what_was_heard() {
    let (mut h, speak) = answering();
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 400 }));
    for window in 1..=3 {
        h.step(Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
    }
    h.step(Input::Playback(PlaybackEvent::Paused { speak, clause: 0, samples_played: 500 }));
    let effects = h.say("Eileen, what about lakes?");
    let (_, message) = brain_turn(&effects).expect("a new brain turn");
    assert!(message.contains("[interrupted] they heard: \"Rivers carry wa\""), "{message}");
}

#[test]
fn a_backchannel_resumes_from_the_paused_sample() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let speak = spoken(&h.step(delta(turn, "Rivers carry water to the sea. They "))).remove(0).0;
    for window in 1..=3 {
        h.step(Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
    }
    let effects = h.say("mm-hm");
    assert_eq!(
        effects,
        [
            Effect::Audio(AudioCmd::Resume { speak }),
            Effect::Speech(SpeechCmd::Resume { speak }),
            Effect::Audio(AudioCmd::Unduck),
        ],
        "resumed and unducked, and nothing on the bus"
    );
    assert_eq!(h.greyed(), None, "it was for Eileen, so it is not shown as words that were not");
}

#[test]
fn a_pause_with_nothing_addressed_resumes_at_the_deadline() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let speak = spoken(&h.step(delta(turn, "Rivers carry water to the sea. They "))).remove(0).0;
    let mut last = Vec::new();
    for window in 1..=3 {
        // Speech windows come 32 ms apart, so the pause re-arms the duck's timer for later.
        h.wait(32);
        last = h.step(Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
    }
    let (timer, at) = timer_set(&last).expect("the decision timer");
    h.step(Input::Voice(VoiceEvent::Partial {
        turn: TurnId::from_parts(5, 5),
        text: Personal::new("so anyway I was".to_owned()),
        stable: false,
    }));
    assert!(at.0 - h.now_ms * 1_000_000 <= 600_000_000, "within 600 ms of the pause");
    h.now_ms = at.0 / 1_000_000;
    let effects = h.step(Input::Timer(timer));
    assert!(
        effects.contains(&Effect::Audio(AudioCmd::Resume { speak })),
        "room talk resumes: {effects:?}"
    );
    let rest = h.step(delta(turn, "shape valleys. "));
    assert_eq!(spoken(&rest), [(speak, vec!["They shape valleys.".to_owned()])], "to its end");
}

#[test]
fn go_on_plays_the_rest_after_a_stop() {
    let (mut h, speak) = answering();
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 400 }));
    h.say("stop");
    let effects = h.step(Input::User(UserInput::Typed { text: Personal::new("go on".to_owned()) }));
    assert!(spoken(&effects).is_empty(), "wait for the cut word");
    let effects =
        h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 }));
    assert_eq!(
        spoken(&effects).first().map(|s| s.1.clone()),
        Some(vec!["water to the sea.".to_owned()]),
        "from the start of the word that was cut"
    );
}

/// With the rest of a stopped reply waiting, "go on" asks for that and not for the newer answer,
/// whether the answer was sent to the brain already or waits for the stop's report.
#[test]
fn go_on_after_a_stop_plays_the_rest_instead_of_a_newer_answer() {
    let rest = Some(vec!["water to the sea.".to_owned()]);
    let interrupt = Effect::Brain(BrainCmd::Interrupt { slot: BrainSlot::Primary });
    let stopped =
        |speak| Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 });

    let (mut h, speak) = answering();
    h.say("stop");
    h.step(stopped(speak));
    ask_brain(&mut h, "Eileen, what about lakes?");
    let effects = h.say("go on");
    assert!(effects.contains(&interrupt), "the newer answer ends: {effects:?}");
    assert_eq!(spoken(&effects).first().map(|s| s.1.clone()), rest);

    let (mut h, speak) = answering();
    h.say("Eileen, what about lakes?");
    h.say("go on");
    let effects = h.step(stopped(speak));
    assert!(brain_turn(&effects).is_none(), "the question is dropped: {effects:?}");
    assert_eq!(spoken(&effects).first().map(|s| s.1.clone()), rest);
    assert_eq!(h.core.turns().thinking(), None, "nothing is being thought out");
}

/// An answer that began on the HUD, on the line while Eileen is muted or with its screen part alone,
/// ends what was left of an older one, just as an answer that she begins to speak does.
#[test]
fn go_on_plays_no_rest_older_than_the_answer_on_the_hud() {
    for (muted, answer) in [(true, "Lakes hold water. "), (false, "---hud---\nLakes hold water.\n")]
    {
        let (mut h, speak) = answering();
        h.say("stop");
        h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 }));
        h.step(Input::User(UserInput::SetMute(muted)));
        let turn = brain_turn(&h.step(typed("what about lakes?"))).unwrap().0;
        h.step(delta(turn, answer));
        let effects = h.step(typed("go on"));
        assert!(!effects.iter().any(|e| matches!(e, Effect::Brain(_))), "{muted}: {effects:?}");
        assert!(spoken(&effects).is_empty(), "{muted}: nothing older is said: {effects:?}");
        assert_eq!(h.core.turns().rest(), None, "{muted}");
    }
}

/// What a mute or a call cut from the answer in flight is on the HUD, with the rest of that answer
/// after it. "Go on" adds nothing there, before the device has reported the stop or after.
#[test]
fn go_on_lets_an_answer_that_was_cut_finish_on_the_hud() {
    let mute = Input::User(UserInput::SetMute(true));
    let call = Input::Activity(ActivityEvent::MicInUseElsewhere(true));
    for silence in [mute, call] {
        let (mut h, speak) = answering();
        let turn = h.core.turns().thinking().unwrap();
        h.step(silence);
        for step in [
            typed("go on"),
            Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 }),
            typed("go on"),
        ] {
            let effects = h.step(step);
            assert!(!effects.iter().any(|e| matches!(e, Effect::Brain(_))), "{effects:?}");
        }
        assert_eq!(h.hud_line(), Some("water to the sea."));
        h.step(delta(turn, "shape valleys. "));
        assert_eq!(h.hud_line(), Some("water to the sea. They shape valleys."));
    }
}

/// What a mute cut from an answer is on the HUD, with the end of that answer after it, and its screen
/// part on the panel. While Eileen is muted "go on" has nothing to add to that: it takes none of it
/// away, and leaves a question that waits alone. Once she can speak, it is there to be said.
#[test]
fn go_on_leaves_a_rest_that_the_hud_shows_where_it_is() {
    let mute = |muted| Input::User(UserInput::SetMute(muted));
    let (mut h, speak) = answering();
    let turn = h.core.turns().thinking().unwrap();
    h.step(mute(true));
    h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 }));
    h.step(delta(turn, "shape valleys.\n---hud---\n| Nile |\n"));
    h.step(done(turn));
    let shown = Some("water to the sea. They shape valleys.");
    h.step(typed("go on"));
    assert_eq!(h.hud_line(), shown, "its end stays");
    h.step(mute(false));
    ask_brain(&mut h, "and streams");
    h.step(mute(true));
    let effects = h.step(typed("go on"));
    assert!(!effects.iter().any(|e| matches!(e, Effect::Brain(_))), "the question: {effects:?}");
    assert_eq!(h.hud_line(), shown);
    h.step(mute(false));
    let effects = h.say("go on");
    let rest = Some(vec!["water to the sea.".to_owned()]);
    assert_eq!(spoken(&effects).first().map(|s| s.1.clone()), rest, "said once she can");
}

/// While Eileen cannot speak, "go on" shows what was left of a reply that was stopped. That does not
/// use it up: asked again once she can speak, she says it.
#[test]
fn go_on_says_what_it_could_only_show_before() {
    let mute = |muted| Input::User(UserInput::SetMute(muted));
    let call = |on| Input::Activity(ActivityEvent::MicInUseElsewhere(on));
    let by_hand: fn(&mut Harness) -> Vec<Effect> = |h| h.step(typed("go on"));
    let aloud: fn(&mut Harness) -> Vec<Effect> = |h| h.say("Eileen, go on");
    for (quiet, go_on, again) in
        [(mute(true), by_hand, mute(false)), (call(true), aloud, call(false))]
    {
        let (mut h, speak) = answering();
        h.say("stop");
        h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 }));
        h.step(quiet);
        assert!(spoken(&go_on(&mut h)).is_empty(), "she can not speak");
        assert_eq!(h.hud_line(), Some("water to the sea."));
        h.step(again);
        let rest = Some(vec!["water to the sea.".to_owned()]);
        assert_eq!(spoken(&aloud(&mut h)).first().map(|s| s.1.clone()), rest, "said once she can");
        assert_eq!(h.core.turns().rest(), None, "and nothing is left");
    }
}

/// The user begins with her name, which stops her at the decision, and then mutes, so that the rest
/// of those words never come. The reply was stopped, by the user and not by the mute: its end does
/// not come on the HUD without the part that was cut, and "go on" shows that part. A near miss of
/// her name stops it too.
#[test]
fn a_reply_stopped_by_her_name_shows_no_more_once_she_is_muted() {
    for (more, said) in [(true, "Eileen, wait"), (false, "Eileen, wait"), (true, "I lean, wait")] {
        let (mut h, speak) = answering();
        let turn = h.core.turns().thinking().unwrap();
        let mut last = Vec::new();
        for window in 1..=3 {
            h.wait(32);
            last = h.step(Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
        }
        let (timer, at) = timer_set(&last).expect("the decision timer");
        h.step(Input::Playback(PlaybackEvent::Paused { speak, clause: 0, samples_played: 500 }));
        let words = TurnId::from_parts(5, 5);
        let started =
            VoiceEvent::SpeechStarted { turn: words, source: 0, replayed: false, frame: 0 };
        h.step(Input::Voice(started));
        let text = Personal::new(said.to_owned());
        h.step(Input::Voice(VoiceEvent::Partial { turn: words, text, stable: false }));
        h.now_ms = at.0 / 1_000_000;
        let stopped =
            h.step(Input::Timer(timer)).contains(&Effect::Audio(AudioCmd::Stop { speak }));
        assert!(stopped, "{said}");
        h.step(Input::User(UserInput::SetMute(true)));
        if more {
            h.step(delta(turn, "shape valleys. Some freeze. "));
        }
        assert_eq!(h.hud_line(), None, "more came: {more}");
        h.step(typed("go on"));
        assert_eq!(h.hud_line(), Some("water to the sea."), "more came: {more}");
        h.step(delta(turn, "Others dry up. "));
        h.step(done(turn));
        assert_eq!(h.hud_line(), Some("water to the sea."), "more came: {more}");
    }
}

/// The time she was telling when a mute cut her is asked for again, and the line that answers has
/// what was left of the first inside it.
#[test]
fn go_on_leaves_a_line_with_the_rest_in_it_where_it_is() {
    let mute = |muted| Input::User(UserInput::SetMute(muted));
    let mut h = Harness::with(CoreConfig::default(), vec!["and streams"]);
    let speak = spoken(&h.say("Eileen, what time is it?")).remove(0).0;
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 12, samples: 1_000 }));
    h.step(mute(true));
    h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 }));
    let rest = h.hud_line().unwrap().to_owned();
    h.step(typed("what time is it"));
    let time = h.hud_line().unwrap().to_owned();
    assert!(time.ends_with(&rest) && time != rest, "{rest:?} is the end of {time:?}");
    h.step(mute(false));
    ask_brain(&mut h, "and streams");
    h.step(mute(true));
    let effects = h.step(typed("go on"));
    assert!(!effects.iter().any(|e| matches!(e, Effect::Brain(_))), "the question: {effects:?}");
    assert_eq!(h.hud_line(), Some(time.as_str()));
}

/// The user urges Eileen on while her answer is still streaming: with her words paused, and with
/// nothing paused at all.
#[test]
fn go_on_during_an_answer_lets_it_finish() {
    for paused in [true, false] {
        let (mut h, speak) = answering();
        h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 400 }));
        for window in 1..=if paused { 3 } else { 0 } {
            h.step(Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
        }
        let effects = h.say("go on");
        let resumed = effects.contains(&Effect::Audio(AudioCmd::Resume { speak }));
        assert_eq!(resumed, paused, "a pause is over: {effects:?}");
        assert!(!effects.iter().any(|e| matches!(e, Effect::Brain(_))), "{paused}: {effects:?}");
        assert_eq!(h.core.turns().speaking(), Some(speak), "{paused}: the same answer");
    }
}

/// Nothing was cut, so there is nothing to play: the answer still being thought out is kept.
#[test]
fn go_on_before_an_answer_begins_leaves_it_alone() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let effects = h.say("go on");
    assert!(!effects.iter().any(|e| matches!(e, Effect::Brain(_))), "{effects:?}");
    assert_eq!(spoken(&h.step(delta(turn, "Rivers carry water to the sea. They "))).len(), 1);
}

#[test]
fn a_missing_stop_report_releases_the_request_at_the_deadline() {
    let (mut h, speak) = answering();
    let effects = h.say("Eileen, what about lakes?");
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "stop at once");
    assert!(brain_turn(&effects).is_none(), "the prefix is still unknown");
    let (timer, at) = timer_set(&effects).expect("a deadline for the stop report");
    assert!(at.0 > h.now_ms * 1_000_000 && at.0 <= (h.now_ms + 100) * 1_000_000);
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 500 }));
    h.now_ms = at.0 / 1_000_000;
    let effects = h.step(Input::Timer(timer));
    assert!(events(&effects).iter().any(|e| matches!(
        e, BusEvent::SpeakingStopped { speak: s, interrupted: true, heard_chars: 15, .. } if *s == speak
    )), "use the latest position: {effects:?}");
    let (_, message) = brain_turn(&effects).expect("the waiting request");
    assert!(message.contains("[interrupted] they heard: \"Rivers carry wa\""), "{message}");
    let late = Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 600 });
    assert!(h.step(late).is_empty(), "the brain was already told");
}

#[test]
fn requests_during_a_stop_merge_once_with_the_weaker_authority() {
    let (mut h, speak) = answering();
    let follow_up = TurnId::from_parts(2, 79);
    h.step(Input::Voice(VoiceEvent::SpeechStarted {
        turn: follow_up,
        source: 0,
        replayed: false,
        frame: 0,
    }));
    let effects = h.step(cli("and lakes"));
    assert!(effects.contains(&Effect::Brain(BrainCmd::Interrupt { slot: BrainSlot::Primary })));
    assert!(brain_turn(&effects).is_none(), "the old turn ends before the new one is sent");
    let effects = h.step(Input::Voice(end_of_turn(follow_up, "and streams")));
    assert!(!effects.iter().any(|e| matches!(e, Effect::Brain(_))), "no turn in flight");
    let effects =
        h.step(Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 }));
    let (_, message) = brain_turn(&effects).expect("the merged turn");
    assert!(message.contains("[heard] and lakes and streams"), "{message}");
    assert!(message.contains("[interrupted] they heard: \"Rivers carry wa\""), "{message}");
    assert!(
        effects.iter().any(|e| matches!(
            e,
            Effect::Brain(BrainCmd::Turn { authority: TurnAuthority::Ambient, .. })
        )),
        "the CLI request keeps its authority"
    );
}

#[test]
fn a_fast_reply_waits_for_the_interrupted_utterance_to_end() {
    let (mut h, speak) = answering();
    let effects = h.say("what time is it");
    assert!(spoken(&effects).is_empty(), "the first utterance still owes a stop");
    let (timer, _) = timer_set(&effects).expect("the stop deadline");
    let stopped = Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 });
    let effects = h.step(stopped.clone());
    let next = spoken(&effects).first().expect("the time is spoken").0;
    assert!(
        matches!(
            events(&effects).first(),
            Some(BusEvent::SpeakingStopped { speak: s, heard_chars: 15, .. }) if *s == speak
        ),
        "the first count precedes the second reply: {effects:?}"
    );
    assert!(h.step(stopped).is_empty(), "a duplicate report changes nothing");
    assert!(h.step(Input::Timer(timer)).is_empty(), "the old deadline is stale");
    assert_eq!(h.core.turns().speaking(), Some(next), "the new reply continues");
}
