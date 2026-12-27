//! Invariant 19 on a question whose calls to the model get no answer: how long it may go on, what
//! the HUD says meanwhile, and what the user is told when it ends.

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::core_io::{Caller, Effect, Input, ShimRole, ToolResult, UserInput};
use eileen_contracts::harness::{BrainEvent, FailedCall, ServiceProblem};
use eileen_contracts::hud::{HudInput, MicState};
use eileen_contracts::ids::{CallId, Personal, TraceCtx, TurnId};

use super::{
    History, PROCESS, answers, asks, broken, calls, done, ends_with, exited, greys, in_turn, other,
    routed, says_clauses, says_text, sent_with, shows, stops, stops_reply, takes, takes_back, turn,
    writes,
};

const LIMIT: ServiceProblem = ServiceProblem::LimitReached { model_only: false, resets_at: None };
const OFFLINE: ServiceProblem = ServiceProblem::Unreachable;
const BUSY: ServiceProblem = ServiceProblem::Busy;

/// What she says of a question whose calls failed since the vendor's servers are [`BUSY`], when
/// nothing of the answer came and when some did.
const NOTHING: &str = "Claude is having trouble right now, so I can't answer.";
const NO_MORE: &str = "Claude is having trouble right now, so that is all I have.";
/// The HUD's line while a call is tried again.
const TRYING: &str = "Claude is having trouble, trying again";

fn service(instance: u32, turn: TurnId, failed: Option<FailedCall>) -> Input {
    Input::Brain(BrainEvent::Service { instance, turn, failed })
}

/// A call for question `n` got no answer, and is tried again in `wait_ms`.
fn tries(n: u64, wait_ms: u32) -> Input {
    let retry_in_ms = Some(wait_ms);
    service(PROCESS, turn(n), Some(FailedCall { problem: BUSY, retry_in_ms, starts_over: false }))
}

/// The same in the middle of an answer that the model gives anew.
fn starts_over(n: u64) -> Input {
    let failed = FailedCall { problem: BUSY, retry_in_ms: Some(512), starts_over: true };
    service(PROCESS, turn(n), Some(failed))
}

/// The CLI gives up on the calls for question `n`.
fn gives_up(n: u64, problem: ServiceProblem) -> Input {
    service(PROCESS, turn(n), Some(FailedCall { problem, retry_in_ms: None, starts_over: false }))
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
    shows(Some(TRYING), None)
}

