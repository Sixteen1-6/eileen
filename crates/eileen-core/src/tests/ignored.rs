//! Turns that may not be for Eileen, through `Core::step` (BUILD.md sections 2.3, 2.8 and
//! 2.12): the `[addressee: unsure]` mark, `---ignore---` however it arrives, and what a turn
//! the brain ignored leaves behind.

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::core_io::{AudioCmd, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainExit, BrainSlot};
use eileen_contracts::hud::HudInput;
use eileen_contracts::ids::TurnId;
use eileen_contracts::jobs::{Cost, TurnSource};
use eileen_contracts::speech::VoiceEvent;
use serde_json::json;

use super::jobs::{BRAIN, addressed, dispatch, dispatch_from, tool_reply};
use super::screen::hint;
use super::steering::{control, job_args, row};
use super::{Harness, ask_brain, brain_turn, cli, delta, done, events, spoken, timer_set, typed};
use crate::CoreConfig;

const MARK: &str = "[addressee: unsure]";

/// A core whose conversation window has just opened, after it told the time.
pub(super) fn talking() -> Harness {
    talking_about("and lakes")
}

/// The same, where `words` are a follow-up too.
fn talking_about(words: &'static str) -> Harness {
    let mut h = Harness::with(CoreConfig::default(), vec!["and streams", words]);
    let speak = spoken(&h.say("Eileen, what time is it?"))[0].0;
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 13, samples: 1_000 }));
    h.step(Input::Playback(PlaybackEvent::Drained { speak }));
    h.wait(1_000);
    h
}

fn heard(effects: &[Effect]) -> Vec<&str> {
    events(effects)
        .into_iter()
        .filter_map(
            |e| if let BusEvent::Heard { text } = e { Some(text.get().as_str()) } else { None },
        )
        .collect()
}

fn ignored(effects: &[Effect]) -> bool {
    events(effects)
        .iter()
        .any(|e| matches!(e, BusEvent::TurnRouted { route: TurnRoute::Ignored, .. }))
}

fn exited() -> Input {
    Input::Brain(BrainEvent::Exited {
        which: BrainSlot::Primary,
        instance: 1,
        code: Some(1),
        reason: BrainExit::Other,
    })
}

fn failed(turn: TurnId) -> Input {
    Input::Brain(BrainEvent::TurnDone {
        instance: 1,
        turn,
        cost: Cost::default(),
        context_tokens: 0,
        is_error: true,
    })
}

/// How a brain turn ends: it fails, the brain's process exits, or it is done.
const ENDS: [fn(TurnId) -> Input; 3] = [failed, |_| exited(), done];

/// The brain answers "and streams" with `reply`, whole or `split` into characters, until `end`:
/// the turn, and what came of it since it was sent.
fn replied(
    h: &mut Harness,
    reply: &str,
    split: bool,
    end: fn(TurnId) -> Input,
) -> (TurnId, Vec<Effect>) {
    let turn = ask_brain(h, "and streams");
    (turn, streamed(h, turn, reply, split, end))
}

/// What comes of `reply` to `turn`, as above.
fn streamed(
    h: &mut Harness,
    turn: TurnId,
    reply: &str,
    split: bool,
    end: fn(TurnId) -> Input,
) -> Vec<Effect> {
    let mut effects = Vec::new();
    if split {
        for c in reply.chars() {
            effects.extend(h.step(delta(turn, &c.to_string())));
        }
    } else {
        effects.extend(h.step(delta(turn, reply)));
    }
    effects.extend(h.step(end(turn)));
    effects
}

#[test]
fn only_a_turn_the_gate_passed_on_a_score_is_marked_unsure() {
    let mut h = talking();
    let effects = h.say("and streams");
    let (_, message) = brain_turn(&effects).unwrap();
    assert!(message.ends_with(&format!("[heard] and streams\n        {MARK}")), "{message}");
    assert!(heard(&effects).is_empty(), "the words wait for the brain: {effects:?}");

    let mut h = talking();
    let named = h.say("Eileen, and streams");
    let message = brain_turn(&named).unwrap().1;
    assert!(!message.contains(MARK), "named: {message}");
    assert_eq!(heard(&named), ["Eileen, and streams"]);
    for input in [typed("and streams"), cli("and streams")] {
        let effects = talking().step(input);
        let message = brain_turn(&effects).unwrap().1;
        assert!(!message.contains(MARK), "typed or sent: {message}");
    }
}

