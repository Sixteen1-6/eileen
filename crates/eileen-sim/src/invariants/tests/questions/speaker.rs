//! Invariant 19 while no speaker plays Eileen: what is a sign then, how soon she stops, and what
//! has to be on the HUD.

use eileen_contracts::bus::{BusEvent, SpeakCause, TurnRoute};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, PlaybackEvent, Record};
use eileen_contracts::hud::{HudJob, MicState};
use eileen_contracts::ids::{Personal, TraceCtx, Untrusted};
use eileen_contracts::jobs::{JobKind, JobStatus};

use super::{
    History, answers, asks, broken, done, greys, hud, in_job, job, other, report, routed, saved,
    says, says_clauses, says_text, sent, sent_with, shows, speak, stopped, stopped_reply, stops,
    stops_reply, takes, turn, writes,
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
    // The line may say no more than how many jobs ended in a call.
    let mut after_a_call = History::default();
    let ended = shows(Some("During the call, 2 jobs completed."), None);
    assert_eq!(after_a_call.step(&LOST, vec![ended]), Ok(()));
    let mut effects = asks(1);
    effects[0] = routed(1, TurnRoute::Brain, "addressee_unsure");
    assert_eq!(after_a_call.step(&other(), effects), Ok(()));
    // Without an earcon there is no such question: Eileen is muted, in a call or not listening.
    let mut deaf = History::default();
    assert_eq!(deaf.step(&LOST, vec![shows(older, None)]), Ok(()));
    let route = routed(1, TurnRoute::Brain, "addressee_unsure");
    broken(deaf.step(&other(), vec![route, sent(1)]), "nothing said so");
}

/// A command came in the moment before the device reported, so its answer was still to be said when
/// somebody talked. The HUD has that answer, and none of what she was saying before.
#[test]
fn the_answer_to_a_command_that_she_had_yet_to_say_may_come_with_other_talk() {
    let answer = "It's 3:05 pm.";
    for (stops_first, commanded, line, fine) in [
        (true, true, answer, true),
        (true, true, "They carry water.", false),
        (true, false, answer, false),
        (false, true, answer, false),
    ] {
        let mut history = History::default();
        let talk = vec![says_text(9, "Rivers are long. They carry water.")];
        assert_eq!(history.step(&other(), talk), Ok(()));
        let lost = if stops_first { vec![stops()] } else { vec![] };
        assert_eq!(history.step(&LOST, lost), Ok(()));
        if commanded {
            let command = routed(2, TurnRoute::FastPath, "what_time");
            assert_eq!(history.step(&other(), vec![command]), Ok(()));
        }
        let mut effects = takes(1);
        effects[0] = routed(1, TurnRoute::Brain, "addressee_unsure");
        effects.push(shows(Some(line), None));
        let found = history.step(&other(), effects);
        if fine {
            assert_eq!(found, Ok(()));
        } else {
            broken(found, "nothing said so");
        }
    }
}

/// What comes, and what the core does about each.
type Steps = Vec<(Input, Vec<(TraceCtx, Effect)>)>;

/// Goes on with `steps`. They keep the rules, or break the one that says so.
fn judge(mut history: History, steps: &Steps, breaks: Option<&str>) {
    let found = steps.iter().try_for_each(|(input, effects)| history.step(input, effects.clone()));
    let Some(says) = breaks else {
        assert_eq!(found, Ok(()), "{steps:?}");
        return;
    };
    assert!(found.is_err(), "{says} after {steps:?}");
    broken(found, says);
}

/// She said "Rive" in answer to question 1 when the speaker went, and the HUD has the rest.
fn cut_off() -> History {
    let mut history = History::asked_unsure();
    let rest = vec![stops_reply(1), stopped_reply(1), shows(Some("rs carry water."), None)];
    for (input, effects) in [(answers(turn(1)), vec![says(1)]), (plays(1), vec![]), (LOST, rest)] {
        assert_eq!(history.step(&input, effects), Ok(()), "{input:?}");
    }
    history
}

/// The user's words for turn `n` are known to be meant for Eileen.
fn hears(n: u64) -> (TraceCtx, Effect) {
    let text = Personal::new("and lakes".to_owned());
    (super::in_turn(turn(n)), Effect::Emit(BusEvent::Heard { text }))
}

