//! A turn for Eileen that the brain ends with nothing said, through `Core::step` (BUILD.md section
//! 2.3): she says what the brain did for it, or that she has no answer, and never nothing.

use eileen_contracts::connectors::SidecarEvent;
use eileen_contracts::core_io::{Effect, Input, UserInput};
use eileen_contracts::harness::{BrainEvent, BrainExit, BrainSlot, WorkerEvent};
use eileen_contracts::ids::{JobId, TurnId, Untrusted, WorkerSessionId};
use eileen_contracts::jobs::{Cost, PlanUsage, TurnSource};
use serde_json::{Value, json};

use super::jobs::{
    BRAIN, accepted, addressed, dispatch, dispatch_from, started_session, tool_reply, worker_ready,
};
use super::steering::{announcements, control, job_args, start};
use super::{Harness, ask_brain, brain_turn, cli, delta, done, speech, spoken, typed};
use crate::CoreConfig;

const SORRY: &str = "Sorry, I could not get an answer to that.";

/// The turn ends with an error of the CLI's.
fn failed(turn: TurnId) -> Input {
    Input::Brain(BrainEvent::TurnDone {
        instance: 1,
        turn,
        cost: Cost::default(),
        context_tokens: 0,
        is_error: true,
    })
}

/// The brain's process ends under the turn, and it is known why.
fn signed_out(_: TurnId) -> Input {
    Input::Brain(BrainEvent::Exited {
        which: BrainSlot::Primary,
        instance: 1,
        code: Some(1),
        reason: BrainExit::SignedOut,
    })
}

/// Every end of a turn: it is done, it fails, or its process exits.
const ENDS: [fn(TurnId) -> Input; 3] = [done, failed, signed_out];

/// The clauses a step began to speak.
fn said(effects: &[Effect]) -> Vec<String> {
    spoken(effects).into_iter().flat_map(|(_, clauses)| clauses).collect()
}

/// A core with one job, "the river report", that a worker runs.
fn with_a_job() -> Harness {
    let mut h = Harness::new();
    start(&mut h, "research", "the river report");
    h
}

/// A tool call of the brain's in a turn, with its arguments.
type Call = fn(TurnId, Value) -> Input;

/// What the brain can do to that job, or for a new one, and what Eileen says about it.
fn actions() -> Vec<(Call, Value, &'static str)> {
    let job = |action: Value| json!({ "job": { "name": "river report" }, "action": action });
    let new: Call = |turn, args| dispatch_from(BRAIN, addressed(turn), args);
    let mut agents = job_args("coding", "flaky tests");
    agents["fanout"] = json!(3);
    vec![
        (new, job_args("general", "the hello file"), "Started the hello file."),
        (new, agents, "Started three Claude workers on flaky tests."),
        (control, job(json!("focus")), "Following the river report now."),
        (control, job(json!("cancel")), "Cancelled the river report."),
        (control, job(json!({ "steer": { "text": "add maps" } })), "Told the river report."),
        (
            control,
            job(json!({ "reroute": { "depth": "deep" } })),
            "Moved the river report to the strong model.",
        ),
    ]
}

#[test]
fn a_turn_that_ends_with_nothing_said_gets_the_apology() {
    // Nothing at all, white space, and a screen part with nothing in it.
    for reply in ["", " \n\n", "---hud---", "---hud---\n \n", "---ignore---"] {
        for aloud in [true, false] {
            let mut h = Harness::new();
            let words = "Eileen, what is a river";
            let asked = if aloud { h.say(words) } else { h.step(typed(words)) };
            let turn = brain_turn(&asked).expect("routed to the brain").0;
            assert!(said(&h.step(delta(turn, reply))).is_empty(), "{reply:?}");
            assert_eq!(said(&h.step(done(turn))), [SORRY], "{reply:?}");
            assert!(h.step(delta(turn, "Water that flows.")).is_empty(), "the turn is over");
        }
    }
}