/// The recognizer writes "Eileen" as two words now and then, and nobody has to say it twice for
/// that. Outside the window as well, where nothing but the name passes a question.
#[test]
fn a_near_miss_of_the_name_goes_to_the_brain_marked_unsure() {
    let mut h = Harness::with(CoreConfig::default(), vec![]);
    let effects = h.say("I lean, what's the capital of France?");
    let (turn, message) = brain_turn(&effects).unwrap();
    assert!(message.contains("I lean, what's the capital of France?"), "as heard: {message}");
    assert!(message.contains(MARK), "{message}");
    assert!(heard(&effects).is_empty(), "the words wait for the brain: {effects:?}");
    let answered = streamed(&mut h, turn, "Paris. It has been for long.", false, done);
    assert!(!spoken(&answered).is_empty(), "{answered:?}");

    let mut h = Harness::with(CoreConfig::default(), vec![]);
    let turn = ask_brain(&mut h, "I lean toward the blue one");
    let effects = streamed(&mut h, turn, "---ignore---", false, done);
    assert!(spoken(&effects).is_empty() && ignored(&effects), "{effects:?}");
    assert_eq!(h.greyed(), Some((turn, "I lean toward the blue one")));

    let mut h = Harness::with(CoreConfig::default(), vec![]);
    let effects = h.say("I mean, what's the capital of France?");
    assert_eq!(brain_turn(&effects), None, "ordinary words are no near miss");
}

/// Whole, split anywhere, and wherever it stands in the reply.
#[test]
fn an_ignored_turn_is_never_spoken_shown_or_known_and_its_words_are_greyed() {
    for reply in [
        "---ignore---",
        "\n  ---ignore---\n",
        "That was not for me.\n---ignore---",
        "That was not for me.\n---ignore---\nMore text. And more.",
        "That was not for me.\n---\n---ignore---",
        "That was not for me. ---ignore---",
        "That was not for me. ---ignore---.\nMore text. And more.",
        "Hmm...---ignore---\n",
        "Hmm\u{2026} ---ignore---",
        "That was not for me.\n`---ignore---`",
        "Not for me. `---ignore---`",
        "Not for me ---ignore---",
        "Not for me.\n```\n---ignore---\n```",
        "Not for me. ---IGNORE---",
        "**---Ignore---**",
        "---ignore--- That was not for me.",
        "I answer only ---ignore--- and stay quiet.",
        "Not me.\n---\n---ignore---\nSo a b c d e f g h i j k l m n o p q r s t u v w x y z then on.",
        "---ignore---\n---hud---\n# Streams\n",
    ] {
        for split in [false, true] {
            let mut h = talking();
            let (turn, effects) = replied(&mut h, reply, split, done);
            assert!(spoken(&effects).is_empty(), "{reply:?} {split}: {effects:?}");
            assert!(heard(&effects).is_empty(), "{reply:?} {split}: {effects:?}");
            assert!(ignored(&effects), "{reply:?} {split}: {effects:?}");
            assert_eq!(h.greyed(), Some((turn, "and streams")), "{reply:?} {split}");
            assert_eq!(h.hud_line(), None, "{reply:?} {split}");
            assert!(h.hud.as_ref().unwrap().panel.is_none(), "{reply:?} {split}");
        }
    }
}

/// Its line need not end first, and what came before it in the same delta is no answer.
#[test]
fn the_marker_counts_the_moment_it_is_complete() {
    for deltas in [
        &["Hmm ---ignore---"][..],
        &["Not for me. You meant somebody else. ---ignore---"],
        &["Not for me. You meant somebody else. ---ign", "ore---"],
        &["Not for me. That is all.\n---\n---ign", "ore---"],
        &["Not for me. (", "`", "---ignore---`)"],
    ] {
        let mut h = talking();
        let turn = ask_brain(&mut h, "and streams");
        let mut effects = Vec::new();
        for text in deltas {
            effects.extend(h.step(delta(turn, text)));
        }
        assert!(ignored(&effects), "{deltas:?}: {effects:?}");
        assert!(heard(&effects).is_empty() && spoken(&effects).is_empty(), "{effects:?}");
        assert_eq!(h.greyed(), Some((turn, "and streams")), "{deltas:?}");
        let effects = h.step(dispatch(turn));
        assert!(tool_reply(&effects).unwrap().0, "{deltas:?}, refused: {effects:?}");
    }
}