/// Going on says nothing to anyone, and keeps the rest from the HUD.
#[test]
fn she_does_not_go_on_when_nobody_can_hear_her() {
    for (stops_first, by_ms, in_time) in
        [(false, 100, true), (false, 101, false), (true, 101, true)]
    {
        let mut history = History::asked();
        assert_eq!(history.step(&answers(turn(1)), vec![says(1)]), Ok(()), "she begins");
        let stop = if stops_first { vec![stops_reply(1)] } else { vec![] };
        assert_eq!(history.step(&plays(1), stop), Ok(()), "and is heard");
        for later in [LOST, BACK, LOST] {
            assert_eq!(history.step(&later, vec![]), Ok(()), "counted from the first loss");
        }
        history.now_ms = by_ms;
        let found = history.step(&other(), vec![]);
        if in_time {
            assert_eq!(found, Ok(()), "by {by_ms} ms");
        } else {
            broken(found, "it is not over by 101 ms");
        }
    }
}

/// What she had not said when the speaker went has to be on the HUD's line once her speech is over,
/// unless she says it again then or the user has asked or told her something newer.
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
        (vec![says_text(2, "It is noon.")], false),
        (vec![says_text(2, "Rivers carry water.")], true),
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

/// It is all that the user has of those words, so it stays until something takes its place.
#[test]
fn what_no_speaker_took_stays_on_the_line() {
    let unsure = "[heard] and lakes\n        [addressee: unsure]";
    let gone = || shows(None, None);
    let asks_unsure = || {
        let mut effects = takes(2);
        effects[0] = routed(2, TurnRoute::Brain, "addressee_unsure");
        effects.push(sent_with(2, unsure));
        effects
    };
    let command = |reason: &str| vec![routed(2, TurnRoute::FastPath, reason), gone()];
    for (steps, may_go) in [
        (vec![(other(), vec![gone()])], false),
        (vec![(other(), vec![shows(Some("Rivers carry water. They feed lakes."), None)])], true),
        (vec![(other(), vec![says_text(2, "It is noon."), gone()])], false),
        (vec![(other(), vec![says_text(2, "rs carry water."), gone()])], true),
        (vec![(BACK, vec![gone()])], false),
        (vec![(BACK, vec![]), (other(), vec![says_text(2, "It is noon."), gone()])], true),
        (vec![(other(), command("what_time"))], true),
        (vec![(other(), command("unmute"))], false),
        (vec![(other(), command("go_on"))], false),
        // Room talk takes nothing away, unless the brain or the core has something to say to it.
        (vec![(other(), asks_unsure()), (other(), vec![gone()])], false),
        (vec![(other(), asks_unsure()), (other(), vec![hears(3), gone()])], false),
        (vec![(other(), asks_unsure()), (other(), vec![hears(2), gone()])], true),
        (vec![(other(), asks_unsure()), (done(turn(2)), vec![says(2), gone()])], true),
        // The brain says that the words it answers were not for Eileen.
        (vec![(writes(turn(1), "\n---ignore---"), vec![greys(1), gone()])], true),
        (vec![(writes(turn(1), " Of course."), vec![greys(1), gone()])], false),
    ] {
        judge(cut_off(), &steps, (!may_go).then_some("no speaker took \"rs carry water.\""));
    }
}

/// Someone talks in the room before the device has reported where she stopped.
#[test]
fn what_no_speaker_took_comes_in_place_of_the_cue_for_talk_that_may_not_be_for_her() {
    let unsure = "[heard] and lakes\n        [addressee: unsure]";
    let rest = "rs carry water.";
    for (reason, message, heard, breaks) in [
        ("addressee_unsure", unsure, 4, None),
        // All of it was heard, so these are older words.
        ("addressee_unsure", unsure, 19, Some("in place of the cue")),
        ("brain", "[heard] and lakes", 4, Some("in place of the cue")),
    ] {
        let mut history = History::asked();
        assert_eq!(history.step(&answers(turn(1)), vec![says(1)]), Ok(()), "she begins");
        let mut over = stopped_reply(1);
        if let Effect::Emit(BusEvent::SpeakingStopped { heard_chars, .. }) = &mut over.1 {
            *heard_chars = heard;
        }
        let mut taken = takes(2);
        taken[0] = routed(2, TurnRoute::Brain, reason);
        taken.push(shows(Some("Thinking..."), None));
        let asked = vec![over, sent_with(2, message), shows(Some(rest), None)];
        let steps = vec![(LOST, vec![stops_reply(1)]), (other(), taken), (other(), asked)];
        judge(history, &steps, breaks);
    }
}

