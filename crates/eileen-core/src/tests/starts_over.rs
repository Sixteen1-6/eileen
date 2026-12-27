//! A call that fails in the middle of a message, all of which the model then gives anew (BUILD.md
//! section 2.3), through `Core::step`: nothing is left of what broke off, and what came before the
//! turn's last tool call stands.

use eileen_contracts::core_io::{AudioCmd, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::hud::HudInput;
use eileen_contracts::speech::VoiceEvent;

use super::ignored::talking;
use super::jobs::dispatch;
use super::service::{
    ALL, ask, fail_until_the_end, muted, offline, panel, said, served, starts_over,
};
use super::{Harness, ask_brain, delta, done, spoken};

const AGAIN: &str = "Let me start again.";
/// The first answer broke off, and the CLI asks for all of it again. What came of that one is no
/// part of the second.
#[test]
fn an_answer_that_starts_over_is_told_from_its_start() {
    let second = "It is two miles. Walk along the river. ";
    let clauses = ["It is two miles.", "Walk along the river."];
    for (first, before) in [
        ("The sea is two miles away. Take ", &[AGAIN][..]),
        ("The sea", &[]),
        ("The sea is two miles away. Take the road.\n---hud---\n| Road |\n| Ri", &[AGAIN]),
    ] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
        h.step(delta(turn, first));
        assert!(said(&h.step(starts_over(turn))).is_empty(), "nothing new came: {first:?}");
        h.step(offline(turn, 1_000));
        h.step(served(turn));
        let mut effects = h.step(delta(turn, second));
        effects.extend(h.step(delta(turn, "\n---hud---\n| Road |\n| River |\n")));
        effects.extend(h.step(done(turn)));
        assert_eq!(said(&effects), [before, &clauses].concat(), "after {first:?}");
        assert_eq!(panel(&h), Some("| Road |\n| River |"), "after {first:?}");
    }

    // Kept back while nobody knows whether the words were for her.
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    assert!(h.step(delta(turn, "The sea is two miles away. ")).is_empty(), "kept back");
    h.step(starts_over(turn));
    assert_eq!(said(&h.step(delta(turn, second))), clauses);

    // On the HUD it takes the place of the first one, and she says it if she can by then.
    for unmuted in [false, true] {
        let mut h = muted();
        let turn = ask(&mut h, "how far is the sea?");
        h.step(delta(turn, "The sea is two miles away. Take "));
        h.step(starts_over(turn));
        assert_eq!(h.hud_line(), Some("The sea is two miles away."), "until that comes");
        h.step(Input::User(UserInput::SetMute(!unmuted)));
        let effects = h.step(delta(turn, second));
        assert_eq!(said(&effects), if unmuted { &clauses[..] } else { &[] });
        assert_eq!(h.hud_line(), (!unmuted).then_some(second.trim()));
    }
}

/// What came before a tool call was a message of its own, which the model does not give again.
#[test]
fn what_came_before_a_tool_call_stands_when_the_message_after_it_starts_over() {
    // Whether she starts again depends on what was said of that message alone, also when the first
    // one was kept back until the call showed that the words were for her.
    for (second, before, breaks) in [
        ("At f", &[][..], 1),
        ("At f", &[], 2),
        ("It is two. At f", &[AGAIN], 1),
        ("It is two. At f", &[AGAIN], 2),
    ] {
        for unsure in [false, true] {
            let mut h = if unsure { talking() } else { Harness::new() };
            let words = if unsure { "and streams" } else { "Eileen, when do we leave?" };
            let turn = ask_brain(&mut h, words);
            let mut effects = h.step(delta(turn, "Let me check that.\n\n"));
            assert_eq!(said(&effects).is_empty(), unsure);
            effects.extend(h.step(dispatch(turn)));
            assert_eq!(said(&effects), ["Let me check that."]);
            for _ in 0..breaks {
                h.step(delta(turn, second));
                h.step(starts_over(turn));
            }
            let effects = h.step(delta(turn, "At four. "));
            assert_eq!(said(&effects), [before, &["At four."]].concat(), "after {second:?}");
        }
    }

    // So does what it showed, the last lines of it too.
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, which roads are there?");
    h.step(delta(turn, "Here.\n---hud---\n| Road |\n\n"));
    h.step(dispatch(turn));
    h.wait(100);
    h.step(delta(turn, "| Hill |\n| Ri"));
    assert_eq!(panel(&h), Some("| Road |\n\n| Hill |"));
    h.step(starts_over(turn));
    h.step(delta(turn, "| River |\n"));
    assert_eq!(panel(&h), Some("| Road |\n\n| River |"));
}

/// Mutes before any of what she says was heard.
fn mute_unheard(h: &mut Harness) {
    for effect in h.step(Input::User(UserInput::SetMute(true))) {
        if let Effect::Audio(AudioCmd::Stop { speak }) = effect {
            let stopped = PlaybackEvent::Stopped { speak, clause: 0, samples_played: 0 };
            h.step(Input::Playback(stopped));
        }
    }
}