/// No voice can say them, so they would be met with silence, and they are no answer to read either.
#[test]
fn marks_with_no_letter_or_digit_are_no_answer() {
    let marks = [
        "...",
        "\u{1f44d}\n",
        "**\n",
        "```\n```",
        "- - - - - - - -",
        "---hud---\n```\n```\n",
        "...\n---hud---\n---\n",
    ];
    let cases = [(false, false), (false, true), (true, false), (true, true)];
    for (reply, (acts, muted)) in marks.iter().flat_map(|m| cases.map(|case| (*m, case))) {
        let case = format!("{reply:?}, acts {acts}, muted {muted}");
        let mut h = Harness::new();
        h.step(Input::User(UserInput::SetMute(muted)));
        let turn = brain_turn(&h.step(typed("make the hello file"))).unwrap().0;
        if acts {
            h.step(dispatch(turn));
        }
        let mut heard = said(&h.step(delta(turn, reply)));
        heard.extend(said(&h.step(done(turn))));
        let told = if acts { "Started the hello file." } else { SORRY };
        if muted {
            assert_eq!((heard, h.hud_line()), (vec![], Some(told)), "{case}");
        } else {
            assert_eq!(heard, [told], "{case}");
        }
        assert_eq!(h.hud.and_then(|state| state.panel), None, "{case}: nothing to see");
    }
}

#[test]
fn what_the_brain_did_is_said_when_it_says_nothing_about_it() {
    for (call, args, sentence) in actions() {
        for (which, end) in ENDS.into_iter().enumerate() {
            let mut h = with_a_job();
            let turn = ask_brain(&mut h, "Eileen, do something about the river report");
            let effects = h.step(call(turn, args.clone()));
            assert!(!tool_reply(&effects).unwrap().0, "{sentence}: accepted: {effects:?}");
            assert!(said(&effects).is_empty(), "{sentence}: the brain may still say so");
            assert_eq!(said(&h.step(end(turn))), [sentence], "end {which}");
        }
    }
}

#[test]
fn all_the_brain_did_in_a_turn_is_said_up_to_a_maximum() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, make the notes");
    for name in ["one", "two"] {
        let args = job_args("general", &format!("note {name}"));
        assert!(!tool_reply(&h.step(dispatch_from(BRAIN, addressed(turn), args))).unwrap().0);
    }
    assert_eq!(said(&h.step(done(turn))), ["Started note one.", "Started note two."]);

    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, make many notes");
    for note in 0..12 {
        let args = job_args("general", &format!("note {note}"));
        assert!(!tool_reply(&h.step(dispatch_from(BRAIN, addressed(turn), args))).unwrap().0);
    }
    assert_eq!(said(&h.step(done(turn))).len(), 8, "no more than she keeps");
}

/// What happens to a job of the brain's before its turn ends, and is not the brain's doing.
type Since = fn(JobId, WorkerSessionId) -> Input;

/// A job can end while the brain still works on its turn.
#[test]
fn a_job_the_brain_started_is_told_by_what_became_of_it() {
    let cancelled: Since = |job, _| Input::User(UserInput::CancelJob(job));
    let stopped: Since = |_, session| Input::Worker(session, WorkerEvent::Exited { code: None });
    let finished: Since = |_, session| {
        let summary = Untrusted::new(String::new());
        let ended = WorkerEvent::TurnDone { cost: Cost::default(), is_error: false, summary };
        Input::Worker(session, ended)
    };
    let nothing_found = "I couldn't find an answer for the hello file.";
    for (kind, since, told, later) in [
        ("general", cancelled, "Cancelled the hello file.", vec![]),
        ("general", finished, "Started the hello file.", vec!["The hello file is done."]),
        (
            "general",
            stopped,
            "Started the hello file.",
            vec!["The hello file failed: the worker stopped before it finished."],
        ),
        ("deep_answer", cancelled, "Cancelled the hello file.", vec![]),
        ("deep_answer", finished, nothing_found, vec![]),
    ] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, make the hello file");
        let args = job_args(kind, "the hello file");
        let effects = h.step(dispatch_from(BRAIN, addressed(turn), args));
        let (job, session) = (accepted(&effects).unwrap().0, started_session(&effects).unwrap());
        h.step(Input::Worker(session, worker_ready()));
        assert!(said(&h.step(since(job, session))).is_empty(), "{kind}: the brain may say so");
        let ended = h.step(done(turn));
        assert_eq!(said(&ended), [told], "{kind}");
        h.hear(&ended);
        assert_eq!(announcements(&mut h), later, "{kind}, {told}");
    }
}