/// The brain does not know that nobody hears it, and writes on.
#[test]
fn the_end_of_an_answer_follows_what_no_speaker_took_of_it() {
    let (first, then) = ("Rivers carry water.", "Rivers carry water. They feed  lakes.");
    for (heard, line, there) in [
        (4, Some("rs carry water. They feed lakes."), true),
        (4, Some("rs carry water. They feed lakes. During the call, 1 job completed."), true),
        (4, Some("rs carry water."), false),
        // All that she had said was heard.
        (20, Some("They feed lakes."), true),
        (20, None, false),
    ] {
        let mut history = History::asked();
        let over = BusEvent::SpeakingStopped {
            speak: speak(1),
            heard_chars: heard,
            interrupted: true,
            resumed: false,
        };
        let over = (TraceCtx::default(), Effect::Emit(over));
        assert_eq!(history.step(&writes(turn(1), first), vec![says_text(1, first)]), Ok(()));
        let rest = vec![stops_reply(1), over, shows(Some("rs carry water."), None)];
        assert_eq!(history.step(&LOST, rest), Ok(()), "{heard} characters heard");
        let more = then.strip_prefix(first).unwrap();
        assert_eq!(history.step(&writes(turn(1), more), vec![shows(line, None)]), Ok(()));
        let ended = history.step(&done(turn(1)), vec![]);
        if there {
            assert_eq!(ended, Ok(()), "{line:?}");
        } else {
            broken(ended, "did not follow on the line");
        }
    }
}

/// Only the comma of the first clause was cut, which nobody misses.
#[test]
fn the_rest_begins_at_its_first_word() {
    for (line, there) in [("and lakes hold it.", true), ("lakes hold it.", false)] {
        let mut history = History::asked();
        let says = says_clauses(1, &["Rivers carry water,", "and lakes hold it."]);
        assert_eq!(history.step(&answers(turn(1)), vec![says]), Ok(()));
        let mut over = stopped_reply(1);
        if let Effect::Emit(BusEvent::SpeakingStopped { heard_chars, .. }) = &mut over.1 {
            *heard_chars = 18;
        }
        let rest = history.step(&LOST, vec![stops_reply(1), over, shows(Some(line), None)]);
        if there {
            assert_eq!(rest, Ok(()), "{line}");
        } else {
            broken(rest, "no speaker took \"and lakes hold it.\"");
        }
    }
}

/// Her question about paid credits has a place of its own on the HUD, so it can be asked anew in
/// fewer words.
#[test]
fn her_question_about_credits_is_said_again_in_other_words() {
    let question = "Your plan's limit is used up. Shall I go on with them?";
    for (words, there) in [("Shall I go on with usage credits?", true), ("It's noon.", false)] {
        let mut history = History::asked();
        assert_eq!(history.step(&answers(turn(1)), vec![says_text(1, question)]), Ok(()));
        let cut = question.get(4..).unwrap();
        let over = vec![stops_reply(1), stopped_reply(1), shows(Some(cut), None)];
        assert_eq!(history.step(&LOST, over), Ok(()));
        let again = history.step(&other(), vec![says_text(1, words), shows(None, None)]);
        if there {
            assert_eq!(again, Ok(()));
        } else {
            broken(again, "no speaker took");
        }
    }
}

