//! What runs: its result, the input lock, a client that gives up, and the end of the job.

use eileen_contracts::ids::ToolName;
use eileen_contracts::jobs::Tier;

use super::super::{Act, Answer, Connection, MAX_CALLS, Need, NotYet, Refusal, Standing};
use super::{
    ANSWER, Bench, CODEX, HOUR, KEEP, MINUTE, QUESTION, SECOND, SHIM, Want, asked, focus, id, key,
    next_track, not_yet, open, refused, render, result, site, still_running,
};

const RUN: u64 = 10 * MINUTE;
const IDLE: u64 = 10 * MINUTE;

#[test]
fn a_call_is_told_the_end_and_not_to_come_back_for_it() {
    let mut bench = Bench::at_work();
    bench.call(2, render());
    bench.until_due(ANSWER);
    bench.wait(QUESTION - 2 * ANSWER);
    bench.call(3, render());
    let over = [Act::Withdraw(asked(2, Need::Yes)), refused(3, Refusal::NoAnswer)];
    assert_eq!(bench.until_due(ANSWER), over, "the question ends as the call has to be answered");
    bench.call(4, next_track());
    bench.now += HOUR;
    let stopped = [Act::Cancel(id(4)), refused(4, Refusal::TookTooLong), Act::JobEnded(CODEX)];
    assert_eq!(bench.tick(), stopped, "the computer slept through all of it");
}

#[test]
fn a_run_that_outlasts_the_client_goes_on_and_keeps_its_result() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    assert_eq!(bench.until_due(ANSWER), [still_running(2)], "answered in time");
    assert_eq!(bench.call(3, next_track()), [], "the same call waits for the same run");
    bench.wait(25 * SECOND);
    assert_eq!(bench.done(2), [result(3, 2)], "and gets its result: it ran once in 70 s");
    bench.call(4, next_track());
    bench.until_due(ANSWER);
    assert_eq!(bench.done(4), [], "with no call waiting the result is kept");
    assert_eq!(bench.until_due(KEEP), [Act::Forget(id(4))], "for five minutes");
    assert_eq!(bench.call(5, next_track()), [Act::Run(id(5))], "then the same call runs anew");
}

#[test]
fn what_is_done_is_told_however_late_that_is_heard() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.now += HOUR;
    assert_eq!(bench.done(2)[0], result(2, 2), "the computer slept on, after the track was moved");
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    bench.now += HOUR;
    assert_eq!(bench.done(2), [], "with no call waiting");
    assert_eq!(bench.done(2), [], "not even twice over");
    assert_eq!(bench.call(3, next_track()), [result(3, 2)], "the next one is told");
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    bench.now += HOUR;
    assert_eq!(bench.tick(), [Act::Cancel(id(2))], "though the timer came first");
    bench.wait(SECOND);
    assert_eq!(bench.done(2), [], "and stopped what was done by then");
    bench.wait(KEEP - SECOND - 1);
    assert_eq!(bench.clone().call(3, next_track()), [result(3, 2)], "nobody was told so");
    assert_eq!(bench.until_due(1), [Act::Forget(id(2)), Act::JobEnded(CODEX)], "in five minutes");
}

#[test]
fn asking_twice_for_the_next_track_moves_two_tracks() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    assert_eq!(bench.call(3, next_track()), [Act::Run(id(3))], "while the first runs");
    assert_eq!([bench.done(3), bench.done(2)].concat(), [result(3, 3), result(2, 2)], "each");
    assert_eq!(bench.call(4, next_track()), [Act::Run(id(4))], "and after it");
}

#[test]
fn only_the_same_tool_op_and_arguments_are_the_same_call() {
    let mut bench = Bench::at_work();
    let first = open("a.example");
    let first = Want { standing: None, op: "page".to_owned(), ..first };
    bench.call(2, first.clone());
    bench.until_due(ANSWER);
    let others = [
        Want { tool: ToolName::new("apps_open_uri").unwrap(), ..first.clone() },
        Want { op: "tab".to_owned(), ..first.clone() },
        Want { args: "https://a.example/b".to_owned(), ..first.clone() },
    ];
    for (n, other) in (3..).zip(others) {
        assert_eq!(bench.call(n, other.clone()), [Act::Run(id(n))], "its own run: {other:?}");
    }
    assert_eq!(bench.call(6, first), [], "this one waits for the first run");
}