#[test]
fn of_the_jobs_the_brain_started_those_cancelled_since_are_told_only_when_all_are() {
    for (cancelled, told) in
        [(1, vec!["Started note two."]), (2, vec!["Cancelled note one.", "Cancelled note two."])]
    {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, make two notes");
        let mut jobs = Vec::new();
        for note in ["note one", "note two"] {
            let effects = h.step(dispatch_from(BRAIN, addressed(turn), job_args("general", note)));
            jobs.push(accepted(&effects).unwrap().0);
        }
        for job in &jobs[..cancelled] {
            h.step(Input::User(UserInput::CancelJob(*job)));
        }
        assert_eq!(said(&h.step(done(turn))), told);
    }
}

/// The brain changes its mind about a job it started in the same turn, or tells it more.
#[test]
fn what_the_brain_did_to_one_job_is_told_once() {
    let steer = |text: &str| json!({ "steer": { "text": text } });
    for (actions, told) in [
        (vec![json!("cancel")], vec!["Cancelled the hello file."]),
        (
            vec![json!({ "reroute": { "depth": "deep" } })],
            vec!["Moved the hello file to the strong model."],
        ),
        (
            vec![steer("make it blue"), steer("add a title")],
            vec!["Started the hello file.", "Told the hello file."],
        ),
    ] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, make the hello file");
        h.step(dispatch(turn));
        for action in actions {
            let args = json!({ "job": { "name": "hello file" }, "action": action });
            assert!(!tool_reply(&h.step(control(turn, args))).unwrap().0, "{told:?}");
        }
        assert_eq!(said(&h.step(done(turn))), told);
    }
}

#[test]
fn a_brain_that_speaks_for_itself_is_not_repeated() {
    for before in [true, false] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, make the hello file");
        let mut effects = Vec::new();
        if before {
            effects.extend(h.step(delta(turn, "On it. ")));
        }
        effects.extend(h.step(dispatch(turn)));
        if !before {
            effects.extend(h.step(delta(turn, "On it. ")));
        }
        effects.extend(h.step(done(turn)));
        assert_eq!(said(&effects), ["On it."], "said before: {before}");
    }
}

#[test]
fn a_request_that_was_refused_is_no_answer() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, cancel the river report");
    let args = json!({ "job": { "name": "river report" }, "action": "cancel" });
    assert!(tool_reply(&h.step(control(turn, args))).unwrap().0, "there is no job");
    assert_eq!(said(&h.step(done(turn))), [SORRY]);
}

/// The worker `session` is done, with this to say.
fn found(session: WorkerSessionId, summary: &str) -> Input {
    let summary = Untrusted::new(summary.to_owned());
    let ended = WorkerEvent::TurnDone { cost: Cost::default(), is_error: false, summary };
    Input::Worker(session, ended)
}

/// The user says `words`, and all the brain does about them so far is to start a lookup that nobody
/// asked for, which it may do once she has answered a deep question.
pub(super) fn looked_up_unasked(words: &str) -> (Harness, TurnId, WorkerSessionId) {
    let mut config = CoreConfig::default();
    config.config.anticipation.enabled = true;
    let mut h = Harness::with(config, vec!["and streams"]);
    let (_, session) = start(&mut h, "deep_answer", "rivers");
    h.step(Input::Worker(session, worker_ready()));
    let answered = h.step(found(session, "They run to the sea."));
    h.hear(&answered);
    let room = PlanUsage { five_hour_pct: Some(10), ..PlanUsage::default() };
    h.step(Input::Brain(BrainEvent::RateLimit(room)));

    let turn = ask_brain(&mut h, words);
    let mut args = job_args("deep_answer", "streams");
    args["anticipated"] = json!(true);
    let effects = h.step(dispatch_from(BRAIN, addressed(turn), args));
    let lookup = started_session(&effects).expect("the lookup was accepted");
    h.step(Input::Worker(lookup, worker_ready()));
    (h, turn, lookup)
}

/// The brain took words that may be room talk as meant for her, by starting a lookup with them, so
/// they are not greyed. Nobody asked for that lookup and she tells nobody of it, so she has to say
/// that she has no answer.
#[test]
fn words_that_only_got_a_lookup_nobody_asked_for_get_the_apology() {
    let (mut h, turn, _) = looked_up_unasked("and streams");
    assert_eq!(said(&h.step(done(turn))), [SORRY]);
    assert_eq!(h.greyed(), None, "they were for Eileen");
}