/// With nothing else to go on with, "go on" is for her question about paid credits. By then the user
/// could read what was on the line.
#[test]
fn go_on_brings_her_question_about_credits_in_the_place_of_the_line() {
    let question = "Shall I go on with usage credits?";
    let go_on = || routed(2, TurnRoute::FastPath, "go_on");
    let line = |text: &str| shows(Some(text), None);
    let aloud = |text: &str| [says_text(2, text), shows(None, None)];
    for (steps, may_go) in [
        (vec![vec![go_on(), line(question)]], true),
        (vec![[vec![go_on()], aloud(question).into()].concat()], true),
        // Neither is anything else, nor is her question without a "go on" or after another step.
        (vec![vec![go_on(), line("It is noon.")]], false),
        (vec![[vec![go_on()], aloud("It is noon.").into()].concat()], false),
        (vec![vec![line(question)]], false),
        (vec![aloud(question).into()], false),
        (vec![vec![go_on()], vec![line(question)]], false),
        // It leaves what it says again itself.
        (
            vec![vec![go_on(), line(&format!("rs carry water. {question}"))], vec![line("Hm.")]],
            false,
        ),
    ] {
        let steps = steps.into_iter().map(|effects| (other(), effects)).collect();
        judge(cut_off(), &steps, (!may_go).then_some("no speaker took \"rs carry water.\""));
    }
    // Before the device has said where she stopped, the line does not have it yet.
    let mut early = History::asked();
    assert_eq!(early.step(&answers(turn(1)), vec![says(1)]), Ok(()), "she begins");
    let over = vec![stopped_reply(1), line(question)];
    let steps = vec![(LOST, vec![stops_reply(1)]), (other(), vec![go_on()]), (other(), over)];
    judge(early, &steps, Some("no speaker took \"rs carry water.\""));
}

/// A device can be back with nothing to say so. Only her voice finds that out.
#[test]
fn an_answer_goes_to_her_voice_before_the_line() {
    let state = |line: Option<&str>, panel: Option<&str>, mic: &MicState| {
        let mut effect = hud(line, panel);
        if let Effect::Hud(state) = &mut effect {
            state.mic = mic.clone();
        }
        (TraceCtx::default(), effect)
    };
    let listens = |line| state(line, None, &MicState::Listening);
    let call = |on| Input::Activity(ActivityEvent::MicInUseElsewhere(on));
    let rivers = Some("Rivers carry water.");
    let one = turn(1);
    for (steps, tried) in [
        (vec![(answers(one), vec![listens(rivers)])], false),
        (vec![(answers(one), vec![says(1), listens(rivers)])], true),
        (vec![(answers(one), vec![says(1)]), (LOST, vec![listens(rivers)])], true),
        (vec![(LOST, vec![]), (answers(one), vec![listens(rivers)])], false),
        (vec![(answers(one), vec![state(None, rivers, &MicState::Listening)])], true),
        // She may not speak, or has no voice.
        (vec![(answers(one), vec![state(rivers, None, &MicState::Muted)])], true),
        (
            vec![
                (other(), vec![state(None, None, &MicState::SpeechRestarting)]),
                (other(), vec![listens(None)]),
                (answers(one), vec![listens(rivers)]),
            ],
            true,
        ),
        (vec![(call(true), vec![]), (answers(one), vec![listens(rivers)])], true),
        (vec![(call(false), vec![]), (answers(one), vec![listens(rivers)])], false),
        // It is about an answer, not about what else comes on the line.
        (vec![(other(), vec![listens(Some("The report is done."))])], true),
        (vec![(answers(one), vec![listens(Some("During the call, 1 job failed."))])], true),
    ] {
        let mut history = History::default();
        assert_eq!(history.step(&other(), vec![listens(None)]), Ok(()), "she listens");
        assert_eq!(history.step(&other(), asks(1)), Ok(()), "asked");
        judge(history, &steps, (!tried).then_some("that she did not say"));
    }
    // One that was asked in a call or without her speech process is for the HUD alone.
    for (mic, earcon) in [(MicState::Listening, false), (MicState::LoadingSpeech, true)] {
        let mut history = History::default();
        let mut effects = asks(1);
        if !earcon {
            effects.remove(1);
        }
        assert_eq!(history.step(&other(), vec![state(None, None, &mic)]), Ok(()));
        effects.push(state(Some("Thinking..."), None, &mic));
        assert_eq!(history.step(&other(), effects), Ok(()), "asked");
        assert_eq!(history.step(&answers(one), vec![listens(rivers)]), Ok(()), "{mic:?}");
    }
    // One that began on the HUD, muted, goes on there. The earcon that answers her name said alone
    // is for another turn.
    let mut history = History::default();
    let mut effects = asks(1);
    effects.push(state(None, None, &MicState::Muted));
    assert_eq!(history.step(&other(), effects), Ok(()), "asked");
    let began = state(rivers, None, &MicState::Muted);
    assert_eq!(history.step(&answers(one), vec![began]), Ok(()));
    let mut called = vec![listens(rivers), routed(2, TurnRoute::FastPath, "called")];
    called.push(takes(2).remove(1));
    assert_eq!(history.step(&other(), called), Ok(()), "unmuted and called");
    let whole = listens(Some("Rivers carry water. They feed lakes."));
    assert_eq!(history.step(&answers(one), vec![whole]), Ok(()), "the rest of it");
}