#[test]
fn a_run_is_picked_up_by_one_call_at_a_time() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    assert_eq!(bench.call(3, next_track()), [], "one call takes the run up");
    assert_eq!(bench.call(4, next_track()), [Act::Run(id(4))], "another is a new track");
    bench.until_due(ANSWER);
    assert_eq!([bench.done(4), bench.done(2)].concat(), [], "both are done with no call waiting");
    assert_eq!(bench.call(5, next_track()), [result(5, 2)], "one call gets one result");
    assert_eq!(bench.call(6, next_track()), [result(6, 4)], "and the next the other");
}

#[test]
fn a_run_on_another_target_is_another_run() {
    let mut bench = Bench::at_work();
    let on = |target: &str| Want { target: target.to_owned(), ..next_track() };
    bench.call(2, on("one"));
    bench.until_due(ANSWER);
    assert_eq!(bench.call(3, on("two")), [Act::Run(id(3))], "not the result of the first");
    assert_eq!(bench.done(2), [], "which waits for its own call");
    assert_eq!(bench.call(4, on("one")), [result(4, 2)], "and is handed to it");
    let mut bench = Bench::at_work();
    let app = |name: &str| Standing::App(name.to_owned());
    let within = |name| Want { standing: Some(app(name)), ..on("Save") };
    bench.call(2, within("notes"));
    bench.answer(&asked(2, Need::Standing(app("notes"))), Answer::FromNowOn);
    bench.until_due(ANSWER);
    let bank = [Act::Ask(asked(3, Need::Standing(app("bank"))))];
    assert_eq!(bench.call(3, within("bank")), bank, "another app is another place to save in");
    assert_eq!(bench.done(2), [], "of which the first says nothing");
}

#[test]
fn eight_calls_are_open_at_most() {
    let mut bench = Bench::at_work();
    let most = u64::try_from(MAX_CALLS).unwrap() + 1;
    for n in 2..=most {
        assert_eq!(bench.call(n, next_track()), [Act::Run(id(n))], "call {n}");
    }
    assert_eq!(bench.call(50, next_track()), [refused(50, Refusal::Full)], "one too many");
    let answered: Vec<_> = (2..=most).map(still_running).collect();
    assert_eq!(bench.until_due(ANSWER), answered, "they run on after their answers");
    bench.done(2);
    assert_eq!(bench.call(51, open("a.example")), [refused(51, Refusal::Full)], "and count");
    assert_eq!(bench.call(52, next_track()), [result(52, 2)], "until their results are fetched");
    assert_eq!(bench.call(53, open("a.example")), [Act::Ask(site(53, "a.example"))], "room");
    bench.until_due(ANSWER);
    bench.answer(&site(53, "a.example"), Answer::No);
    let no_room = [refused(54, Refusal::Full)];
    assert_eq!(bench.call(54, render()), no_room, "a no that is kept takes a place as well");
}

#[test]
fn a_call_that_needs_the_pointer_waits_for_the_input_lock() {
    let mut bench = Bench::at_work();
    assert_eq!(bench.call(2, focus("Notes")), [Act::Lock(id(2))], "it queues");
    assert_eq!(bench.call(3, focus("Mail")), [Act::Lock(id(3))], "as does another");
    assert_eq!(bench.call(4, next_track()), [Act::Run(id(4))], "the others run");
    assert_eq!(bench.locked(2), [Act::Run(id(2))], "the one that has the lock runs");
    assert_eq!(bench.done(2), [Act::Unlock(id(2)), result(2, 2)], "and gives it back");
    bench.done(4);
    bench.locked(3);
    bench.done(3);
    bench.call(4, focus("Notes"));
    let dropped = [not_yet(4, NotYet::Input), Act::Unlock(id(4))];
    assert_eq!(bench.until_due(ANSWER), dropped, "one that waits too long is dropped");
    assert_eq!(bench.locked(4), [], "and does not run when the lock comes free");
    assert_eq!(bench.call(5, focus("Notes")), [Act::Lock(id(5))], "the same call queues again");
    let ended =
        [refused(5, Refusal::Ended), Act::Unlock(id(5)), Act::Close(SHIM), Act::JobEnded(CODEX)];
    assert_eq!(bench.disconnect(CODEX, None), ended, "and leaves the queue when its agent goes");
}

