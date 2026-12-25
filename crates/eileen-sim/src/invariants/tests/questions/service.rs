//! Invariant 19 on a question whose calls to the model get no answer: how long it may go on, what
//! the HUD says meanwhile, and what the user is told when it ends.

use eileen_contracts::bus::TurnRoute;
use eileen_contracts::core_io::{Caller, Effect, Input, ShimRole, ToolResult};
use eileen_contracts::harness::{BrainEvent, FailedCall, ServiceProblem};
use eileen_contracts::ids::{CallId, TraceCtx, TurnId};

use super::{
    History, PROCESS, answers, asks, broken, calls, done, ends_with, exited, other, routed,
    says_text, shows, stops_reply, takes_back, turn,
};

const LIMIT: ServiceProblem = ServiceProblem::LimitReached { model_only: false, resets_at: None };
const OFFLINE: ServiceProblem = ServiceProblem::Unreachable;
const BUSY: ServiceProblem = ServiceProblem::Busy;

/// What she says of a question whose calls failed since the vendor's servers are [`BUSY`], when
/// nothing of the answer came and when some did.
const NOTHING: &str = "Claude is having trouble right now, so I can't answer.";
const NO_MORE: &str = "Claude is having trouble right now, so that is all I have.";

fn service(instance: u32, turn: TurnId, failed: Option<FailedCall>) -> Input {
    Input::Brain(BrainEvent::Service { instance, turn, failed })
}

/// A call for question `n` got no answer, and is tried again in `wait_ms`.
fn tries(n: u64, wait_ms: u32) -> Input {
    service(PROCESS, turn(n), Some(FailedCall { problem: BUSY, retry_in_ms: Some(wait_ms) }))
}

/// The CLI gives up on the calls for question `n`.
fn gives_up(n: u64, problem: ServiceProblem) -> Input {
    service(PROCESS, turn(n), Some(FailedCall { problem, retry_in_ms: None }))
}

fn gets_through(n: u64) -> Input {
    service(PROCESS, turn(n), None)
}

/// The turn of question `n` ends in an error.
fn fails(n: u64) -> Input {
    ends_with(PROCESS, turn(n), true)
}

/// What the HUD says while a call is tried again.
fn trying() -> (TraceCtx, Effect) {
    shows(Some("Claude is having trouble, trying again"), None)
}

/// The core gives up on question `n`, and says so.
fn core_gives_up(n: u64) -> Vec<(TraceCtx, Effect)> {
    vec![takes_back(n), says_text(n, NOTHING)]
}

/// The core did what the brain asked for in question `n`, or refused to.
fn replies(n: u64, is_error: bool) -> (TraceCtx, Effect) {
    let result = ToolResult {
        content: Vec::new(),
        is_error,
        verification: None,
        output: None,
        duration_ms: 1,
        rung: None,
    };
    let caller = Caller::Shim { connection: 1, role: ShimRole::Brain };
    let call = CallId::from_parts(n, 1);
    (super::in_turn(turn(n)), Effect::ToolReply { caller, call, result })
}

/// Counted from the first call that failed, however many follow it.
#[test]
fn a_question_whose_calls_fail_waits_ten_seconds_and_no_longer() {
    let waits = || {
        let mut history = History::asked();
        history.now_ms = 1_000;
        assert_eq!(history.step(&tries(1, 512), vec![trying()]), Ok(()), "the first that failed");
        history.now_ms = 10_000;
        assert_eq!(history.step(&tries(1, 999), vec![]), Ok(()), "one more comes in time");
        history
    };
    let mut on_time = waits();
    on_time.now_ms = 11_000;
    assert_eq!(on_time.step(&other(), core_gives_up(1)), Ok(()));
    let mut late = waits();
    late.now_ms = 11_001;
    broken(late.step(&other(), vec![]), "still waits for an answer at 11001 ms");
    // It is not worth the wait for a try that comes only after its time.
    let too_late = tries(1, 1_000);
    assert_eq!(waits().step(&too_late, core_gives_up(1)), Ok(()));
    broken(waits().step(&too_late, vec![]), "still waits for an answer at 10000 ms");
    // One that gets through ends the wait, and the next that fails begins another.
    let through = [gets_through(1), answers(turn(1))];
    for got_through in &through {
        let mut history = waits();
        assert_eq!(history.step(got_through, vec![shows(None, None)]), Ok(()), "{got_through:?}");
        history.now_ms = 11_001;
        assert_eq!(history.step(&other(), vec![]), Ok(()), "{got_through:?}");
        assert_eq!(history.step(&tries(1, 9_999), vec![trying()]), Ok(()), "{got_through:?}");
        broken(history.step(&tries(1, 10_000), vec![]), "still waits for an answer at 11001 ms");
    }
    // What comes for another question, or from another process, says nothing of this one.
    for (instance, n) in [(PROCESS, 2), (PROCESS + 1, 1)] {
        let mut history = waits();
        assert_eq!(history.step(&service(instance, turn(n), None), vec![]), Ok(()));
        history.now_ms = 11_001;
        broken(history.step(&other(), vec![]), "still waits for an answer at 11001 ms");
    }
}

