//! The moment in which the core finds out what a call is about.

use eileen_contracts::jobs::Tier;

use super::super::{Act, Answer, MAX_CALLS, Need, NotYet, Refusal};
use super::{
    ANSWER, Bench, CODEX, KEEP, MINUTE, QUESTION, SECOND, SHIM, Want, asked, focus, id, key,
    next_track, not_yet, open, refused, render, result, site, still_running,
};

const IDLE: u64 = 10 * MINUTE;

#[test]
fn a_call_is_answered_within_45_seconds_of_its_arrival() {
    let mut bench = Bench::at_work();
    let came = bench.arrive(SHIM, 2, &open("a.example"));
    assert_eq!(came, [Act::LookUp(id(2))], "the core has to find out what it acts on");
    let over = |n| [not_yet(n, NotYet::Facts), Act::Cancel(id(n))];
    assert_eq!(bench.until_due(ANSWER), over(2), "for which it has 45 s");
    assert_eq!(bench.found(2, open("a.example")), [], "and no more");
    bench.arrive(SHIM, 3, &next_track());
    bench.wait(20 * SECOND);
    assert_eq!(bench.found(3, next_track()), [Act::Run(id(3))], "then the call runs");
    assert_eq!(bench.until_due(25 * SECOND), [still_running(3)], "in what is left of them");
    bench.arrive(SHIM, 4, &focus("Notes"));
    bench.now += ANSWER;
    assert_eq!(bench.found(4, focus("Notes")), over(4), "though the core's timer is late");
}

#[test]
fn a_call_for_what_cannot_be_done_is_told_why() {
    let mut bench = Bench::at_work();
    bench.arrive(SHIM, 2, &focus("Notes"));
    assert_eq!(bench.done(2), [result(2, 2)], "there is no such window, which is its result");
    assert_eq!(bench.found(2, focus("Notes")), [], "and nothing runs");
    assert_eq!(bench.until_due(IDLE), [Act::JobEnded(CODEX)], "or is left of it");
}

#[test]
fn of_several_same_calls_the_last_waits_for_the_user_whichever_is_found_out_about_first() {
    let mut bench = Bench::at_work();
    let made_again = |n| not_yet(n, NotYet::MadeAgain);
    for n in 2..=4 {
        bench.arrive(SHIM, n, &render());
    }
    assert_eq!(bench.found(2, render()), [made_again(2)], "in the instant it came");
    let last = [made_again(3), Act::Cancel(id(3)), Act::Ask(asked(4, Need::Yes))];
    assert_eq!(bench.found(4, render()), last, "the last takes the place of those before it");
    assert_eq!(bench.found(3, render()), [], "which are over");
    let next = bench.arrive(SHIM, 5, &render());
    assert_eq!(next, [made_again(4), Act::LookUp(id(5))], "and the next its place, as it comes");
    assert_eq!(bench.found(5, render()), [], "to wait for the same question");
    assert_eq!(bench.answer(&asked(4, Need::Yes), Answer::Yes), [Act::Run(id(5))], "and run");
    bench.arrive(SHIM, 6, &open("a.example"));
    bench.arrive(SHIM, 7, &next_track());
    let other = bench.found(6, open("a.example"));
    assert_eq!(
        other,
        [Act::Ask(site(6, "a.example"))],
        "a later call for something else is not one"
    );
}

#[test]
fn of_same_calls_that_need_nothing_each_is_an_action() {
    let mut bench = Bench::at_work();
    for n in 2..=4 {
        bench.arrive(SHIM, n, &next_track());
    }
    for n in [3, 4, 2] {
        assert_eq!(bench.found(n, next_track()), [Act::Run(id(n))], "three tracks, in any order");
    }
    bench.arrive(SHIM, 5, &next_track());
    bench.call(6, render());
    assert_eq!(bench.found(5, next_track()), [Act::Run(id(5))], "a question is about its own call");
}

#[test]
fn what_the_user_says_while_a_call_is_looked_into_is_for_that_call() {
    for (answer, comes) in
        [(Answer::No, refused(4, Refusal::Denied)), (Answer::Yes, Act::Run(id(4)))]
    {
        let mut bench = Bench::at_work();
        bench.call(2, render());
        bench.arrive(SHIM, 3, &render());
        bench.arrive(SHIM, 4, &render());
        assert_eq!(bench.answer(&asked(2, Need::Yes), answer), [], "nobody can be told yet");
        let earlier = bench.found(3, render());
        assert_eq!(earlier, [not_yet(3, NotYet::MadeAgain)], "the last one is to hear it");
        assert_eq!(bench.found(4, render()), [comes], "and the user is not asked again");
    }
    let mut bench = Bench::at_work();
    bench.call(2, render());
    bench.until_due(ANSWER);
    bench.wait(QUESTION - ANSWER - 1);
    bench.arrive(SHIM, 3, &render());
    bench.until_due(1);
    let late = bench.found(3, render());
    assert_eq!(late, [refused(3, Refusal::NoAnswer)], "nor is what they left open asked anew");
}