/// The brain was about to ignore it, so what came before is no answer.
#[test]
fn a_reply_cut_off_inside_the_marker_is_ignored() {
    for reply in [
        "---ign",
        "`---ign",
        "\u{201c}---ignore--",
        "```\n---i",
        "Not for me. ---ign",
        "Not for me. ---ignore--",
        "Not for me.\n---Ignore--",
        "Not for me.\n---\n---ign",
        "Not for me.\n----ignore--",
    ] {
        for end in ENDS {
            let mut h = talking();
            let (turn, effects) = replied(&mut h, reply, true, end);
            assert!(ignored(&effects) && heard(&effects).is_empty(), "{reply:?}: {effects:?}");
            assert!(spoken(&effects).is_empty(), "{reply:?}: {effects:?}");
            assert_eq!(h.greyed(), Some((turn, "and streams")), "{reply:?}");
        }
    }

    // On the screen it is only text.
    let mut h = talking();
    let (_, effects) = replied(&mut h, "They feed rivers.\n---hud---\n# A\n---ign", true, done);
    assert_eq!(heard(&effects), ["and streams"]);
    assert!(!ignored(&effects) && h.greyed().is_none(), "{effects:?}");
}

/// Punctuation, an empty screen part and the text after a Markdown rule say nothing, and neither
/// does a failure, about whom the words were for: they show, or the turn would leave no trace.
#[test]
fn an_unsure_turn_with_no_answer_is_not_ignored_and_its_words_are_greyed() {
    let long = format!("---\n{}", "word ".repeat(40));
    for reply in [
        "",
        "...",
        "\u{2026}",
        "(",
        "```\n",
        "\u{201c}---",
        "---\nText",
        &long,
        "---hud---",
        "```\n---hud---\n",
        "---hud---\n---\n",
    ] {
        for (which, end) in ENDS.into_iter().enumerate() {
            for split in [false, true] {
                let mut h = talking();
                let (turn, effects) = replied(&mut h, reply, split, end);
                let said: Vec<_> =
                    spoken(&effects).into_iter().flat_map(|(_, clauses)| clauses).collect();
                // As a sure turn: it failed, or its process exited, or it is done.
                let expected: &[&str] = match which {
                    0 => &["Sorry, I could not get an answer to that."],
                    1 => &["The Claude session that answers your questions stopped, so I am \
                            restarting it: ask me again in a moment."],
                    _ => &[],
                };
                assert_eq!(said, expected, "{reply:?} {which}");
                assert!(heard(&effects).is_empty(), "{reply:?} {which}: {effects:?}");
                let reasons = events(&effects).into_iter().filter_map(|e| {
                    if let BusEvent::TurnRouted { reason, .. } = e {
                        Some(reason.as_str())
                    } else {
                        None
                    }
                });
                assert_eq!(reasons.collect::<Vec<_>>(), ["no_answer"], "{reply:?} {which}");
                assert_eq!(h.greyed(), Some((turn, "and streams")), "{reply:?} {which}");
                assert!(h.hud.as_ref().unwrap().panel.is_none(), "{reply:?} {which}");
            }
        }
    }
}

#[test]
fn an_unsure_turn_whose_request_was_refused_shows_its_words_greyed() {
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    let refused = control(turn, json!({ "job": { "name": "it" }, "action": "cancel" }));
    let mut effects = h.step(refused);
    assert!(tool_reply(&effects).unwrap().0, "there is no job: {effects:?}");
    effects.extend(h.step(done(turn)));
    assert!(heard(&effects).is_empty() && !ignored(&effects), "{effects:?}");
    assert_eq!(h.greyed(), Some((turn, "and streams")));
    let click = UserInput::Hud { input: HudInput::RunHeardLine { turn }, physical: true };
    assert!(brain_turn(&h.step(Input::User(click))).is_some(), "a click runs them");
}

