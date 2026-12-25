//! Invariant 19 while no speaker plays Eileen: what is a sign then, and what has to be on the HUD.

use eileen_contracts::bus::TurnRoute;
use eileen_contracts::core_io::{Effect, Input, PlaybackEvent};
use eileen_contracts::ids::TraceCtx;

use super::{
    History, answers, asks, broken, other, routed, says, says_text, sent, shows, speak, stopped,
    stopped_reply, stops, stops_reply, takes, turn,
};

/// The device that played her is gone, and there is no other.
const LOST: Input = Input::Playback(PlaybackEvent::Stalled);

/// There is one again.
const BACK: Input = Input::Playback(PlaybackEvent::DeviceChanged);

/// The device plays the first of what she says to turn `n`.
fn plays(n: u64) -> Input {
    let speak = speak(n);
    Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 1_200 })
}

/// What the device says of the end of what she says to turn `n`, or of a stop or a pause in it. A
/// device that is gone may say so too.
fn ends(n: u64) -> [Input; 3] {
    let (speak, clause, samples_played) = (speak(n), 0, 1_200);
    [
        PlaybackEvent::Paused { speak, clause, samples_played },
        PlaybackEvent::Stopped { speak, clause, samples_played },
        PlaybackEvent::Drained { speak },
    ]
    .map(Input::Playback)
}

/// Nobody hears an earcon that no speaker plays. An older line may stay for a question that may not
/// be for Eileen, as nobody may be waiting for an answer to that one.
#[test]
fn an_earcon_is_a_sign_only_while_a_speaker_plays_it() {
    let cue = Some("Thinking...");
    let older = Some("It rains.");
    for (reports, reason, line, taken) in [
        (vec![LOST], "brain", None, false),
        (vec![LOST], "brain", older, false),
        (vec![LOST], "brain", cue, true),
        (vec![LOST], "addressee_unsure", None, false),
        (vec![LOST], "addressee_unsure", older, true),
        (vec![LOST], "addressee_unsure", Some("It snows."), false),
        (vec![LOST, BACK], "brain", None, true),
        (vec![LOST, plays(8)], "brain", None, true),
        (vec![LOST, plays(8), LOST], "brain", None, false),
        ([vec![LOST], ends(8).into()].concat(), "brain", None, false),
        (vec![LOST, other()], "brain", None, false),
    ] {
        let mut history = History::default();
        assert_eq!(history.step(&other(), vec![shows(older, None)]), Ok(()), "from before");
        for report in &reports {
            assert_eq!(history.step(report, vec![]), Ok(()), "{reports:?}");
        }
        let mut effects = asks(1);
        effects[0] = routed(1, TurnRoute::Brain, reason);
        effects.push(shows(line, None));
        let found = history.step(&other(), effects);
        if taken {
            assert_eq!(found, Ok(()), "{reports:?} {reason} {line:?}");
        } else {
            broken(found, "nothing said so");
        }
    }
    // The older line is no cue, so nothing has to keep it there until the question is asked.
    let mut waits = History::default();
    assert_eq!(waits.step(&LOST, vec![stops(), shows(older, None)]), Ok(()), "she was speaking");
    let mut effects = takes(1);
    effects[0] = routed(1, TurnRoute::Brain, "addressee_unsure");
    assert_eq!(waits.step(&other(), effects), Ok(()), "the device still has to report");
    let asked = vec![stopped(), sent(1), shows(Some("It rains. A lot."), None)];
    assert_eq!(waits.step(&other(), asked), Ok(()));
    // Without an earcon there is no such question: Eileen is muted, in a call or not listening.
    let mut deaf = History::default();
    assert_eq!(deaf.step(&LOST, vec![shows(older, None)]), Ok(()));
    let route = routed(1, TurnRoute::Brain, "addressee_unsure");
    broken(deaf.step(&other(), vec![route, sent(1)]), "nothing said so");
}