#[test]
fn a_yes_outlives_the_queue_for_the_input_lock() {
    let mut bench = Bench::at_work();
    let act = Want { tier: Tier::Consequential, ..focus("Notes") };
    bench.call(2, act.clone());
    let yes = bench.answer(&asked(2, Need::Yes), Answer::Yes);
    assert_eq!(yes, [Act::Lock(id(2))], "a yes puts it in the queue");
    assert_eq!(
        bench.until_due(ANSWER),
        [not_yet(2, NotYet::Input), Act::Unlock(id(2))],
        "too long"
    );
    assert_eq!(bench.call(3, act.clone()), [Act::Lock(id(3))], "the yes was not used");
    bench.wait(ANSWER - 1);
    bench.take_back(3);
    for left in [ANSWER, SECOND] {
        let mut bench = bench.clone();
        bench.wait(KEEP - 2 * ANSWER + 1 - left);
        assert_eq!(bench.call(4, act.clone()), [Act::Lock(id(4))], "nor when its client gave up");
        let over = [not_yet(4, NotYet::Input), Act::Unlock(id(4))];
        assert_eq!(bench.until_due(ANSWER), over, "which has it until it is answered");
        let anew = [Act::Ask(asked(5, Need::Yes))];
        assert_eq!(bench.call(5, act.clone()), anew, "but it is over by then");
    }
}

#[test]
fn a_call_like_one_that_waits_for_the_input_lock_is_another() {
    let mut bench = Bench::at_work();
    assert_eq!(bench.call(2, focus("Notes")), [Act::Lock(id(2))], "the first");
    assert_eq!(bench.call(3, focus("Notes")), [Act::Lock(id(3))], "waits behind it");
    assert_eq!(bench.locked(2), [Act::Run(id(2))], "each runs");
    assert_eq!(bench.done(2), [Act::Unlock(id(2)), result(2, 2)], "and is answered");
    assert_eq!(bench.locked(3), [Act::Run(id(3))], "as is the second");
}

#[test]
fn an_input_lock_that_comes_too_late_starts_nothing_though_the_timer_is_later_still() {
    let mut bench = Bench::at_work();
    bench.call(2, focus("Notes"));
    bench.now += ANSWER;
    let over = [not_yet(2, NotYet::Input), Act::Unlock(id(2))];
    assert_eq!(bench.locked(2), over, "it is given back");
}

#[test]
fn a_yes_from_now_on_leaves_nothing_behind_in_the_queue() {
    let mut bench = Bench::at_work();
    let app = Standing::App("resolve".to_owned());
    let act = Want { standing: Some(app.clone()), ..focus("Resolve") };
    bench.call(2, act.clone());
    let yes = bench.answer(&asked(2, Need::Standing(app)), Answer::FromNowOn);
    assert_eq!(yes, [Act::Lock(id(2))], "the app is allowed");
    assert_eq!(bench.until_due(ANSWER), [not_yet(2, NotYet::Input), Act::Unlock(id(2))], "taken");
    assert_eq!(bench.until_due(IDLE - ANSWER), [Act::JobEnded(CODEX)], "no yes is left to keep");
    assert_eq!(bench.call(3, act), [Act::JobOpened(CODEX), Act::Lock(id(3))], "it still counts");
}