#[test]
fn a_call_that_comes_in_time_gets_what_is_kept_however_long_finding_out_takes() {
    for (answer, comes) in
        [(Answer::No, refused(3, Refusal::Denied)), (Answer::Yes, Act::Run(id(3)))]
    {
        let mut bench = Bench::at_work();
        bench.call(2, render());
        bench.until_due(ANSWER);
        bench.answer(&asked(2, Need::Yes), answer);
        bench.wait(KEEP - 1);
        bench.arrive(SHIM, 3, &render());
        bench.wait(ANSWER - 1);
        assert_eq!(bench.found(3, render()), [comes], "the user is not asked again");
    }
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    bench.done(2);
    bench.wait(KEEP - 1);
    let mut for_another = bench.clone();
    for_another.arrive(SHIM, 3, &focus("Notes"));
    assert_eq!(for_another.until_due(1), [Act::Forget(id(2))], "a result waits for its own call");
    bench.arrive(SHIM, 3, &next_track());
    bench.wait(1);
    bench.arrive(SHIM, 4, &next_track());
    let told = bench.clone().found(3, next_track());
    assert_eq!(told, [result(3, 2)], "nor does the track move again");
    let lets_go = [Act::Cancel(id(3)), Act::Forget(id(2))];
    assert_eq!(bench.clone().take_back(3), lets_go, "call 4 came too late to keep the result");
    let elsewhere = Want { target: "vlc".to_owned(), ..next_track() };
    let other = bench.clone().found(3, elsewhere);
    assert_eq!(other, [Act::Run(id(3)), Act::Forget(id(2))], "nor is it for one that is another");
    let left = bench.clone().input(|guests, now, out| guests.left(SHIM, now, out));
    let all = [Act::Cancel(id(3)), Act::Cancel(id(4)), Act::Forget(id(2))];
    assert_eq!(left, all, "with the connection it goes too");
    let keyed = bench.clone().input(|guests, now, out| guests.keyed(CODEX, key(9), now, out));
    let ended = |n| [refused(n, Refusal::Ended), Act::Cancel(id(n))];
    let all = [&ended(3)[..], &ended(4), &[Act::Close(SHIM), Act::Forget(id(2))]].concat();
    assert_eq!(keyed, all, "as with the key");
    let over = [not_yet(3, NotYet::Facts), Act::Cancel(id(3)), Act::Forget(id(2))];
    assert_eq!(bench.until_due(ANSWER - 1), over, "and with the 45 seconds of call 3");
}

#[test]
fn a_yes_that_a_call_came_in_time_for_lasts_until_it_has_the_input_lock() {
    let mut bench = Bench::at_work();
    let act = Want { tier: Tier::Consequential, ..focus("Notes") };
    bench.call(2, act.clone());
    bench.until_due(ANSWER);
    bench.answer(&asked(2, Need::Yes), Answer::Yes);
    bench.wait(KEEP - 1);
    bench.arrive(SHIM, 3, &act);
    bench.wait(SECOND);
    assert_eq!(bench.found(3, act.clone()), [Act::Lock(id(3))], "it queues");
    assert_eq!(bench.clone().take_back(3), [Act::Unlock(id(3))], "and leaves no yes behind");
    bench.wait(ANSWER - SECOND - 1);
    assert_eq!(bench.locked(3), [Act::Run(id(3))], "within its own 45 seconds");
}

#[test]
fn a_call_that_is_being_looked_into_counts_as_open() {
    let mut bench = Bench::at_work();
    let window = |n: u64| focus(&format!("window {n}"));
    let most = u64::try_from(MAX_CALLS).unwrap() + 1;
    for n in 2..most {
        bench.call(n, window(n));
    }
    let on = |target: &str| Want { target: target.to_owned(), ..next_track() };
    bench.arrive(SHIM, most, &on("one"));
    assert_eq!(bench.arrive(SHIM, 50, &on("two")), [refused(50, Refusal::Full)], "nine");
    assert_eq!(bench.found(most, on("one")), [Act::Run(id(most))], "eight are not too many");
    let answered = bench.until_due(ANSWER);
    assert!(answered.contains(&still_running(most)), "it runs on: {answered:?}");
    for n in 60..66 {
        bench.call(n, window(n));
    }
    bench.arrive(SHIM, 66, &window(66));
    let again = bench.arrive(SHIM, 70, &on("two"));
    assert_eq!(again, [Act::LookUp(id(70))], "a call made again may be for a result");
    assert_eq!(bench.found(70, on("two")), [refused(70, Refusal::Full)], "which this one is not");
    assert_eq!(bench.found(66, window(66)), [Act::Lock(id(66))], "nor does it take a place");
    let result_of_it = bench.done(most);
    assert_eq!(result_of_it, [], "the result waits");
    assert_eq!(bench.call(71, on("one")), [result(71, most)], "for this one");
}

#[test]
fn a_call_made_again_takes_no_place_from_another() {
    let mut bench = Bench::at_work();
    let track = |n: u64| Want { args: format!("{n}"), ..next_track() };
    let most = u64::try_from(MAX_CALLS).unwrap();
    for n in 1..most {
        bench.call(n + 1, track(n));
    }
    bench.until_due(ANSWER);
    bench.arrive(SHIM, 50, &track(50));
    bench.arrive(SHIM, 51, &track(1));
    assert_eq!(bench.found(50, track(50)), [Act::Run(id(50))], "seven were open before it");
    assert_eq!(bench.found(51, track(1)), [], "and this one goes on with the first of them");
}

#[test]
fn the_core_finds_out_about_eight_calls_at_once_at_most() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    let most = u64::try_from(MAX_CALLS).unwrap() + 3;
    for n in 3..most {
        let arrives = bench.arrive(SHIM, n, &next_track());
        assert_eq!(arrives, [Act::LookUp(id(n))], "any of them may be for the first one's result");
    }
    let one_more = bench.arrive(SHIM, most, &next_track());
    assert_eq!(one_more, [refused(most, Refusal::Full)], "but an agent cannot pile up more");
}