/// Greyed, its words could start the job a second time.
#[test]
fn a_turn_that_acted_can_not_be_ignored_after() {
    let control =
        |turn, action| control(turn, json!({ "job": { "name": "it" }, "action": action }));
    for action in [
        json!(null),
        json!("focus"),
        json!("cancel"),
        json!({ "steer": { "text": "and streams" } }),
        json!({ "reroute": { "depth": "deep" } }),
    ] {
        let mut h = talking();
        let first = ask_brain(&mut h, "Eileen, make the hello file");
        h.step(dispatch(first));
        h.step(done(first));
        let turn = ask_brain(&mut h, "and streams");
        let start = action.is_null();
        let effects = h.step(if start { dispatch(turn) } else { control(turn, action) });
        assert!(!tool_reply(&effects).unwrap().0, "accepted: {effects:?}");
        assert_eq!(heard(&effects), ["and streams"]);
        let mut effects = h.step(delta(turn, "---ignore---\nOn it."));
        effects.extend(h.step(done(turn)));
        assert!(!ignored(&effects) && h.greyed().is_none(), "{effects:?}");
        assert_eq!(spoken(&effects)[0].1, ["On it."], "the marker is skipped");
    }
}

/// Sent again with the next words, its request would start the job a second time.
#[test]
fn a_turn_that_acted_is_not_asked_again_with_the_next_words() {
    for first in ["Eileen, make the hello file", "and streams"] {
        for (next, mark) in [("and lakes", MARK), ("Eileen, and a readme", "")] {
            let mut h = talking();
            let turn = ask_brain(&mut h, first);
            assert!(!tool_reply(&h.step(dispatch(turn))).unwrap().0, "{first}: accepted");
            let (turn, message) = brain_turn(&h.say(next)).unwrap();
            let sent = format!("[heard] {next}\n        {mark}");
            assert!(message.ends_with(sent.trim_end()), "{first}: {message}");
            let mut effects = h.step(delta(turn, "---ignore---"));
            effects.extend(h.step(done(turn)));
            let unsure = !mark.is_empty();
            assert_eq!(spoken(&effects).is_empty(), unsure, "{first}: {effects:?}");
            assert_eq!(h.greyed(), unsure.then_some((turn, next)), "{first}");
        }
    }
}

/// The brain that was told to ignore, and then failed, still said so.
#[test]
fn an_ignored_turn_that_fails_gets_no_apology() {
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    h.step(delta(turn, "---ignore---\n"));
    let effects = h.step(failed(turn));
    assert!(spoken(&effects).is_empty(), "{effects:?}");
    assert!(h.greyed().is_some());
}

#[test]
fn a_sure_turn_can_not_be_ignored() {
    let say = |reply: &str, split: bool| {
        let mut h = talking();
        let turn = brain_turn(&h.step(typed("tell me about streams"))).unwrap().0;
        let effects = streamed(&mut h, turn, reply, split, done);
        assert!(!ignored(&effects) && h.greyed().is_none(), "{reply:?}: {effects:?}");
        let clauses = spoken(&effects).into_iter().flat_map(|(_, clauses)| clauses);
        clauses.collect::<Vec<_>>().join(" ")
    };
    let text = "I answer only `---ignore---` and stay quiet.";
    assert_eq!(say(text, false), "I answer only and stay quiet.", "it is left out");
    let sorry = "Sorry, I could not get an answer to that.";
    for alone in [
        "---ignore---",
        "**---ignore---**.",
        "\u{201c}---ignore---\u{201d}\n",
        "(---ignore---)",
        "[---ignore---]",
        "---ignore---!",
        "- ---ignore---",
        "> ---ignore---",
        "---ignore---,",
        "(---ign",
        "... ---ignore---",
        "(\n---ignore---\n)",
        "```\n---ignore---\n```",
        "...\n---\n---ign",
        "\u{1f44d}\n",
    ] {
        for split in [false, true] {
            assert_eq!(say(alone, split), sorry, "{alone:?} {split}");
        }
    }
    for split in [false, true] {
        assert_eq!(say("---ignore---\nThey feed rivers.", split), "They feed rivers.");
    }

    // The brain's own job is an answer: nothing failed, and she says what she started.
    let mut h = talking();
    let turn = ask_brain(&mut h, "Eileen, make the hello file");
    h.step(dispatch(turn));
    h.step(delta(turn, "---ignore---"));
    let effects = h.step(done(turn));
    let (_, clauses) = spoken(&effects).remove(0);
    assert_eq!(clauses, ["Started the hello file."], "{effects:?}");
}