#[test]
fn a_call_its_client_took_back_is_not_answered_and_does_not_go_on() {
    let mut bench = Bench::at_work();
    bench.arrive(SHIM, 8, &open("a.example"));
    bench.arrive(SHIM, 9, &next_track());
    assert_eq!(bench.take_back(9), [Act::Cancel(id(9))], "nothing more is found out about it");
    assert_eq!(bench.found(9, next_track()), [], "and it does not run");
    let other = bench.found(8, open("a.example"));
    assert_eq!(other, [Act::Ask(site(8, "a.example"))], "as another call does");
    bench.answer(&site(8, "a.example"), Answer::No);
    bench.call(2, next_track());
    assert_eq!(bench.take_back(2), [Act::Cancel(id(2))], "what runs is stopped");
    assert_eq!(bench.done(2), [Act::Forget(id(2))], "and what comes of it is nobody's");
    bench.call(3, focus("Notes"));
    assert_eq!(bench.take_back(3), [Act::Unlock(id(3))], "it leaves the queue");
    bench.call(4, focus("Notes"));
    bench.locked(4);
    let stops = [Act::Cancel(id(4)), Act::Unlock(id(4))];
    assert_eq!(bench.take_back(4), stops, "and frees the lock");
    bench.call(5, render());
    assert_eq!(bench.take_back(5), [], "its question stays, for a client that tries again");
    assert_eq!(bench.call(6, render()), [], "which this one does");
    assert_eq!(bench.answer(&asked(5, Need::Yes), Answer::Yes), [Act::Run(id(6))], "to its end");
    assert_eq!(bench.take_back(5), [], "the call that is over takes nothing with it");
}

#[test]
fn a_run_stops_with_the_call_that_picked_it_up() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    assert_eq!(bench.take_back(2), [], "the call that started it is answered, and it goes on");
    bench.call(3, next_track());
    assert_eq!(bench.take_back(3), [Act::Cancel(id(2))], "but this one waited for it");
}

#[test]
fn a_connection_takes_its_waiting_calls_with_it_and_no_others() {
    let other = Connection(2);
    let mut bench = Bench::at_work();
    bench.join(other, 1);
    bench.call(2, next_track());
    assert_eq!(bench.until_due(ANSWER), [still_running(2)], "this one is answered");
    bench.call(3, focus("Notes"));
    bench.call(4, open("a.example"));
    bench.call_by(other, 5, focus("Mail"));
    bench.arrive(SHIM, 8, &next_track());
    let left = bench.input(|guests, now, out| guests.left(SHIM, now, out));
    let gone = [Act::Cancel(id(8)), Act::Unlock(id(3))];
    assert_eq!(left, gone, "a call that waits leaves the queue, and nothing is looked into");
    assert_eq!(bench.locked(5), [Act::Run(id(5))], "another connection's call goes on");
    bench.done(2);
    assert_eq!(bench.call_by(other, 6, next_track()), [result(6, 2)], "as does what was answered");
    assert_eq!(bench.call_by(other, 7, open("a.example")), [], "and the question stays open");
}

#[test]
fn a_run_that_never_ends_is_stopped_after_ten_minutes() {
    let mut bench = Bench::at_work();
    bench.call(2, focus("Notes"));
    bench.locked(2);
    bench.until_due(ANSWER);
    let stopped = [Act::Cancel(id(2)), Act::Unlock(id(2))];
    assert_eq!(bench.until_due(RUN - ANSWER), stopped, "it gives the lock back");
    assert_eq!(bench.call(3, focus("Notes")), [refused(3, Refusal::TookTooLong)], "it is told");
    assert_eq!(bench.done(2), [Act::Forget(id(2))], "after which there is no result");
    bench.call(4, next_track());
    bench.until_due(ANSWER);
    bench.wait(RUN - ANSWER - 1);
    bench.call(5, next_track());
    let told = [Act::Cancel(id(4)), refused(5, Refusal::TookTooLong)];
    assert_eq!(bench.until_due(1), told, "a call that waits for it at once");
    bench.call(6, next_track());
    bench.until_due(ANSWER);
    bench.wait(RUN - ANSWER - 1);
    let mut again = bench.clone();
    again.arrive(SHIM, 7, &next_track());
    assert_eq!(again.until_due(1), [Act::Cancel(id(6))], "it gets no longer for one that comes");
    let told = again.found(7, next_track());
    assert_eq!(told, [refused(7, Refusal::TookTooLong)], "which is told as well");
    assert_eq!(bench.until_due(1), [Act::Cancel(id(6))], "and nobody");
    let over = [Act::JobEnded(CODEX)];
    assert_eq!(bench.until_due(KEEP), over, "and with nobody to tell there is nothing to forget");
}