/// What she had not said when the speaker went has to be on the HUD's line once her speech is over,
/// unless she says something else then or the user has asked or told her something newer.
#[test]
fn what_no_speaker_took_of_her_words_is_shown() {
    let over = |shown: Vec<(TraceCtx, Effect)>| [vec![stopped_reply(1)], shown].concat();
    let line = |text: &str| vec![shows(Some(text), None)];
    for (effects, there) in [
        (line("rs carry water."), true),
        (line("Rivers carry water. They feed lakes."), true),
        (vec![], false),
        (line("Thinking..."), false),
        (line("They feed lakes."), false),
        (vec![shows(None, Some("Rivers carry water."))], false),
        (vec![says_text(2, "It is noon.")], true),
    ] {
        let mut history = History::asked();
        assert_eq!(history.step(&answers(turn(1)), vec![says(1)]), Ok(()), "she begins");
        assert_eq!(history.step(&plays(1), vec![]), Ok(()), "and is heard");
        assert_eq!(history.step(&LOST, vec![stops_reply(1)]), Ok(()), "where is not known yet");
        let effects = over(effects);
        let found = history.step(&other(), effects.clone());
        if there {
            assert_eq!(found, Ok(()), "{effects:?}");
        } else {
            broken(found, "no speaker took \"rs carry water.\"");
        }
    }
    // It is asked of what the speaker went under, and of nothing else.
    let stop = || vec![stops_reply(1), stopped_reply(1)];
    let newer = |route: TurnRoute, reason: &str| {
        let taken = vec![routed(2, route, reason), shows(Some("Thinking..."), None)];
        let asks = (route == TurnRoute::Brain).then(|| sent(2));
        let over = [stopped_reply(1)].into_iter().chain(asks).collect();
        vec![(LOST, vec![stops_reply(1)]), (other(), taken), (other(), over)]
    };
    for (steps, there) in [
        (vec![(plays(1), stop())], true),
        (vec![(plays(1), vec![stops_reply(1)]), (LOST, vec![stopped_reply(1)])], true),
        (vec![(LOST, stop())], false),
        (vec![(LOST, [stop(), line("rs carry water.")].concat()), (LOST, vec![])], true),
        // What the user asks or tells her next takes its place, but not a command that does not.
        (newer(TurnRoute::FastPath, "what_time"), true),
        (newer(TurnRoute::Brain, "brain"), true),
        (newer(TurnRoute::FastPath, "unmute"), false),
        (newer(TurnRoute::FastPath, "go_on"), false),
        (newer(TurnRoute::Brain, "no_answer"), false),
    ] {
        let mut history = History::asked();
        assert_eq!(history.step(&answers(turn(1)), vec![says(1)]), Ok(()), "she begins");
        let found =
            steps.iter().try_for_each(|(input, effects)| history.step(input, effects.clone()));
        if there {
            assert_eq!(found, Ok(()), "{steps:?}");
        } else {
            broken(found, "no speaker took");
        }
    }
    // Marks have no sound, so nothing of them is owed.
    let mut marks = History::asked();
    assert_eq!(marks.step(&answers(turn(1)), vec![says_text(1, "Well...")]), Ok(()));
    assert_eq!(marks.step(&LOST, stop()), Ok(()), "she had said \"Well\"");
}

/// All its clauses count, whenever each came. What she said before it does not, and only its own
/// end settles it.
#[test]
fn what_no_speaker_took_is_of_one_utterance() {
    let she_says = |utterances: &[(u64, &str)]| {
        let mut history = History::asked();
        for &(n, text) in utterances {
            assert_eq!(history.step(&answers(turn(1)), vec![says_text(n, text)]), Ok(()), "{text}");
        }
        history
    };
    let two = [(1, "Rivers carry water."), (1, "They feed lakes.")];
    for (utterances, line, there) in [
        (two, "rs carry water. They feed lakes.", true),
        (two, "They feed lakes.", false),
        ([(1, "Rivers carry water."), (2, "It is noon.")], "s noon.", true),
        ([(1, "Rivers carry water."), (2, "It is noon.")], "Rivers carry water.", false),
    ] {
        let n = utterances[1].0;
        let over = vec![stops_reply(n), stopped_reply(n), shows(Some(line), None)];
        let found = she_says(&utterances).step(&LOST, over);
        if there {
            assert_eq!(found, Ok(()), "{line}");
        } else {
            broken(found, "no speaker took");
        }
    }
    let mut history = she_says(&[(1, "Rivers carry water.")]);
    assert_eq!(history.step(&LOST, vec![stops_reply(1)]), Ok(()), "where is not known yet");
    assert_eq!(history.step(&other(), vec![stopped_reply(2)]), Ok(()), "another one is over");
    broken(history.step(&other(), vec![stopped_reply(1)]), "no speaker took \"rs carry water.\"");
}