/// The job `n` of this `name` and `kind`, which turn 1 asked for, ends well or fails.
fn ends_job(n: u64, name: &str, kind: JobKind, well: bool) -> Vec<(TraceCtx, Effect)> {
    let mut row = report();
    (row.id, row.name, row.spec.kind) = (job(n), name.to_owned(), kind);
    let ctx = in_job(row.id);
    let (event, status) = if well {
        let summary = Untrusted::new("It has four pages.".to_owned());
        let completed = BusEvent::JobCompleted { job: row.id, summary, artifacts: Vec::new() };
        (completed, JobStatus::Completed)
    } else {
        (BusEvent::JobFailed { job: row.id, error: "it timed out".to_owned() }, JobStatus::Failed)
    };
    // A row that changes later in the step, such as for the focus, is no second end.
    vec![(ctx, Effect::Emit(event)), (ctx, saved(&row, status)), (ctx, saved(&row, status))]
}

/// The HUD with this line, and with news in rows beside it.
fn shows_news(line: Option<&str>, rows: &[&str]) -> (TraceCtx, Effect) {
    let (ctx, mut effect) = shows(line, None);
    if let Effect::Hud(state) = &mut effect {
        state.jobs = rows
            .iter()
            .map(|text| HudJob {
                id: job(1),
                name: String::new(),
                ordinal: None,
                route: String::new(),
                status: JobStatus::Completed,
                line: Some(Untrusted::new((*text).to_owned())),
                pct: None,
                focus: false,
                paused: false,
            })
            .collect();
    }
    (ctx, effect)
}

/// She begins to tell news of job `n`, or what the jobs of a call came to.
fn tells(n: Option<u64>, text: &str) -> Vec<(TraceCtx, Effect)> {
    let ctx = TraceCtx { job: n.map(job), ..TraceCtx::default() };
    let (speak, cause) = (speak(1), SpeakCause::Announcement);
    let event = BusEvent::Speaking { speak, cause, text: text.to_owned() };
    vec![(ctx, Effect::Emit(event)), (ctx, says_text(1, text).1)]
}

fn completes(n: u64, name: &str) -> Vec<(TraceCtx, Effect)> {
    ends_job(n, name, JobKind::General, true)
}

/// The HUD has no news of what ended.
const NO_NEWS: &str = "the HUD does not have the news of";

/// Nobody hears it until a speaker is back, and a PC may never have one.
#[test]
fn news_is_on_the_hud_while_no_speaker_works() {
    let fails = |n, name: &str| ends_job(n, name, JobKind::General, false);
    let report = || completes(1, "the report");
    let line = || shows(Some("The report is done."), None);
    let row = || shows_news(None, &["The report failed: it timed out."]);
    let four = || [completes(1, "one"), completes(2, "two"), fails(3, "three"), fails(4, "four")];
    let last_three = || shows_news(None, &["Two is done.", "Three failed", "Four failed"]);
    let told = |n, text| vec![(other(), tells(Some(n), text)), (other(), vec![stopped_reply(1)])];
    for (steps, there) in [
        (vec![(LOST, vec![]), (other(), report())], false),
        (
            vec![
                (LOST, vec![]),
                (other(), [report(), vec![line()]].concat()),
                (other(), vec![shows(None, None)]),
            ],
            false,
        ),
        (vec![(LOST, vec![]), (other(), [fails(1, "the report"), vec![row()]].concat())], true),
        // It waited for a pause when the speaker went.
        (vec![(other(), report()), (LOST, vec![])], false),
        (vec![(other(), report()), (LOST, vec![line()])], true),
        (vec![(other(), report()), (LOST, vec![]), (BACK, vec![])], false),
        (vec![(other(), report()), (BACK, vec![])], true),
        // She has told it, and with it what is older: that had no room to wait.
        (
            [vec![(other(), report())], told(1, "The report is done."), vec![(LOST, vec![])]]
                .concat(),
            true,
        ),
        (
            [vec![(other(), four()[..2].concat())], told(2, "Two is done."), vec![(LOST, vec![])]]
                .concat(),
            true,
        ),
        (vec![(other(), four().concat()), (LOST, vec![last_three()])], true),
        (vec![(other(), four()[1..].concat()), (LOST, vec![row()])], false),
        // The answer to a question that took long is on the panel, unless there is none.
        (vec![(LOST, vec![]), (other(), ends_job(1, "lakes", JobKind::DeepAnswer, true))], true),
        (vec![(LOST, vec![]), (other(), ends_job(1, "lakes", JobKind::DeepAnswer, false))], false),
    ] {
        judge(History::default(), &steps, (!there).then_some(NO_NEWS));
    }
}