/// The user knows by then, and wants to hear whether it works again.
#[test]
fn the_question_after_one_that_got_no_answer_waits_two_seconds() {
    // Question 1 is over, and what comes for question 2 before its first call that fails.
    let waits_two = |history: &mut History| {
        assert_eq!(history.step(&other(), asks(2)), Ok(()), "asked again");
        assert_eq!(history.step(&tries(2, 1_999), vec![trying()]), Ok(()), "in time");
        history.step(&tries(2, 2_000), vec![])
    };
    let given_up_by_the_core = || {
        let mut history = History::asked();
        assert_eq!(history.step(&tries(1, 10_000), core_gives_up(1)), Ok(()));
        history
    };
    let given_up_by_the_cli = || {
        let mut history = History::asked();
        assert_eq!(history.step(&gives_up(1, BUSY), vec![]), Ok(()), "its end comes next");
        assert_eq!(history.step(&fails(1), vec![says_text(1, NOTHING)]), Ok(()));
        history
    };
    broken(waits_two(&mut given_up_by_the_core()), "still waits for an answer");
    broken(waits_two(&mut given_up_by_the_cli()), "still waits for an answer");
    // A call that gets through for any question since then ends that, and so does an answer.
    for through in [gets_through(2), answers(turn(2)), done(turn(2))] {
        let mut history = given_up_by_the_core();
        assert_eq!(history.step(&other(), asks(2)), Ok(()), "asked again");
        assert_eq!(history.step(&through, vec![says_text(2, "At noon.")]), Ok(()), "{through:?}");
        assert_eq!(history.step(&other(), asks(3)), Ok(()), "and once more");
        let found = history.step(&tries(3, 9_999), vec![trying()]);
        assert_eq!(found, Ok(()), "{through:?}");
    }
    // One that ended for something else is not such a question.
    let mut replaced = History::asked();
    assert_eq!(replaced.step(&tries(1, 512), vec![trying()]), Ok(()));
    let mut newer = asks(2);
    newer.insert(1, takes_back(1));
    newer.push(shows(None, None));
    assert_eq!(replaced.step(&other(), newer), Ok(()), "a newer question takes its place");
    assert_eq!(replaced.step(&tries(2, 9_999), vec![trying()]), Ok(()));
}

/// Without it the user hears and sees nothing for ten seconds.
#[test]
fn the_hud_says_that_a_question_is_tried_again() {
    for (line, said) in [
        (Some("Claude is having trouble, trying again"), true),
        (Some("Thinking..."), false),
        (None, false),
    ] {
        let mut history = History::asked();
        let found = history.step(&tries(1, 512), vec![shows(line, None)]);
        if said {
            assert_eq!(found, Ok(()), "{line:?}");
        } else {
            broken(found, "nothing says that");
        }
        // Nobody tries again after the CLI gave up: the end comes next.
        let mut over = History::asked();
        assert_eq!(over.step(&gives_up(1, BUSY), vec![shows(line, None)]), Ok(()), "{line:?}");
    }
    // It is no answer.
    let mut history = History::asked();
    assert_eq!(history.step(&tries(1, 512), vec![trying()]), Ok(()));
    broken(history.step(&done(turn(1)), vec![]), "the user was told nothing");
    // The user stopped the answer, and waits for no more of it.
    let mut stopped = History::asked();
    assert_eq!(stopped.step(&answers(turn(1)), vec![says_text(1, "Rivers")]), Ok(()));
    assert_eq!(stopped.step(&other(), vec![stops_reply(1)]), Ok(()), "barged in");
    assert_eq!(stopped.step(&tries(1, 512), vec![]), Ok(()));
}

/// Question 1, whose calls the CLI gave up on: its end comes next.
fn given_up(problem: ServiceProblem) -> History {
    let mut history = History::asked();
    assert_eq!(history.step(&gives_up(1, problem), vec![]), Ok(()), "{problem:?}");
    history
}

/// She names what is wrong when no more of an answer comes, whoever gave up on it.
#[test]
fn a_question_that_got_no_answer_ends_with_the_cause() {
    let causes = [
        (LIMIT, "Your Claude plan's limit is used up, so I can't answer."),
        (OFFLINE, "I can't reach Claude, so I can't answer."),
        (BUSY, NOTHING),
    ];
    for (problem, cause) in causes {
        let failed = Some(FailedCall { problem, retry_in_ms: Some(10_000) });
        let last_try = service(PROCESS, turn(1), failed);
        for (_, words) in causes {
            for ending in [says_text(1, words), shows(Some(words), None)] {
                let by_the_cli = given_up(problem).step(&fails(1), vec![ending.clone()]);
                let by_the_core = History::asked().step(&last_try, vec![takes_back(1), ending]);
                for found in [by_the_cli, by_the_core] {
                    if words == cause {
                        assert_eq!(found, Ok(()), "{problem:?}");
                    } else {
                        broken(found, "got no answer, and she says only");
                    }
                }
            }
        }
        broken(History::asked().step(&last_try, vec![takes_back(1)]), "the user was told nothing");
    }
}