/// The core gives up on question `n`, and says so.
fn core_gives_up(n: u64) -> Vec<(TraceCtx, Effect)> {
    vec![takes_back(n), shows(None, None), says_text(n, NOTHING)]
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
    (in_turn(turn(n)), Effect::ToolReply { caller, call, result })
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
    let mut later = waits();
    later.now_ms = 11_500;
    broken(later.step(&tries(1, 512), core_gives_up(1)), "still waited at 11500 ms");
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

/// The ten seconds count from the first call that failed since one got through, whichever question
/// it was for. One whose calls fail near their end or after it has two of its own.
#[test]
fn the_question_after_one_that_got_no_answer_has_what_is_left_and_two_seconds_at_least() {
    let ended = |first_ms, end_ms| {
        let mut history = History::asked();
        history.now_ms = first_ms;
        assert_eq!(history.step(&tries(1, 512), vec![trying()]), Ok(()));
        history.now_ms = end_ms;
        history
    };
    let by_the_core = |first_ms| {
        let mut history = ended(first_ms, first_ms + 10_000);
        assert_eq!(history.step(&other(), core_gives_up(1)), Ok(()));
        history
    };
    let by_the_cli = |first_ms| {
        let mut history = ended(first_ms, first_ms + 1_000);
        assert_eq!(history.step(&gives_up(1, BUSY), vec![shows(None, None)]), Ok(()));
        assert_eq!(history.step(&fails(1), vec![says_text(1, NOTHING)]), Ok(()));
        history
    };
    let in_time = |history: &mut History, n: u64, left_ms: u32| {
        assert_eq!(history.step(&other(), asks(n)), Ok(()), "asked again");
        assert_eq!(history.step(&tries(n, left_ms - 1), vec![trying()]), Ok(()), "in time");
        let found = history.step(&tries(n, left_ms), vec![]);
        broken(found, "still waits for an answer");
    };
    in_time(&mut by_the_core(1_000), 2, 2_000);
    in_time(&mut by_the_cli(1_000), 2, 9_000);
    // A minute after the last call that failed, nothing is known any more.
    for (pause_ms, left_ms) in [(60_000, 2_000), (60_001, 10_000)] {
        let mut history = by_the_cli(1_000);
        history.now_ms += pause_ms;
        in_time(&mut history, 2, left_ms);
    }
    // A call that gets through for any question since then ends that, and so does an answer.
    for through in [gets_through(2), answers(turn(2)), done(turn(2))] {
        let mut history = by_the_core(1_000);
        assert_eq!(history.step(&other(), asks(2)), Ok(()), "asked again");
        assert_eq!(history.step(&through, vec![says_text(2, "At noon.")]), Ok(()), "{through:?}");
        in_time(&mut history, 3, 10_000);
    }
}

/// Or whoever keeps asking would never hear why.
#[test]
fn a_question_that_takes_the_place_of_one_has_no_more_time_than_that() {
    let newer = |n| {
        let mut newer = asks(n);
        newer.insert(1, takes_back(n - 1));
        newer.push(shows(None, None));
        newer
    };
    let mut history = History::asked();
    assert_eq!(history.step(&tries(1, 512), vec![trying()]), Ok(()));
    for n in [2, 3] {
        history.now_ms += 4_500;
        assert_eq!(history.step(&other(), newer(n)), Ok(()), "a newer one takes its place");
        assert_eq!(history.step(&tries(n, 999), vec![trying()]), Ok(()), "in time");
    }
    history.now_ms = 10_000;
    assert_eq!(history.step(&other(), core_gives_up(3)), Ok(()));

    // Nothing is known of the newer one's calls before the first that fails, which can come after
    // the time that it had: then it ends with that one.
    let overdue = || {
        let mut history = History::asked();
        assert_eq!(history.step(&tries(1, 9_999), vec![trying()]), Ok(()));
        history.now_ms = 9_999;
        assert_eq!(history.step(&other(), newer(2)), Ok(()));
        history.now_ms = 20_000;
        assert_eq!(history.step(&other(), vec![]), Ok(()), "it may be answered");
        history
    };
    assert_eq!(overdue().step(&tries(2, 1), core_gives_up(2)), Ok(()));
    broken(overdue().step(&tries(2, 1), vec![]), "still waits for an answer at 20000 ms");
}

/// Without it the user hears and sees nothing for ten seconds.
#[test]
fn the_hud_says_that_a_question_is_tried_again_and_no_longer() {
    for (line, said) in [
        (Some(TRYING), true),
        (Some("Can't reach Claude, trying again"), false),
        (Some("Thinking..."), false),
        (Some("It's noon."), false),
        (None, false),
    ] {
        let mut history = History::asked();
        let found = history.step(&tries(1, 512), vec![shows(line, None)]);
        if said {
            assert_eq!(found, Ok(()), "{line:?}");
        } else {
            assert!(found.is_err(), "{line:?}");
        }
    }
    // Nobody tries again once a call got through, or after the CLI gave up: the end comes next.
    for over in [gets_through(1), gives_up(1, BUSY)] {
        for (effects, kept) in [(vec![], true), (vec![shows(Some("Thinking..."), None)], false)] {
            let mut history = History::asked();
            assert_eq!(history.step(&tries(1, 512), vec![trying()]), Ok(()));
            let found = history.step(&over, effects);
            if kept {
                broken(found, "nothing is tried again for that");
            } else {
                assert_eq!(found, Ok(()), "{over:?}");
            }
        }
    }
    // It is no answer.
    let mut history = History::asked();
    assert_eq!(history.step(&tries(1, 512), vec![trying()]), Ok(()));
    broken(history.step(&done(turn(1)), vec![shows(None, None)]), "the user was told nothing");
    // Her words are worth more.
    let mut begun = History::asked();
    let words = vec![shows(Some("Rivers carry water."), None)];
    assert_eq!(begun.step(&answers(turn(1)), words), Ok(()));
    assert_eq!(begun.step(&tries(1, 512), vec![]), Ok(()));
    // The user stopped the answer, and waits for no more of it.
    for (effects, silent) in [(vec![], true), (vec![trying()], false)] {
        let mut stopped = History::asked();
        assert_eq!(stopped.step(&answers(turn(1)), vec![says_text(1, "Rivers")]), Ok(()));
        assert_eq!(stopped.step(&other(), vec![stops_reply(1)]), Ok(()), "barged in");
        let found = stopped.step(&tries(1, 512), effects);
        if silent {
            assert_eq!(found, Ok(()));
        } else {
            broken(found, "nothing is tried again for that");
        }
    }
}

/// Not even the end of the turn, which comes when the harness has waited long enough.
#[test]
fn nothing_excuses_a_question_that_waited_for_too_long() {
    for (end_ms, late) in [(10_000, false), (10_001, true)] {
        let mut history = History::asked();
        assert_eq!(history.step(&tries(1, 512), vec![trying()]), Ok(()));
        history.now_ms = end_ms;
        let sorry = vec![says_text(1, "Sorry, I could not get an answer to that.")];
        let found = history.step(&fails(1), [vec![shows(None, None)], sorry].concat());
        if late {
            broken(found, "still waited at 10001 ms");
        } else {
            assert_eq!(found, Ok(()));
        }
    }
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
        let failed = FailedCall { problem, retry_in_ms: Some(10_000), starts_over: false };
        let failed = Some(failed);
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

/// She did what the user asked for, which must not be asked for again, or the whole answer is there.
#[test]
fn the_cause_comes_with_what_was_done_and_not_when_the_answer_is_there() {
    let one = turn(1);
    let did = |is_error| (calls(one), vec![replies(1, is_error)]);
    let hears = || (answers(one), vec![says_text(1, "Rivers carry water.")]);
    let again = "Claude is having trouble right now, so that is all I have: ask me again.";
    for (what, before, words, wrong) in [
        ("she did it", vec![did(false)], NO_MORE, None),
        ("and says no cause", vec![did(false)], "It is started.", Some("she says only")),
        ("and asks for it again", vec![did(false)], again, Some("was acted on, and she says")),
        ("she refused to", vec![did(true)], again, None),
        ("of another", vec![(other(), vec![replies(1, false)])], again, None),
        ("it is there", vec![], "The answer is still on the HUD.", None),
        ("some of it was heard", vec![hears()], "They feed lakes.", Some("she says only")),
        ("and she says that it is all", vec![hears()], again, None),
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
            if let Some(wrong) = wrong {
                broken(found, wrong);
            } else {
                assert_eq!(found, Ok(()), "{what}");
            }
        }
    }
}

/// An answer that the user stopped, or closed, needs no end. Only a panel can be closed, so one that
/// she has begun to say still needs it.
#[test]
fn an_answer_that_the_user_wants_no_more_of_ends_in_silence() {
    let one = turn(1);
    let closes = || Input::User(UserInput::Hud { input: HudInput::DismissPanel, physical: true });
    let on_the_panel = || vec![shows(None, Some("| Nile |"))];
    let spoken = || vec![says_text(1, "Rivers")];
    let both = || [spoken(), on_the_panel()].concat();
    let gone = || vec![shows(None, None)];
    for (answer, then, silent) in [
        (spoken(), None, false),
        (spoken(), Some((other(), vec![stops_reply(1)])), true),
        (on_the_panel(), None, false),
        (on_the_panel(), Some((closes(), gone())), true),
        (both(), Some((closes(), gone())), false),
        (vec![], Some((closes(), gone())), false),
    ] {
        let mut history = History::asked();
        assert_eq!(history.step(&answers(one), answer.clone()), Ok(()));
        if let Some((input, effects)) = then.clone() {
            assert_eq!(history.step(&input, effects), Ok(()));
        }
        let found = history.step(&tries(1, 10_000), vec![takes_back(1)]);
        if silent {
            assert_eq!(found, Ok(()), "{answer:?}, {then:?}");
        } else {
            assert!(found.is_err(), "{answer:?}, {then:?}");
        }
    }
}

/// Talk in the room goes on, and with each piece of it she would say the same.
#[test]
fn talk_that_may_not_be_for_eileen_gets_each_cause_once() {
    let unsure = |history: &mut History, n: u64| {
        let mut effects = takes(n);
        effects.push(sent_with(n, "[heard] and streams\n        [addressee: unsure]"));
        assert_eq!(history.step(&other(), effects), Ok(()));
    };
    let ends = |history: &mut History, n: u64, problem, words: &[&str]| {
        assert_eq!(history.step(&gives_up(n, problem), vec![]), Ok(()));
        let mut effects = vec![greys(n)];
        effects.extend(words.iter().map(|words| says_text(n, words)));
        history.step(&fails(n), effects)
    };
    let offline = "I can't reach Claude, so I can't answer.";
    let mut history = History::default();
    unsure(&mut history, 1);
    broken(ends(&mut history, 1, BUSY, &[]), "got no answer, and she says only");
    let told = || {
        let mut history = History::default();
        unsure(&mut history, 1);
        assert_eq!(ends(&mut history, 1, BUSY, &[NOTHING]), Ok(()), "it is news");
        unsure(&mut history, 2);
        history
    };
    assert_eq!(ends(&mut told(), 2, BUSY, &[]), Ok(()), "it is none any more");
    broken(ends(&mut told(), 2, BUSY, &[NOTHING]), "and she says again");
    broken(ends(&mut told(), 2, OFFLINE, &[]), "got no answer, and she says only");
    assert_eq!(ends(&mut told(), 2, OFFLINE, &[offline]), Ok(()), "another one is");
    // Whoever asks is told each time, also when the core only learns that they did.
    let mut asked = told();
    assert_eq!(asked.step(&done(turn(2)), vec![greys(2)]), Ok(()));
    let mut sure = History::default();
    unsure(&mut sure, 1);
    assert_eq!(ends(&mut sure, 1, BUSY, &[NOTHING]), Ok(()));
    unsure(&mut sure, 2);
    let heard = BusEvent::Heard { text: Personal::new("and streams".to_owned()) };
    let took = vec![(in_turn(turn(2)), Effect::Emit(heard))];
    assert_eq!(sure.step(&other(), took), Ok(()));
    broken(ends(&mut sure, 2, BUSY, &[]), "got no answer, and she says only");
    // The brain said that it was not for Eileen.
    let mut ignored = History::default();
    unsure(&mut ignored, 1);
    assert_eq!(ignored.step(&writes(turn(1), "---ignore---\n"), vec![greys(1)]), Ok(()));
    assert_eq!(ends(&mut ignored, 1, BUSY, &[]), Ok(()));
}

/// The model gives it in other words, so the first ones would not fit.
#[test]
fn nothing_is_left_of_an_answer_that_came_anew() {
    let one = turn(1);
    let begun = |effects| {
        let mut history = History::asked();
        let first = "It depends. Some say\n---hud---\n| Nile |\n| Ama";
        assert_eq!(history.step(&writes(one, first), effects), Ok(()));
        history
    };
    let second = || writes(one, "At noon. ");
    let said = || vec![says_text(1, "It depends.")];
    let anew = |words| vec![says_clauses(1, &["Let me start again.", words])];
    for (what, first, line, panel, effects, left) in [
        ("she says the new one", said(), None, None, anew("At noon."), None),
        ("after the first", said(), None, None, anew("Some say At noon."), Some("Some say")),
        ("the line has it", vec![], Some("It depends."), None, vec![], Some("It depends.")),
        ("the panel has it", vec![], None, Some("| Nile |"), vec![], Some("| Nile |")),
    ] {
        let mut history = begun([first, vec![shows(line, panel)]].concat());
        let tried = vec![shows(line.or(Some(TRYING)), panel)];
        assert_eq!(history.step(&starts_over(1), tried), Ok(()), "{what}");
        let through = vec![shows(line, panel)];
        assert_eq!(history.step(&gets_through(1), through), Ok(()), "until more comes: {what}");
        let found = history.step(&second(), effects);
        if let Some(left) = left {
            broken(found, &format!("came anew, and {left:?} is still told"));
        } else {
            assert_eq!(found, Ok(()), "{what}");
        }
    }
    // The same words may come again.
    let mut same = begun(said());
    assert_eq!(same.step(&starts_over(1), vec![trying()]), Ok(()));
    let again = writes(one, "It depends. Some say so. ");
    let spoken = [vec![shows(None, None)], anew("It depends. Some say so.")].concat();
    assert_eq!(same.step(&again, spoken), Ok(()));
    // The second one has to be told too, if it says anything.
    for (words, enough) in [("At noon. ", false), ("...", true)] {
        let mut lost = begun(said());
        assert_eq!(lost.step(&starts_over(1), vec![trying()]), Ok(()));
        assert_eq!(lost.step(&writes(one, words), vec![shows(None, None)]), Ok(()));
        let found = lost.step(&done(one), vec![]);
        if enough {
            assert_eq!(found, Ok(()));
        } else {
            broken(found, "the user was told nothing");
        }
    }
    // It goes on from what came when the call that failed took nothing with it.
    let mut goes_on = begun(said());
    assert_eq!(goes_on.step(&tries(1, 512), vec![trying()]), Ok(()));
    let more = vec![shows(None, None), says_text(1, "Some say so.")];
    assert_eq!(goes_on.step(&writes(one, "so. "), more), Ok(()));
}

/// An older answer stays on the panel until another takes its place, and may say the same.
#[test]
fn what_an_older_answer_left_on_the_panel_is_its_own() {
    let one = turn(1);
    let begun = |older| {
        let mut history = History::default();
        assert_eq!(history.step(&other(), vec![shows(None, Some("| Rhine |"))]), Ok(()));
        assert_eq!(history.step(&other(), takes(1)), Ok(()));
        // The panel can still change in the step that asks: a reply that ends makes room there.
        let asked = vec![sent_with(1, "[heard] show me the rivers"), shows(None, Some(older))];
        assert_eq!(history.step(&other(), asked), Ok(()));
        history
    };
    let panel = |text| vec![shows(None, text)];
    // It is no part of the message that failed, but what comes once the user closed it is.
    for closes in [false, true] {
        let mut anew = begun("| Nile |");
        if closes {
            assert_eq!(anew.step(&other(), panel(None)), Ok(()));
        }
        let first = writes(one, "\n---hud---\n| Nile |\n| Ama");
        assert_eq!(anew.step(&first, panel(Some("| Nile |"))), Ok(()));
        let tried = vec![shows(Some(TRYING), Some("| Nile |"))];
        assert_eq!(anew.step(&starts_over(1), tried), Ok(()));
        let found = anew.step(&writes(one, "At noon."), panel(Some("| Nile |")));
        if closes {
            broken(found, "came anew, and \"| Nile |\" is still told");
        } else {
            assert_eq!(found, Ok(()));
        }
    }
    // The whole answer may be there before it comes, but not another one, or a part of it.
    for (older, answer, there) in [
        ("| Nile |", "\n---hud---\n| Nile |", true),
        ("| Nile |\n| Amazon |", "\n---hud---\n| Nile |", true),
        ("| Nile |", "\n---hud---\n| Nile |\n| Amazon |", false),
        ("| Nile |", "At noon.", false),
        ("| Nile |", "\n---hud---\n...", false),
        ("| Nile |", "At noon.\n---hud---\n| Nile |", false),
    ] {
        let mut history = begun(older);
        assert_eq!(history.step(&writes(one, answer), vec![]), Ok(()), "{answer}");
        let found = history.step(&done(one), vec![]);
        if there {
            assert_eq!(found, Ok(()), "{answer}");
        } else {
            broken(found, "the user was told nothing");
        }
    }
}

/// The user would take the new words for more of the old ones, or look for some that never came.
#[test]
fn she_says_that_she_starts_again_when_some_of_it_was_said() {
    let one = turn(1);
    let said = || vec![says_text(1, "It depends.")];
    let new = ["At noon."];
    let again = ["Let me start again.", "At noon."];
    for (what, first, then, words, wrong) in [
        ("as she should", said(), vec![], &again[..], None),
        ("without a word of it", said(), vec![], &new[..], Some("she does not say so")),
        ("for nothing", vec![], vec![], &again[..], Some("did not start again")),
        ("nothing was said", vec![], vec![], &new[..], None),
        ("stopped, so nobody knows", said(), vec![stops()], &new[..], None),
        ("stopped, and she does", said(), vec![stops()], &again[..], None),
    ] {
        let mut history = History::asked();
        assert_eq!(history.step(&writes(one, "It depends. Some say "), first), Ok(()));
        assert_eq!(history.step(&starts_over(1), vec![trying()]), Ok(()));
        assert_eq!(history.step(&other(), then), Ok(()));
        let goes_on = vec![shows(None, None), says_clauses(1, words)];
        let found = history.step(&writes(one, "At noon. "), goes_on);
        if let Some(wrong) = wrong {
            broken(found, wrong);
        } else {
            assert_eq!(found, Ok(()), "{what}");
        }
    }
}

/// What came before the last tool call was a message of its own, which does not come again.
#[test]
fn only_the_message_after_the_last_tool_call_comes_anew() {
    let one = turn(1);
    let line = |words| vec![shows(Some(words), None)];
    let mut history = History::asked();
    let steps = [
        (writes(one, "Let me look.\n\n"), "Let me look."),
        (calls(one), "Let me look."),
        (writes(one, "It depends. Some say "), "Let me look. It depends."),
        (starts_over(1), "Let me look. It depends."),
        (writes(one, "At noon. "), "Let me look. At noon."),
    ];
    for (input, words) in &steps {
        assert_eq!(history.step(input, line(words)), Ok(()), "{words}");
    }
    let mut history = History::asked();
    for (input, words) in &steps[..4] {
        assert_eq!(history.step(input, line(words)), Ok(()), "{words}");
    }
    let left = history.step(&steps[4].0, line("Let me look. It depends. At noon."));
    broken(left, "came anew, and \"It depends.\" is still told");
}

/// Another try may have got through since, and a process that ends has its own reason.
#[test]
fn only_a_call_that_was_given_up_is_the_cause_of_an_end() {
    let sorry = || vec![says_text(1, "Sorry, I could not get an answer to that.")];
    let mut tried = History::asked();
    assert_eq!(tried.step(&tries(1, 512), vec![trying()]), Ok(()));
    assert_eq!(tried.step(&fails(1), [vec![shows(None, None)], sorry()].concat()), Ok(()));
    assert_eq!(given_up(BUSY).step(&exited(), sorry()), Ok(()));
    assert_eq!(given_up(BUSY).step(&done(turn(1)), sorry()), Ok(()));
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
    let stop = vec![routed(2, TurnRoute::FastPath, "stop"), takes_back(1), shows(None, None)];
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

/// What the HUD says when another question takes its place is about that one: here the time, asked
/// while another app had the microphone, so she does not say it aloud.
#[test]
fn the_answer_to_the_question_that_took_its_place_is_none_to_it() {
    let listens = |line| {
        let (ctx, mut effect) = shows(line, None);
        if let Effect::Hud(state) = &mut effect {
            state.mic = MicState::Listening;
        }
        (ctx, effect)
    };
    let mut history = History::default();
    assert_eq!(history.step(&other(), vec![listens(None)]), Ok(()));
    assert_eq!(history.step(&other(), asks(1)), Ok(()));
    assert_eq!(history.step(&tries(1, 512), vec![listens(Some(TRYING))]), Ok(()));
    let what_time = routed(2, TurnRoute::FastPath, "what_time");
    let time = listens(Some("It's 12:02 am."));
    assert_eq!(history.step(&other(), vec![what_time, takes_back(1), time]), Ok(()));
}
