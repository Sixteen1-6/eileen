//! What becomes of an agent's questions.

use super::*;

#[test]
fn a_question_goes_home_and_its_answer_comes_back_to_its_call() {
    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.pass(Duration::from_secs(1));
    bench.ask(2, "And where?");
    assert_eq!(bench.acts(), [asked("Which one?", 1), asked("And where?", 2)]);
    bench.pass(Duration::from_secs(3));
    bench.told(Told::Answer(2, vec!["here".to_owned()]));
    assert_eq!(bench.acts(), [answered(2, "here")]);
    assert_eq!(bench.out.took, 3000);
    bench.told(Told::Answer(1, vec!["blue".to_owned()]));
    assert_eq!(bench.acts(), [answered(1, "blue")]);
    assert_eq!(bench.agent.due(), None);

    bench.call(3, "report", json!({}));
    bench.ask(4, "What is your password?");
    let acts = bench.acts();
    assert_eq!(acts[0], refused(3, NO_TOOL));
    assert!(matches!(&acts[1], Act::Reply(_, why, false) if why.contains("Never ask")), "{acts:?}");
    for number in 0..=MAX_OPEN as u64 {
        bench.ask(number, "And?");
    }
    assert_eq!(bench.acts()[MAX_OPEN..], [refused(MAX_OPEN as u64, TOO_MANY)]);
    let mut bench = Bench::working();
    bench.out.nobody = true;
    bench.ask(1, "Which one?");
    assert_eq!(bench.acts(), [refused(1, NOT_NOW)], "the host is gone");
}

#[test]
fn a_question_that_nobody_answers_in_time_is_closed_for_both() {
    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.ask_with(2, json!({"question": "Now?", "timeout_s": 60}));
    bench.acts();
    assert_eq!(bench.agent.due(), Some(Duration::from_mins(1)), "the first that runs out");
    bench.pass(Duration::from_secs(59));
    assert_eq!(bench.acts(), []);
    bench.pass(Duration::from_secs(1));
    assert_eq!(bench.acts(), [refused(2, UNANSWERED), unanswered(2)]);
    assert_eq!(bench.agent.due(), Some(LONGEST_WAIT));
    bench.pass(LONGEST_WAIT);
    assert_eq!(bench.acts(), [refused(1, UNANSWERED), unanswered(1)]);
}

#[test]
fn a_question_closes_with_its_turn_and_with_an_interrupt() {
    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.acts();
    bench.did(done(false, "Never mind."));
    let closed = [refused(1, WITHDRAWN), unanswered(1)];
    assert_eq!(bench.acts(), [&closed[..], &[turn_ended(false, "Never mind.")]].concat());

    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.acts();
    bench.told(Told::Interrupt);
    assert_eq!(bench.acts(), [&closed[..], &[interrupt()]].concat());
}

#[test]
fn an_answer_that_crosses_with_the_end_of_its_question_comes_with_the_next_message() {
    let blue = || Told::Answer(1, vec!["blue".to_owned()]);
    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.pass(LONGEST_WAIT);
    bench.acts();
    bench.told(blue());
    bench.did(done(false, "Fixed."));
    assert_eq!(bench.acts(), [turn_ended(false, "Fixed.")], "it starts no turn");
    bench.message("more");
    bench.message("and more");
    let late = "The answer to your earlier question \"Which one?\": blue\n\nmore";
    assert_eq!(bench.acts(), [prompt(late)]);
    bench.did(done(false, "Blue, then."));
    assert_eq!(bench.acts(), [turn_ended(false, "Blue, then."), prompt("and more")], "it once");

    // Only so much is remembered. An answer to an older question does not name it.
    let mut bench = Bench::working();
    for number in 1..=REMEMBERED as u64 + 1 {
        bench.ask(number, "Which one?");
        bench.pass(LONGEST_WAIT);
    }
    for _ in 0..=REMEMBERED {
        bench.told(blue());
    }
    bench.did(done(false, "Never mind."));
    bench.acts();
    bench.message("more");
    let acts = bench.acts();
    let [Act::Command(WorkerCmd::Prompt { text })] = acts.as_slice() else { panic!("{acts:?}") };
    let late: Vec<_> = text.split("\n\n").collect();
    assert_eq!(late.len(), REMEMBERED + 1);
    assert_eq!(late[0], "The answer to your earlier question: blue");
}