/// Others of the fan-out may still fail for the same, so its own end tells of all of them.
#[test]
fn an_agent_that_failed_for_a_cause_outside_it_is_no_news_of_its_own() {
    for (error, parent, there) in [
        ("Claude could not be reached", Some(job(9)), true),
        ("Claude could not be reached", None, false),
        ("the worker reported an error", Some(job(9)), false),
    ] {
        let mut ends = ends_job(1, "agent one", JobKind::General, false);
        for (_, effect) in &mut ends {
            if let Effect::Emit(BusEvent::JobFailed { error: why, .. }) = effect {
                error.clone_into(why);
            } else if let Effect::Persist(Record::JobUpsert(row)) = effect {
                row.spec.parent = parent;
            }
        }
        let steps = vec![(LOST, vec![]), (other(), ends)];
        judge(History::default(), &steps, (!there).then_some(NO_NEWS));
    }
}

/// Two jobs of one name have the same news, so a row of the same words may stay beside it.
#[test]
fn news_that_takes_the_line_from_a_row_is_no_answer() {
    let news = "The report failed: it timed out.";
    let nothing = Some("the user was told nothing");
    // With both rows still there, the brain has written those words.
    for (rows, breaks) in [(&[news, news][..], None), (&[news], nothing), (&[], nothing)] {
        let mut history = History::default();
        let waits = shows_news(Some("Thinking..."), &[news, news]);
        assert_eq!(history.step(&other(), [asks(1), vec![waits]].concat()), Ok(()), "asked");
        judge(history, &vec![(done(turn(1)), vec![shows_news(Some(news), rows)])], breaks);
    }
}

/// The user can read it beside that answer.
#[test]
fn news_stays_on_the_hud_until_the_question_after_next() {
    let asks = |n| vec![routed(n, TurnRoute::Brain, "brain"), sent(n)];
    let cue = || shows(Some("Thinking..."), None);
    let beside = || shows_news(Some("Thinking..."), &["The report is done."]);
    let tells = || shows(Some("The report is done."), None);
    for (asked, stays) in [(1, false), (1, true), (2, false)] {
        let mut steps =
            vec![(LOST, vec![]), (other(), [completes(1, "the report"), vec![tells()]].concat())];
        for n in 1..=asked {
            let last = if n < asked || stays { beside() } else { cue() };
            steps.push((other(), [asks(n), vec![last]].concat()));
        }
        judge(History::default(), &steps, (asked == 1 && !stays).then_some(NO_NEWS));
    }
    // It came after a question that proved to be for her only then.
    let mut unsure = takes(1);
    unsure[0] = routed(1, TurnRoute::Brain, "addressee_unsure");
    unsure.push(sent(1));
    let news = [completes(1, "the report"), vec![shows(Some("The report is done."), None)]];
    for (last, stays) in [(beside(), true), (cue(), false)] {
        let steps = vec![
            (other(), unsure.clone()),
            (LOST, vec![]),
            (other(), news.concat()),
            (other(), vec![hears(1)]),
            (other(), [asks(2), vec![last]].concat()),
        ];
        judge(History::default(), &steps, (!stays).then_some(NO_NEWS));
    }
}

