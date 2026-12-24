//! A turn for Eileen that the brain ends with nothing said, through `Core::step` (BUILD.md section
//! 2.3): she says what the brain did for it, or that she has no answer, and never nothing.

use eileen_contracts::connectors::SidecarEvent;
use eileen_contracts::core_io::{Effect, Input, UserInput};
use eileen_contracts::harness::{BrainEvent, BrainExit, BrainSlot, WorkerEvent};
use eileen_contracts::ids::{TurnId, Untrusted};
use eileen_contracts::jobs::{Cost, PlanUsage};
use serde_json::{Value, json};

use super::jobs::{
    BRAIN, addressed, dispatch, dispatch_from, started_session, tool_reply, worker_ready,
};
use super::steering::{control, job_args, start};
use super::{Harness, ask_brain, brain_turn, delta, done, speech, spoken, typed};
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
        (new, job_args("general", "the hello file"), "Starting the hello file."),
        (new, agents, "Starting three Claude workers on flaky tests."),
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
    assert_eq!(said(&h.step(done(turn))), ["Starting note one.", "Starting note two."]);

    let mut h = with_a_job();
    let turn = ask_brain(&mut h, "Eileen, follow it");
    for _ in 0..20 {
        let args = json!({ "job": { "name": "river report" }, "action": "focus" });
        assert!(!tool_reply(&h.step(control(turn, args))).unwrap().0);
    }
    assert_eq!(said(&h.step(done(turn))).len(), 8, "no more than she keeps");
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

/// The brain took words that may be room talk as meant for her, by starting a lookup with them, so
/// they are not greyed. Nobody asked for that lookup and she tells nobody of it, so she has to say
/// that she has no answer.
#[test]
fn words_that_only_got_a_lookup_nobody_asked_for_get_the_apology() {
    let mut config = CoreConfig::default();
    config.config.anticipation.enabled = true;
    let mut h = Harness::with(config, vec!["and streams"]);
    let (_, session) = start(&mut h, "deep_answer", "rivers");
    h.step(Input::Worker(session, worker_ready()));
    let found = WorkerEvent::TurnDone {
        cost: Cost::default(),
        is_error: false,
        summary: Untrusted::new("They run to the sea.".to_owned()),
    };
    let answered = h.step(Input::Worker(session, found));
    h.hear(&answered);
    let room = PlanUsage { five_hour_pct: Some(10), ..PlanUsage::default() };
    h.step(Input::Brain(BrainEvent::RateLimit(room)));

    let turn = ask_brain(&mut h, "and streams");
    let mut args = job_args("deep_answer", "streams");
    args["anticipated"] = json!(true);
    let effects = h.step(dispatch_from(BRAIN, addressed(turn), args));
    assert!(started_session(&effects).is_some(), "the lookup was accepted: {effects:?}");
    assert_eq!(said(&h.step(done(turn))), [SORRY]);
    assert_eq!(h.greyed(), None, "they were for Eileen");
}

#[test]
fn a_turn_that_ends_with_nothing_said_while_she_is_muted_shows_it() {
    let mut h = Harness::new();
    h.step(Input::User(UserInput::SetMute(true)));
    for (acts, line) in [(false, SORRY), (true, "Starting the hello file.")] {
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