#[test]
fn what_a_new_key_cuts_off_is_told_once() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    let cut = bench.input(|guests, now, out| guests.keyed(CODEX, key(9), now, out));
    assert_eq!(cut, [Act::Cancel(id(2)), Act::Close(SHIM)], "it ran with no call waiting");
    bench.join(SHIM, 9);
    let told = bench.call(3, next_track());
    assert_eq!(told, [refused(3, Refusal::CutOff)], "who comes for the result is told of it");
    assert_eq!(bench.call(4, next_track()), [Act::Run(id(4))], "once, and does not start it so");
    let cut = bench.input(|guests, now, out| guests.keyed(CODEX, key(10), now, out));
    let ended = [refused(4, Refusal::Ended), Act::Cancel(id(4)), Act::Close(SHIM)];
    assert_eq!(cut, ended, "a call that waits is told at once");
    bench.join(SHIM, 10);
    assert_eq!(bench.call(5, next_track()), [Act::Run(id(5))], "and leaves no word for the next");
}

#[test]
fn a_job_ends_ten_minutes_after_the_last_call_unless_something_is_open() {
    let mut bench = Bench::at_work();
    bench.wait(IDLE - 1);
    let click = Want { tool: ToolName::new("desktop_click").unwrap(), ..next_track() };
    bench.call(2, click);
    assert_eq!(bench.until_due(IDLE), [Act::JobEnded(CODEX)], "a refused call is a call too");
    assert!(!bench.agent(CODEX).job_open, "and a restart does not open it again");
    let opened = [Act::JobOpened(CODEX), Act::Ask(asked(3, Need::Yes))];
    assert_eq!(bench.call(3, render()), opened, "the next one opens another");
    bench.until_due(ANSWER);
    bench.wait(IDLE + MINUTE);
    bench.answer(&asked(3, Need::Yes), Answer::Yes);
    assert_eq!(bench.until_due(KEEP), [Act::JobEnded(CODEX)], "an unused yes held it open");
    bench.call(4, render());
    bench.answer(&asked(4, Need::Yes), Answer::Yes);
    bench.until_due(ANSWER);
    bench.wait(RUN - ANSWER - 1);
    bench.done(4);
    assert_eq!(bench.until_due(KEEP), [Act::Forget(id(4)), Act::JobEnded(CODEX)], "and a result");
    bench.call(5, open("a.example"));
    bench.until_due(ANSWER);
    bench.wait(IDLE);
    let settled = bench.answer(&site(5, "a.example"), Answer::FromNowOn);
    assert_eq!(settled, [Act::JobEnded(CODEX)], "and a question, to the step it is answered in");
    bench.call(6, render());
    bench.restart();
    assert_eq!(bench.until_due(IDLE), [Act::JobEnded(CODEX)], "of which a restart leaves none");
}

#[test]
fn what_an_agent_has_open_outlives_its_last_connection() {
    let other = Connection(2);
    let mut bench = Bench::at_work();
    bench.call(2, render());
    bench.call(3, next_track());
    bench.until_due(ANSWER);
    let left = bench.input(|guests, now, out| guests.left(SHIM, now, out));
    assert_eq!(left, [], "its program ended, and the question and the run go on");
    assert_eq!(bench.done(3), [], "the result is kept");
    assert_eq!(bench.answer(&asked(2, Need::Yes), Answer::Yes), [], "and so is the yes");
    bench.join(other, 1);
    assert_eq!(bench.call_by(other, 4, render()), [Act::Run(id(4))], "for the next program");
    assert_eq!(bench.call_by(other, 5, next_track()), [result(5, 3)], "both of them");
}