/// When a mute cut her off, only what the user had not heard of it is on the HUD's line.
#[test]
fn what_was_heard_before_a_mute_is_said_to_start_again() {
    for heard in [0, 100] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
        let speak = spoken(&h.step(delta(turn, "The sea is two miles away. Take the road. ")))[0].0;
        for clause in 0..2 {
            h.step(Input::Voice(VoiceEvent::ClauseReady {
                speak,
                clause,
                chars: 20,
                samples: 100,
            }));
        }
        h.step(Input::User(UserInput::SetMute(true)));
        let stopped = PlaybackEvent::Stopped { speak, clause: 0, samples_played: heard };
        h.step(Input::Playback(stopped));
        h.step(starts_over(turn));
        h.step(delta(turn, "It is two miles. "));
        let again = format!("{AGAIN} It is two miles.");
        let line = if heard > 0 { again.as_str() } else { "It is two miles." };
        assert_eq!(h.hud_line(), Some(line), "{heard}");
    }
}

/// The same on the HUD's line, whenever the user mutes.
#[test]
fn the_line_keeps_what_came_before_a_tool_call_and_not_what_came_anew() {
    for muted_at in 0..4 {
        for unsure in [false, true] {
            let mut h = if unsure { talking() } else { Harness::new() };
            let words = if unsure { "and streams" } else { "Eileen, when do we leave?" };
            let mute = |h: &mut Harness, at| {
                if muted_at == at {
                    mute_unheard(h);
                }
            };
            let turn = ask_brain(&mut h, words);
            mute(&mut h, 0);
            h.step(delta(turn, "Let me check that.\n\n"));
            mute(&mut h, 1);
            h.step(dispatch(turn));
            mute(&mut h, 2);
            h.step(delta(turn, "It is two. At f"));
            mute(&mut h, 3);
            assert_eq!(h.hud_line(), Some("Let me check that. It is two."));
            h.step(starts_over(turn));
            h.step(delta(turn, "At four. "));
            let line = h.hud_line();
            assert_eq!(line, Some("Let me check that. At four."), "{muted_at}, {unsure}");
        }
    }
}

/// What broke off is gone too when the new message is a tool call alone, and what comes after that
/// is of another one.
#[test]
fn a_message_that_comes_anew_as_a_tool_call_alone_leaves_nothing_of_the_first() {
    let first = "The sea is two miles away. Take ";
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(delta(turn, first));
    h.step(starts_over(turn));
    h.step(dispatch(turn));
    // Broken off once more before she could say that she starts again.
    h.step(delta(turn, "It "));
    h.step(starts_over(turn));
    assert_eq!(said(&h.step(delta(turn, "It is two miles.\n\n"))), [AGAIN, "It is two miles."]);
    assert!(said(&h.step(done(turn))).is_empty(), "nothing is left to say");

    let mut h = muted();
    let turn = ask(&mut h, "how far is the sea?");
    h.step(delta(turn, &format!("{first}\n---hud---\n| Road |\n| Ri")));
    h.step(starts_over(turn));
    assert_eq!(
        (h.hud_line(), panel(&h)),
        (Some("The sea is two miles away. Take"), Some("| Road |"))
    );
    h.step(dispatch(turn));
    assert_eq!((h.hud_line(), panel(&h)), (Some("Thinking..."), None));
    h.step(delta(turn, "It is two miles.\n\n"));
    assert_eq!(h.hud_line(), Some("It is two miles."));
}

/// The user had that answer, and what comes in its place would be on the panel too.
#[test]
fn an_answer_that_the_user_closed_ends_in_silence_when_it_starts_over() {
    for ends in [true, false] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        h.step(delta(turn, "\n---hud---\n| Nile |\n"));
        h.step(Input::User(UserInput::Hud { input: HudInput::DismissPanel, physical: true }));
        h.step(starts_over(turn));
        h.step(delta(turn, "\n---hud---\n| Amazon |\n"));
        assert_eq!(panel(&h), None, "it does not come up again");
        let effects = if ends { h.step(done(turn)) } else { fail_until_the_end(&mut h, turn).1 };
        assert!(said(&effects).is_empty(), "{effects:?}");
    }
}

/// She says that she starts again only before words, and what the first one showed goes with it.
#[test]
fn an_answer_that_starts_over_with_nothing_to_say_or_to_show_leaves_nothing_of_the_first() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(delta(turn, "The sea is two miles away.\n---hud---\n| Road |\n| Ri"));
    assert_eq!(panel(&h), Some("| Road |"));
    h.step(starts_over(turn));
    assert_eq!(panel(&h), Some("| Road |"), "until the second one comes");
    assert!(said(&h.step(delta(turn, "It is"))).is_empty(), "no words yet");
    assert_eq!(panel(&h), None);
    assert_eq!(said(&h.step(done(turn))), [AGAIN, "It is"]);

    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(delta(turn, "The sea is two miles away. "));
    h.step(starts_over(turn));
    let mut effects = h.step(delta(turn, "...\n---hud---\n| Road |\n"));
    effects.extend(h.step(done(turn)));
    assert!(said(&effects).is_empty(), "{effects:?}");
    assert_eq!(panel(&h), Some("| Road |"));
}

#[test]
fn an_answer_that_was_to_start_over_and_did_not_ends_as_it_broke_off() {
    let first = "The sea is two miles away. Take ";
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(delta(turn, first));
    h.step(starts_over(turn));
    assert_eq!(said(&fail_until_the_end(&mut h, turn).1), [ALL]);

    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    h.step(delta(turn, first));
    h.step(starts_over(turn));
    h.step(served(turn));
    assert!(said(&h.step(done(turn))).is_empty(), "the second one had no words");
}