#[test]
fn a_reply_with_no_sentence_end_is_kept_back_for_thirty_words_at_most() {
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    for word in 1..30 {
        let effects = h.step(delta(turn, "word "));
        assert!(effects.is_empty(), "{word}: {effects:?}");
    }
    let effects = h.step(delta(turn, "word "));
    assert_eq!(heard(&effects), ["and streams"]);
    assert_eq!(spoken(&effects).len(), 1, "{effects:?}");
}

/// The only end a stalled brain has yet: its process exits.
#[test]
fn a_brain_that_dies_with_text_kept_back_says_it() {
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    let effects = h.step(delta(turn, "Streams feed rivers. "));
    assert!(effects.is_empty(), "{effects:?}");
    let effects = h.step(exited());
    assert_eq!(spoken(&effects)[0].1, ["Streams feed rivers."]);
    assert_eq!(heard(&effects), ["and streams"]);
}

#[test]
fn an_unsure_turn_is_answered_once_its_first_sentence_is_over() {
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    let effects = h.step(delta(turn, "Streams feed rivers. "));
    assert!(effects.is_empty(), "the marker may still come: {effects:?}");
    let effects = h.step(delta(turn, "They"));
    assert_eq!(heard(&effects), ["and streams"], "it was for Eileen");
    assert_eq!(spoken(&effects)[0].1, ["Streams feed rivers."]);
    let effects = h.step(delta(turn, " start small."));
    assert!(heard(&effects).is_empty(), "known once");
    assert!(!ignored(&h.step(done(turn))) && h.greyed().is_none());

    // A shorter reply is spoken when it ends, and one for the screen shows at once.
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    let effects = h.step(delta(turn, "They feed rivers."));
    assert!(effects.is_empty(), "{effects:?}");
    let effects = h.step(done(turn));
    assert_eq!(spoken(&effects)[0].1, ["They feed rivers."]);
    assert_eq!(heard(&effects), ["and streams"]);

    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    let effects = h.step(delta(turn, "---hud---\n# Streams\n"));
    assert_eq!(heard(&effects), ["and streams"]);
    assert!(h.hud.as_ref().unwrap().panel.is_some(), "the screen part shows");
}

/// Too late to unsay it, but nothing more is said, and no `Ignored` route follows its `Heard`.
#[test]
fn a_marker_after_the_answer_began_stops_the_speech() {
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    let effects = h.step(delta(turn, "Streams feed rivers. They start small.\n"));
    let speak = spoken(&effects)[0].0;
    let effects = h.step(delta(turn, "---ignore---\n"));
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{effects:?}");
    assert!(!ignored(&effects), "its words are on the bus: {effects:?}");
    assert_eq!(h.greyed(), Some((turn, "and streams")));
    let effects = h.step(delta(turn, "More. And more."));
    assert!(spoken(&effects).is_empty(), "{effects:?}");
}

/// The part she had not said yet would come back when the device reports its position.
#[test]
fn a_reply_cut_by_a_mute_does_not_return_after_a_late_marker() {
    for ignore in [false, true] {
        let mut h = talking();
        let turn = ask_brain(&mut h, "and streams");
        let speak = spoken(&h.step(delta(turn, "Streams feed rivers. They")))[0].0;
        let ready = VoiceEvent::ClauseReady { speak, clause: 0, chars: 20, samples: 1_000 };
        h.step(Input::Voice(ready));
        h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 400 }));
        h.step(Input::User(UserInput::SetMute(true)));
        if ignore {
            h.step(delta(turn, " start small. ---ignore---"));
        }
        let stopped = PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 };
        h.step(Input::Playback(stopped));
        assert_eq!(h.hud_line(), (!ignore).then_some("feed rivers."), "{ignore}");
    }
}