/// She counts them during a call and says so when it is over, whatever kind they were.
#[test]
fn what_the_jobs_of_a_call_came_to_is_on_the_hud_after_it() {
    let call = |on| Input::Activity(ActivityEvent::MicInUseElsewhere(on));
    let summary = "During the call, 1 job completed.";
    let on_it = |ended| vec![(LOST, vec![]), (call(true), vec![]), (other(), ended)];
    let deep_answer = || ends_job(1, "lakes", JobKind::DeepAnswer, true);
    for (steps, there) in [
        (on_it(completes(1, "the report")), true),
        ([on_it(completes(1, "the report")), vec![(call(false), vec![])]].concat(), false),
        ([on_it(deep_answer()), vec![(call(false), vec![])]].concat(), false),
        (
            [on_it(deep_answer()), vec![(call(false), vec![shows(Some(summary), None)])]].concat(),
            true,
        ),
        // She has said it.
        (
            vec![
                (call(true), vec![]),
                (other(), completes(1, "the report")),
                (call(false), vec![]),
                (other(), tells(None, summary)),
                (other(), vec![stopped_reply(1)]),
                (LOST, vec![]),
            ],
            true,
        ),
    ] {
        judge(History::default(), &steps, (!there).then_some(NO_NEWS));
    }
}

/// What two calls came to has the same words. The first of them may leave the HUD once the user has
/// asked for two things beside it, and what she tells after that is the other.
#[test]
fn what_the_jobs_of_each_call_came_to_is_told_once() {
    let on = |in_use| Input::Activity(ActivityEvent::MicInUseElsewhere(in_use));
    let summary = "During the call, 1 job completed.";
    let call = || {
        let ended = (other(), completes(1, "the report"));
        vec![(on(true), vec![]), ended, (on(false), vec![shows(Some(summary), None)])]
    };
    let asked = |n| {
        let line = shows(Some("Thinking... During the call, 1 job completed."), None);
        vec![(other(), vec![routed(n, TurnRoute::Brain, "brain"), sent(n), line])]
    };
    for (before, times, all_told) in [
        ([call(), call()].concat(), 1, false),
        ([call(), call()].concat(), 2, true),
        ([call(), asked(1), call()].concat(), 1, false),
        ([call(), asked(1), asked(2), call()].concat(), 1, true),
        ([call(), call(), asked(1), asked(2)].concat(), 1, true),
    ] {
        let mut steps = [vec![(LOST, vec![])], before, vec![(BACK, vec![])]].concat();
        for _ in 0..times {
            steps.push((other(), tells(None, summary)));
            steps.push((other(), vec![stopped_reply(1), shows(None, None)]));
        }
        steps.push((LOST, vec![]));
        judge(History::default(), &steps, (!all_told).then_some(NO_NEWS));
    }
}

/// Half of it is no news, so she tells it again when a speaker is back.
#[test]
fn news_that_the_lost_speaker_cut_off_is_there_whole() {
    let text = "The report is done.";
    for (told, line, there) in [
        (text, Some(text), true),
        (text, Some("report is done."), false),
        (text, None, false),
        // The answer itself is there, and says so.
        ("The answer is on the HUD.", None, true),
        // It was heard, but for a mark.
        ("The ...", None, true),
    ] {
        let mut history = History::default();
        assert_eq!(history.step(&other(), tells(Some(1), told)), Ok(()), "a speaker works");
        let over = vec![stops_reply(1), stopped_reply(1), shows(line, None)];
        let found = history.step(&LOST, over);
        if there {
            assert_eq!(found, Ok(()), "{line:?}");
        } else {
            broken(found, "the HUD does not have the news of \"the report is done.\"");
        }
    }
    // With another device by then, the rest is on the line like that of anything she says.
    let mut history = History::default();
    assert_eq!(history.step(&other(), tells(Some(1), text)), Ok(()), "a speaker works");
    assert_eq!(history.step(&LOST, vec![stops_reply(1)]), Ok(()), "where is not known yet");
    assert_eq!(history.step(&BACK, vec![]), Ok(()), "there is another");
    let rest = vec![stopped_reply(1), shows(Some("report is done."), None)];
    assert_eq!(history.step(&other(), rest), Ok(()));
    assert_eq!(history.step(&LOST, vec![]), Ok(()), "so she has told it");
    broken(history.step(&other(), vec![shows(None, None)]), "no speaker took \"report is done.\"");
}