/// A deep answer takes the place of the reply that promised it. What a lookup nobody asked for found
/// is only a hint, so the brain still has to answer.
#[test]
fn what_a_lookup_nobody_asked_for_found_leaves_the_question_to_be_answered() {
    let (mut h, turn, lookup) = looked_up_unasked("Eileen, I like streams");
    let effects = h.step(found(lookup, "They feed rivers."));
    assert!(!effects.iter().any(|e| matches!(e, Effect::Brain(_))), "{effects:?}");
    assert_eq!(said(&h.step(delta(turn, "I like them too. "))), ["I like them too."]);
}

/// An answered deep question allows one lookup nobody asked for, and that lookup uses it up. It
/// sits here for `looked_up_unasked`, which leaves a turn with that one lookup made.
#[test]
fn a_second_lookup_nobody_asked_for_is_refused() {
    let (mut h, turn, _) = looked_up_unasked("and streams");
    let mut args = job_args("deep_answer", "lakes");
    args["anticipated"] = json!(true);
    let effects = h.step(dispatch_from(BRAIN, addressed(turn), args));
    let refused = "I can't start an anticipated lookup now.".to_owned();
    assert_eq!(tool_reply(&effects), Some((true, refused)), "the lookup used it up");
    assert_eq!(started_session(&effects), None, "no second lookup starts");
}

#[test]
fn a_turn_that_ends_with_nothing_said_while_she_is_muted_shows_it() {
    let mut h = Harness::new();
    h.step(Input::User(UserInput::SetMute(true)));
    for (acts, line) in [(false, SORRY), (true, "Started the hello file.")] {
        let turn = brain_turn(&h.step(typed("make the hello file"))).unwrap().0;
        if acts {
            h.step(dispatch(turn));
        }
        assert!(said(&h.step(done(turn))).is_empty(), "nothing is spoken");
        assert_eq!(h.hud_line(), Some(line));
    }
}

/// No earcon says so while she is muted, and a second question can end in the words of the first.
#[test]
fn a_question_while_she_can_not_speak_shows_that_it_was_taken() {
    let muted = Input::User(UserInput::SetMute(true));
    let speech_down = speech(SidecarEvent::Exited { code: Some(1) });
    for quiet in [muted, speech_down] {
        let mut h = Harness::new();
        h.step(quiet);
        for question in ["what is a river", "what is a lake"] {
            let turn = brain_turn(&h.step(typed(question))).unwrap().0;
            assert_eq!(h.hud_line(), Some("Thinking..."), "{question}");
            assert!(said(&h.step(done(turn))).is_empty(), "nothing is spoken");
            assert_eq!(h.hud_line(), Some(SORRY), "{question}");
        }
    }
}

#[test]
fn a_question_shows_that_it_was_taken_only_while_she_can_not_speak() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, what is a river?");
    assert_eq!(h.hud_line(), None, "the earcon said so");
    h.step(Input::User(UserInput::SetMute(true)));
    assert_eq!(h.hud_line(), Some("Thinking..."), "the answer will be shown");
    h.step(Input::User(UserInput::SetMute(false)));
    assert_eq!(h.hud_line(), None, "the answer will be heard");
    assert_eq!(said(&h.step(delta(turn, "Water that flows. "))), ["Water that flows."]);
}

/// One that the turn may not give, "unmute", and "go on" with nothing to play change nothing about
/// a question that waits for its answer.
#[test]
fn a_command_that_changes_nothing_leaves_the_question_to_be_answered() {
    let refused: [fn(&mut Harness) -> Vec<Effect>; 4] = [
        |h| h.step(cli("unmute")),
        |h| h.turn_from(&TurnSource::ClaudeSession, "cancel the hello file"),
        |h| h.step(typed("unmute")),
        |h| h.step(typed("go on")),
    ];
    for (which, command) in refused.into_iter().enumerate() {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, what is a river?");
        let effects = command(&mut h);
        assert!(brain_turn(&effects).is_none(), "command {which} is no question: {effects:?}");
        assert_eq!(
            said(&h.step(delta(turn, "Water that flows. "))),
            ["Water that flows."],
            "{which}"
        );
    }
}