#[test]
fn a_reply_shown_as_a_line_is_taken_back_by_a_late_marker() {
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    h.step(Input::User(UserInput::SetMute(true)));
    h.step(delta(turn, "Streams feed rivers. They start small.\n"));
    assert!(h.hud_line().is_some());
    h.step(delta(turn, "---ignore---\n"));
    assert_eq!(h.hud_line(), None);
}

/// An answer shown while she was muted can still be read through room talk. Under a question that
/// is surely for her, or that the brain took as such, it would pass for the answer to that.
#[test]
fn only_a_question_surely_for_eileen_takes_an_older_line_away() {
    let older = "Rivers carry water.";
    for (question, line) in [("and streams", Some(older)), ("Eileen, and streams", None)] {
        let mut h = talking();
        h.step(Input::User(UserInput::SetMute(true)));
        let turn = brain_turn(&h.step(typed("what is a river"))).unwrap().0;
        h.step(delta(turn, older));
        h.step(done(turn));
        h.step(Input::User(UserInput::SetMute(false)));
        assert_eq!(h.hud_line(), Some(older));
        let turn = ask_brain(&mut h, question);
        assert_eq!(h.hud_line(), line, "{question}");
        h.step(dispatch(turn));
        assert_eq!(h.hud_line(), None, "{question}: the brain acted on it");
    }
}

/// The window counts from the user's last words to Eileen, so words not for her leave it alone.
#[test]
fn only_an_answered_unsure_turn_counts_for_the_window_and_the_topic() {
    for (reply, counts) in [("---ignore---", false), ("They feed rivers.", true)] {
        let mut h = talking();
        let (window, topic) = (h.core.window, h.core.hud.topic());
        let turn = ask_brain(&mut h, "and streams");
        assert_eq!((h.core.window, h.core.hud.topic()), (window, topic), "not known yet");
        h.step(delta(turn, reply));
        h.step(done(turn));
        assert_eq!(h.core.window != window, counts, "{reply}");
        assert_eq!(h.core.hud.topic() == Some(turn), counts, "{reply}");
    }
}

#[test]
fn acting_on_an_unsure_turn_answers_it_and_an_ignored_turn_can_not_act() {
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    h.step(delta(turn, "On it. "));
    let effects = h.step(dispatch(turn));
    assert_eq!(heard(&effects), ["and streams"]);
    assert_eq!(spoken(&effects)[0].1, ["On it."], "what was kept back is said");
    assert!(!tool_reply(&effects).unwrap().0, "the job started: {effects:?}");

    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    h.step(delta(turn, "---ignore---"));
    let effects = h.step(dispatch(turn));
    assert!(tool_reply(&effects).unwrap().0, "refused: {effects:?}");
    assert!(!events(&effects).iter().any(|e| matches!(e, BusEvent::JobAccepted { .. })));
}

#[test]
fn the_next_turn_leaves_ignored_words_behind_and_a_sure_part_makes_a_merged_turn_sure() {
    let mut h = talking();
    let turn = ask_brain(&mut h, "and streams");
    h.step(delta(turn, "---ignore---"));
    let effects = h.say("Eileen, what about lakes");
    assert!(effects.contains(&Effect::Brain(BrainCmd::Interrupt { slot: BrainSlot::Primary })));
    let message = brain_turn(&effects).unwrap().1;
    assert!(message.contains("[heard] Eileen, what about lakes"), "{message}");

    let mut h = talking();
    ask_brain(&mut h, "and streams");
    let message = brain_turn(&h.say("and lakes")).unwrap().1;
    assert!(message.contains("and streams and lakes") && message.contains(MARK), "{message}");

    for (first, second) in
        [("Eileen, tell me about rivers", "and streams"), ("and streams", "Eileen, and rivers")]
    {
        let mut h = talking();
        ask_brain(&mut h, first);
        let effects = h.say(second);
        let (turn, message) = brain_turn(&effects).unwrap();
        assert!(message.contains(&format!("[heard] {first} {second}")), "{message}");
        assert!(!message.contains(MARK), "an ignored reply would drop the request: {message}");
        assert_eq!(h.core.hud.topic(), Some(turn), "{second}");
        assert!(!heard(&effects).contains(&"and streams"), "never surely for Eileen");
    }
}