/// The user asked for something that is done now, or has the whole answer, or wants none.
#[test]
fn the_cause_is_left_out_when_there_is_something_better_to_say() {
    let one = turn(1);
    let did = |is_error| (calls(one), vec![replies(1, is_error)]);
    let hears = || (answers(one), vec![says_text(1, "Rivers carry water.")]);
    for (what, before, words, enough) in [
        ("she did it", vec![did(false)], "It is started.", true),
        ("she refused to", vec![did(true)], "It is started.", false),
        ("of something else", vec![(other(), vec![replies(1, false)])], "It is started.", false),
        ("it is there", vec![], "The answer is still on the HUD.", true),
        ("some of it was heard", vec![hears()], "They feed lakes.", false),
        ("and she says that it is all", vec![hears()], NO_MORE, true),
    ] {
        let mut cli = History::asked();
        let mut core = History::asked();
        for (input, effects) in before {
            assert_eq!(cli.step(&input, effects.clone()), Ok(()), "{what}");
            assert_eq!(core.step(&input, effects), Ok(()), "{what}");
        }
        assert_eq!(cli.step(&gives_up(1, BUSY), vec![]), Ok(()), "{what}");
        let by_the_cli = cli.step(&fails(1), vec![says_text(1, words)]);
        let by_the_core = core.step(&tries(1, 10_000), vec![takes_back(1), says_text(1, words)]);
        for found in [by_the_cli, by_the_core] {
            if enough {
                assert_eq!(found, Ok(()), "{what}");
            } else {
                broken(found, "got no answer, and she says only");
            }
        }
    }
    // An answer that the user stopped needs no end.
    for goes_on in [false, true] {
        let mut history = History::asked();
        assert_eq!(history.step(&answers(one), vec![says_text(1, "Rivers")]), Ok(()));
        if !goes_on {
            assert_eq!(history.step(&other(), vec![stops_reply(1)]), Ok(()), "barged in");
        }
        let found = history.step(&tries(1, 10_000), vec![takes_back(1)]);
        if goes_on {
            broken(found, "got no answer, and she says only \"\"");
        } else {
            assert_eq!(found, Ok(()));
        }
    }
}

/// Another try may have got through since, and a process that ends has its own reason.
#[test]
fn only_a_call_that_was_given_up_is_the_cause_of_an_end() {
    let sorry = || vec![says_text(1, "Sorry, I could not get an answer to that.")];
    let mut tried = History::asked();
    assert_eq!(tried.step(&tries(1, 512), vec![trying()]), Ok(()));
    assert_eq!(tried.step(&fails(1), sorry()), Ok(()));
    assert_eq!(given_up(BUSY).step(&exited(), sorry()), Ok(()));
    assert_eq!(given_up(BUSY).step(&done(turn(1)), sorry()), Ok(()));
    // Neither of the first two makes the next question wait for less time.
    for end in [fails(1), exited()] {
        let mut history = History::asked();
        assert_eq!(history.step(&tries(1, 512), vec![trying()]), Ok(()));
        assert_eq!(history.step(&end, sorry()), Ok(()), "{end:?}");
        assert_eq!(history.step(&other(), asks(2)), Ok(()), "{end:?}");
        assert_eq!(history.step(&tries(2, 9_999), vec![trying()]), Ok(()), "{end:?}");
    }
}

/// The core takes a question back for its calls only once it waited long enough.
#[test]
fn a_question_is_not_given_up_while_a_try_comes_in_time() {
    let mut history = History::asked();
    let sooner = history.step(&tries(1, 9_999), core_gives_up(1));
    broken(sooner, "taken back from the brain for nothing else at 0 ms");
    // Something newer may take its place at any time.
    let mut replaced = History::asked();
    assert_eq!(replaced.step(&tries(1, 9_999), vec![trying()]), Ok(()));
    let stop = vec![routed(2, TurnRoute::FastPath, "stop"), takes_back(1)];
    assert_eq!(replaced.step(&other(), stop), Ok(()));
    // So does "go on" when it plays what was left of an older reply, on the HUD's line if she is
    // muted.
    let rest = shows(Some("It's noon."), None);
    for (shown, plays) in [(vec![rest], true), (vec![], false)] {
        let mut older = History::asked();
        assert_eq!(older.step(&tries(1, 9_999), vec![trying()]), Ok(()));
        let go_on = vec![routed(2, TurnRoute::FastPath, "go_on"), takes_back(1)];
        let found = older.step(&other(), [go_on, shown].concat());
        if plays {
            assert_eq!(found, Ok(()));
        } else {
            broken(found, "taken back from the brain for nothing else at 0 ms");
        }
    }
    // No try comes at all after the CLI gave up.
    assert_eq!(given_up(BUSY).step(&other(), core_gives_up(1)), Ok(()));
}