#[test]
fn a_question_closes_when_the_session_gives_up_on_its_use() {
    let result =
        |number, ok| WorkerEvent::ToolResult { tool_use_id: used(number), ok, observed: None };
    let tells = |number, ok| Act::Report(AgentEvent::ToolDone { id: words(&used(number)), ok });
    let mut bench = Bench::working();
    for number in 1..=3 {
        bench.ask(number, "Go on?");
    }
    bench.acts();
    // Of three questions in the same words it closes the one whose use it was.
    bench.did(result(2, false));
    assert_eq!(bench.acts(), [refused(2, WITHDRAWN), unanswered(2), tells(2, false)]);
    bench.told(Told::Answer(1, vec!["yes".to_owned()]));
    assert_eq!(bench.acts(), [answered(1, "yes")]);
    bench.did(result(1, true));
    assert_eq!(bench.acts(), [tells(1, true)], "the third one is open still");
    bench.told(Told::Answer(3, vec!["no".to_owned()]));
    assert_eq!(bench.acts(), [answered(3, "no")]);

    // The result overtook the call.
    bench.hook(4, ASK_USER_THERE);
    bench.did(result(4, false));
    bench.acts();
    bench.call(4, ASK_USER, json!({"question": "Go on?"}));
    assert_eq!(bench.acts(), [refused(4, NOT_NOW)]);

    // A CLI that has one id twice. Nothing it asked stays open behind the result.
    let mut bench = Bench::working();
    bench.hook(1, ASK_USER_THERE);
    bench.ask(1, "Go on?");
    bench.acts();
    bench.call(1, ASK_USER, json!({"question": "Go on?"}));
    assert_eq!(bench.acts(), [refused(1, NOT_NOW)], "both are one use");
    bench.ask(1, "Go on?");
    bench.acts();
    bench.did(result(1, false));
    let closed = |number| [refused(1, WITHDRAWN), unanswered(number)];
    assert_eq!(bench.acts(), [&closed(1)[..], &closed(2), &[tells(1, false)]].concat());
}

#[test]
fn a_call_opens_a_question_only_in_the_turn_that_let_its_use_through() {
    let args = || json!({"question": "Which one?"});
    let mut bench = Bench::working();
    bench.message("more");
    bench.hook(1, ASK_USER_THERE);
    bench.hook(2, ASK_USER_THERE);
    bench.acts();
    bench.told(Told::Interrupt);
    bench.call(1, ASK_USER, args());
    assert_eq!(bench.acts(), [interrupt(), refused(1, NOT_NOW)]);
    bench.pass(AGAIN_AFTER);
    bench.did(done(true, "[a diagnostic]"));
    bench.acts();
    bench.call(2, ASK_USER, args());
    assert_eq!(bench.acts(), [refused(2, NOT_NOW)], "the next turn has nothing to do with it");
    bench.ask(3, "Which one?");
    bench.call(3, ASK_USER, args());
    let once = [asked("Which one?", 1), refused(3, NOT_NOW)];
    assert_eq!(bench.acts(), once, "each use opens one");
    bench.call(4, ASK_USER, args());
    assert_eq!(bench.acts(), [refused(4, NOT_NOW)], "nobody asked about this one first");

    // The CLI may send no id with the call. Then it is for the oldest use that has none yet.
    let no_id = |bench: &mut Bench, number| {
        let Heard::Call(id, request) = call(number, ASK_USER, args()) else { panic!("a call") };
        let request = ToolCallRequest { tool_use_id: None, ..request };
        bench.agent.heard(Heard::Call(id, request), bench.now, &mut bench.out);
        bench.out.acts.pop()
    };
    let mut bench = Bench::working();
    bench.hook(1, "Write");
    assert_eq!(no_id(&mut bench, 1), Some(refused(1, NOT_NOW)));
    bench.hook(2, ASK_USER_THERE);
    bench.hook(3, ASK_USER_THERE);
    assert_eq!(no_id(&mut bench, 9), Some(asked("Which one?", 1)));
    assert_eq!(bench.agent.open[&1].used, used(2));

    // Only so many are remembered.
    let mut bench = Bench::working();
    for number in 0..=MAX_HELD as u64 {
        bench.hook(number, ASK_USER_THERE);
    }
    bench.acts();
    bench.call(MAX_HELD as u64, ASK_USER, args());
    assert_eq!(bench.acts(), [refused(MAX_HELD as u64, NOT_NOW)]);
}