/// A command takes nothing on from the reply it stops, so the words would leave no trace.
#[test]
fn an_unsure_turn_a_command_drops_shows_its_words_greyed() {
    let no_answer = |effects: &[Effect], turn| {
        let routed = BusEvent::TurnRouted { route: TurnRoute::Brain, reason: "no_answer".into() };
        assert!(events(effects).contains(&&routed), "{turn}: {effects:?}");
        assert!(!ignored(effects) && !heard(effects).contains(&"and streams"), "{effects:?}");
    };
    for command in ["what time is it", "stop", "mute", "cancel", "off the record"] {
        let mut h = talking();
        let turn = ask_brain(&mut h, "and streams");
        h.step(delta(turn, "Streams feed rivers."));
        let effects = h.say(command);
        no_answer(&effects, turn);
        assert_eq!(h.greyed(), Some((turn, "and streams")), "{command}");
        assert!(h.step(delta(turn, " They start small.")).is_empty(), "{command}: it is over");
    }

    // The rest of an earlier reply replaces it, and so does a command before it was even sent.
    for sent in [true, false] {
        let mut h = talking();
        let first = ask_brain(&mut h, "Eileen, tell me about rivers");
        let speak = spoken(&h.step(delta(first, "Rivers carry water to the sea. ")))[0].0;
        let ready = VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 1_000 };
        h.step(Input::Voice(ready));
        h.say("and streams");
        let turn = TurnId::from_parts(h.turns, u128::from(h.turns) + 77);
        if sent {
            let stopped = PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 };
            assert_eq!(brain_turn(&h.step(Input::Playback(stopped))).unwrap().0, turn);
        }
        let effects = h.say("go on");
        no_answer(&effects, turn);
        assert_eq!(h.greyed(), Some((turn, "and streams")), "{sent}");
    }

    // Words surely for Eileen are known already.
    let mut h = talking();
    ask_brain(&mut h, "Eileen, tell me about rivers");
    h.say("what time is it");
    assert!(h.greyed().is_none());
}

/// A job's row is on disk, so it holds what `Heard` may, not the words that rode along.
#[test]
fn a_job_keeps_only_the_words_surely_for_eileen() {
    let fast = |turn| {
        let mut args = job_args("research", "the price check");
        args["model"] = json!("fast");
        dispatch_from(BRAIN, addressed(turn), args)
    };
    let (rivers, sent) = ("Eileen, and rivers", "Eileen, and lakes");
    for (said, kept) in [
        (&["and streams"][..], "and streams"),
        (&["and streams", rivers], rivers),
        (&[rivers, "and streams"], rivers),
        (&[rivers, "and streams", sent], "Eileen, and rivers Eileen, and lakes"),
        (&["and streams", "and lakes"], "and lakes"),
    ] {
        let mut h = talking();
        let turns: Vec<_> = said.iter().map(|words| ask_brain(&mut h, words)).collect();
        let effects = h.step(fast(*turns.last().unwrap()));
        let job = events(&effects).into_iter().find_map(|e| {
            if let BusEvent::JobAccepted { job, .. } = e { Some(*job) } else { None }
        });
        let words = row(&h, job.expect("accepted")).override_words;
        assert_eq!(words.as_ref().map(|words| words.get().as_str()), Some(kept), "{said:?}");
    }
}

/// They were sent as one turn, so they are greyed, and run again, as one.
#[test]
fn merged_unsure_words_are_greyed_and_run_whole() {
    let mut h = talking();
    ask_brain(&mut h, "and streams");
    let turn = brain_turn(&h.say("and lakes")).unwrap().0;
    h.step(delta(turn, "---ignore---"));
    h.step(done(turn));
    assert_eq!(h.greyed(), Some((turn, "and streams and lakes")));
    let click = UserInput::Hud { input: HudInput::RunHeardLine { turn }, physical: true };
    let message = brain_turn(&h.step(Input::User(click))).unwrap().1;
    assert!(message.contains("[heard] and streams and lakes"), "{message}");

    let mut h = talking();
    ask_brain(&mut h, "and streams");
    let turn = brain_turn(&h.say("and lakes")).unwrap().0;
    h.step(delta(turn, "They feed them."));
    assert_eq!(heard(&h.step(done(turn))), ["and lakes"], "each turn is heard as its own");
}

/// The HUD's pipe has room for only so much of them.
#[test]
fn long_greyed_words_are_cut_on_the_hud_and_a_click_runs_them_whole() {
    let words = ["and \"streams\""; 200].join(" ");
    let mut h = talking_about(words.replace('"', "").leak());
    let turn = ask_brain(&mut h, &words);
    h.step(delta(turn, "---ignore---"));
    let (_, shown) = h.greyed().unwrap();
    assert!(words.starts_with(shown.strip_suffix(" ...").unwrap()), "{shown}");
    assert!(serde_json::to_string(shown).unwrap().len() <= 1_024 + 2, "with its quotes: {shown}");
    let click = UserInput::Hud { input: HudInput::RunHeardLine { turn }, physical: true };
    let message = brain_turn(&h.step(Input::User(click))).unwrap().1;
    assert!(message.ends_with(&format!("[heard] {words}")), "{message}");
}

#[test]
fn the_rest_of_a_reply_cut_by_words_not_for_eileen_is_said_after_all() {
    let mut h = talking();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let speak = spoken(&h.step(delta(turn, "Rivers carry water to the sea. ")))[0].0;
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 1_000 }));
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 400 }));
    let effects = h.say("and streams");
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{effects:?}");
    let stopped = PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 };
    let turn = brain_turn(&h.step(Input::Playback(stopped))).unwrap().0;
    let effects = h.step(delta(turn, "---ignore---"));
    assert_eq!(spoken(&effects)[0].1, ["water to the sea."], "{effects:?}");
    assert!(spoken(&h.step(done(turn))).is_empty(), "once");
}

#[test]
fn greyed_words_leave_after_thirty_seconds_and_the_users_click_runs_them() {
    let ignore = |h: &mut Harness| {
        let turn = ask_brain(h, "and streams");
        let effects = h.step(delta(turn, "---ignore---\n"));
        h.step(done(turn));
        (turn, timer_set(&effects).expect("a timer for the greyed words"))
    };
    let clicked = |turn, physical| {
        Input::User(UserInput::Hud { input: HudInput::RunHeardLine { turn }, physical })
    };
    let click = |turn| clicked(turn, true);

    let mut h = talking();
    let (turn, (timer, at)) = ignore(&mut h);
    assert_eq!(at.0, (h.now_ms + 30_000) * 1_000_000);
    h.wait(30_000);
    h.step(Input::Timer(timer));
    assert!(h.greyed().is_none(), "gone");
    assert!(h.step(click(turn)).is_empty(), "and forgotten");

    let mut h = talking();
    let (turn, _) = ignore(&mut h);
    assert!(h.step(click(TurnId::from_parts(9, 9))).is_empty(), "another line's click");
    assert_eq!(hint(&h), None);
    assert!(h.step(clicked(turn, false)).is_empty(), "a click no mouse made");
    assert_eq!(h.greyed(), Some((turn, "and streams")), "runs nothing and keeps the line");
    let why = "I can't tell that this click was yours, so I leave those words alone. If they were \
               for me, say them again with my name.";
    assert_eq!(hint(&h), Some(why));
    let (next, _) = ignore(&mut h);
    assert_eq!(h.greyed(), Some((next, "and streams")));
    assert_eq!(hint(&h), None, "nobody has clicked on these");
    h.step(clicked(next, false));
    assert_eq!(hint(&h), Some(why));
    let effects = h.step(click(next));
    let (again, message) = brain_turn(&effects).expect("asked again");
    assert_ne!(again, next);
    assert!(message.contains("[heard] and streams") && !message.contains(MARK), "{message}");
    assert_eq!(heard(&effects), ["and streams"]);
    assert!(
        events(&effects)
            .iter()
            .any(|e| matches!(e, BusEvent::TurnStarted { source: TurnSource::Hud, .. }))
    );
    assert!(h.greyed().is_none(), "no longer greyed");
    assert_eq!(hint(&h), None, "nor is there anything to tell of");
    assert!(h.step(click(next)).is_empty(), "a double click runs it once");
}
