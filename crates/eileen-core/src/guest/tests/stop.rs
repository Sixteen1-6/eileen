//! The user's stop: whom it reaches, what it closes and what comes of telling the agent.

use eileen_contracts::ids::ToolName;
use eileen_contracts::jobs::Route;

use super::super::{Act, Answer, Closed, Connection, Given, Need, Question, Refusal, Stop, Told};
use super::{
    ANSWER, Bench, CODEX, GROK, KEEP, MINUTE, SECOND, SHIM, Want, asked, connecting, focus, id,
    next_track, open, refused, render, result, site, user,
};

/// The second connection these tests give Codex.
const OTHER: Connection = Connection(2);

const TELL: u64 = 5 * SECOND;

impl Bench {
    /// The user says "stop", with nothing else playing.
    fn stop(&mut self) -> Vec<Act> {
        self.stop_by(Given::Spoken { named: false, over_audio: false })
    }

    fn stop_by(&mut self, given: Given) -> Vec<Act> {
        let stop = Stop::everything(user(), given);
        self.input(|guests, now, out| guests.stop(stop, now, out))
    }

    /// The user says "stop Codex".
    fn stop_codex(&mut self) -> Vec<Act> {
        self.input(|guests, now, out| guests.stop(Stop::agent(user(), CODEX), now, out))
    }

    /// The user says "continue", or lets an agent go on by its name.
    fn go_on(&mut self, agent: Option<Route>) {
        let out = self.input(|guests, now, out| guests.go_on(agent, user(), now, out));
        assert_eq!(out, [], "nothing starts by itself");
    }

    fn told(&mut self, connection: Connection, told: Told) -> Vec<Act> {
        self.input(|guests, now, out| guests.told(connection, told, now, out))
    }

    /// The next call is refused because of a stop.
    fn is_stopped(&mut self, n: u64) -> bool {
        self.call(n, next_track()) == [refused(n, Refusal::Stopped)]
    }
}

const fn came_of(told: Told, aloud: bool) -> Act {
    Act::CameOf { agent: CODEX, told, aloud }
}

#[test]
fn a_stop_tells_agents_unless_it_may_not_be_about_them() {
    let spoken = |named, over_audio| Given::Spoken { named, over_audio };
    let table = [
        (spoken(false, false), true, "said in a quiet room"),
        (spoken(true, false), true, "said to Eileen"),
        (spoken(true, true), true, "said to Eileen over a video"),
        (spoken(false, true), false, "perhaps said by the video"),
        (Given::ByHand, true, "typed, clicked, hands-off, a long press or the phone"),
        (Given::ShortMute, false, "a short press of mute"),
    ];
    for (given, tells, what) in table {
        let mut bench = Bench::at_work();
        let tell = if tells { vec![Act::Tell(SHIM)] } else { vec![] };
        assert_eq!(bench.stop_by(given), tell, "{what}");
        assert!(bench.is_stopped(2), "{what} closes the tools");
    }
}

#[test]
fn a_stop_ends_everything_an_agent_has_open() {
    let mut bench = Bench::at_work();
    bench.call(2, focus("Notes"));
    bench.locked(2);
    bench.call(3, focus("Mail"));
    bench.call(4, next_track());
    bench.call(5, render());
    let stopped = |n| refused(n, Refusal::Stopped);
    let all = [
        stopped(2),
        Act::Cancel(id(2)),
        Act::Unlock(id(2)),
        stopped(3),
        Act::Unlock(id(3)),
        stopped(4),
        Act::Cancel(id(4)),
        stopped(5),
        Act::Withdraw(asked(5, Need::Yes)),
        Act::Tell(SHIM),
    ];
    assert_eq!(bench.stop(), all, "in one step, the lock included");
    assert_eq!(bench.answer(&asked(5, Need::Yes), Answer::Yes), [], "a late yes runs nothing");
    let late = [bench.locked(3), bench.done(4)].concat();
    assert_eq!(late, [Act::Forget(id(4))], "nor does anything else");
}

#[test]
fn a_stop_reaches_a_call_that_the_core_is_still_finding_out_about() {
    let mut bench = Bench::codex();
    let came = [Act::FirstCall(CODEX, SHIM), Act::JobOpened(CODEX), Act::LookUp(id(1))];
    assert_eq!(bench.arrive(SHIM, 1, &next_track()), came, "its first call, a moment before");
    let stopped = refused(1, Refusal::Stopped);
    assert_eq!(bench.stop(), [stopped, Act::Cancel(id(1)), Act::Tell(SHIM)], "is stopped");
    bench.go_on(None);
    assert_eq!(bench.found(1, next_track()), [], "and continue does not bring it back");
}

#[test]
fn a_stop_ends_what_runs_with_no_call_waiting_and_voids_a_yes() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.call(3, render());
    bench.until_due(ANSWER);
    bench.answer(&asked(3, Need::Yes), Answer::Yes);
    assert_eq!(bench.stop(), [Act::Cancel(id(2)), Act::Tell(SHIM)], "the run is cancelled");
    bench.go_on(None);
    let again = bench.call(4, render());
    assert_eq!(again, [Act::Ask(asked(4, Need::Yes))], "a yes from before the stop is void");
    let cut_off = [refused(5, Refusal::CutOff)];
    assert_eq!(bench.call(5, next_track()), cut_off, "who comes for the result is told of it");
    assert_eq!(bench.call(6, next_track()), [Act::Run(id(6))], "once, and does not start it so");
}

#[test]
fn a_stop_takes_down_a_question_about_the_agent_itself() {
    let mut bench = Bench::at_work();
    bench.stop();
    let anew = Question::Connect { agent: CODEX, program: true, stopped: true };
    bench.ask_to_connect(CODEX, None).unwrap();
    assert_eq!(bench.stop_codex()[0], Act::Withdraw(anew.clone()), "a yes would lift a stop");
    assert_eq!(bench.answer(&anew, Answer::Yes), [], "but not this one, which came after it");
    assert_eq!(bench.agent(CODEX).closed, Some(Closed::UntilNamed), "so it holds");
    assert!(bench.guests.table().barred, "and no program asks again, as after a no");
    let mut bench = Bench::at_work();
    let raising = Question::Raise { agent: CODEX };
    bench.guests.raise(CODEX, user(), bench.at(), &mut Vec::new()).unwrap();
    assert_eq!(bench.stop(), [Act::Withdraw(raising), Act::Tell(SHIM)], "nor is it raised");
    assert!(!bench.guests.table().barred, "which was not about connecting");
    bench.ask_to_connect(GROK, Some(user())).unwrap();
    assert_eq!(bench.stop(), [], "a question about another agent stays");
    bench.input(|guests, now, out| guests.stop(Stop::agent(user(), GROK), now, out));
    assert_eq!(bench.answer(&connecting(GROK), Answer::Yes), [], "until that one is named");
}

#[test]
fn what_was_done_or_decided_before_a_stop_can_still_be_told_after_it() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.call(3, render());
    bench.until_due(ANSWER);
    bench.done(2);
    bench.answer(&asked(3, Need::Yes), Answer::No);
    bench.stop();
    assert!(bench.is_stopped(4), "nothing is told while it is stopped");
    bench.go_on(None);
    let result = [result(5, 2)];
    assert_eq!(bench.call(5, next_track()), result, "so it does not move a second track");
    let denied = [refused(6, Refusal::Denied)];
    assert_eq!(bench.call(6, render()), denied, "nor ask what was answered");
}

#[test]
fn what_was_done_before_a_stop_could_cut_it_off_can_be_told_too() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    assert_eq!(bench.stop(), [Act::Cancel(id(2)), Act::Tell(SHIM)], "the stop comes first");
    assert_eq!(bench.done(2), [], "and then the word that the track was moved");
    bench.go_on(None);
    assert_eq!(bench.call(3, next_track()), [result(3, 2)], "so it does not move again");
}

#[test]
fn a_stop_does_not_change_how_long_a_result_is_kept() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    bench.done(2);
    bench.wait(KEEP - SECOND);
    assert_eq!(bench.stop_by(Given::ShortMute), [], "a second before it is let go");
    assert_eq!(bench.until_due(SECOND), [Act::Forget(id(2))], "which it is all the same");
}

#[test]
fn word_of_what_a_stop_cut_off_is_kept_for_five_minutes() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    assert_eq!(bench.stop_by(Given::ShortMute), [Act::Cancel(id(2))], "it is cut off");
    bench.go_on(None);
    assert_eq!(bench.until_due(KEEP), [], "nobody came for word of it");
    assert_eq!(bench.call(3, next_track()), [Act::Run(id(3))], "so the call starts anew");
}

#[test]
fn continue_opens_what_stop_closed_and_a_name_opens_what_a_name_closed() {
    let mut bench = Bench::at_work();
    bench.stop();
    assert!(bench.is_stopped(2), "after a stop");
    bench.go_on(Some(GROK));
    assert!(bench.is_stopped(3), "another agent's name opens nothing");
    bench.go_on(None);
    assert_eq!(bench.call(4, next_track()), [Act::Run(id(4))], "continue does");
    bench.stop_codex();
    bench.go_on(None);
    assert!(bench.is_stopped(5), "continue does not undo a stop by name");
    bench.stop();
    bench.go_on(None);
    assert!(bench.is_stopped(6), "nor when a plain stop came after it");
    bench.go_on(Some(CODEX));
    assert_eq!(bench.call(7, next_track()), [Act::Run(id(7))], "its name does");
    bench.stop();
    bench.go_on(Some(CODEX));
    assert_eq!(bench.call(8, next_track()), [Act::Run(id(8))], "after a plain stop too");
}

#[test]
fn nothing_else_the_user_gives_an_agent_lifts_a_stop() {
    let mut bench = Bench::at_work();
    bench.stop_codex();
    bench.input(|guests, now, out| guests.raise(CODEX, user(), now, out).unwrap());
    bench.answer(&Question::Raise { agent: CODEX }, Answer::Yes);
    assert!(bench.is_stopped(2), "raising it does not");
    bench.input(|guests, now, out| guests.row_opened(CODEX, user(), now, out));
    assert!(bench.is_stopped(3), "nor does looking at its row");
}

#[test]
fn a_stop_and_what_comes_after_it_leave_the_noes_as_they_were() {
    let mut bench = Bench::at_work();
    for n in 2..=4 {
        bench.call(n, render());
        bench.answer(&asked(n, Need::Yes), Answer::No);
    }
    bench.stop();
    bench.input(|guests, now, out| guests.raise(CODEX, user(), now, out).unwrap());
    bench.answer(&Question::Raise { agent: CODEX }, Answer::Yes);
    bench.go_on(None);
    let enough = [refused(5, Refusal::AskedEnough)];
    assert_eq!(bench.call(5, render()), enough, "only its row has Eileen ask again");
}

#[test]
fn a_stop_outlives_a_restart_and_a_new_connection() {
    for (named, until) in [(false, Closed::UntilContinue), (true, Closed::UntilNamed)] {
        let mut bench = Bench::at_work();
        if named {
            bench.stop_codex()
        } else {
            bench.stop()
        };
        bench.restart();
        assert_eq!(bench.agent(CODEX).closed, Some(until), "it is kept");
        bench.join(OTHER, 1);
        let refused = [refused(2, Refusal::Stopped)];
        assert_eq!(bench.call_by(OTHER, 2, next_track()), refused, "and holds for the new shim");
    }
}

#[test]
fn a_stop_reaches_the_agents_whose_job_is_open() {
    let mut bench = Bench::at_work();
    bench.connect(GROK, 2);
    bench.join(OTHER, 2);
    assert_eq!(bench.stop(), [Act::Tell(SHIM)], "Grok has done nothing");
    assert_eq!(bench.agent(GROK).closed, None, "and may begin");
    let first = [Act::FirstCall(GROK, OTHER), Act::JobOpened(GROK), Act::Run(id(2))];
    assert_eq!(bench.call_by(OTHER, 2, next_track()), first, "as it does");
    let both = bench.stop();
    assert!(both.contains(&Act::Cancel(id(2))), "now it is reached: {both:?}");
    assert_eq!(bench.agent(GROK).closed, Some(Closed::UntilContinue), "and closed");
}

#[test]
fn a_stop_reaches_an_agent_of_which_every_call_was_refused() {
    let mut bench = Bench::codex();
    let click = Want { tool: ToolName::new("desktop_click").unwrap(), ..next_track() };
    let first = [Act::FirstCall(CODEX, SHIM), Act::JobOpened(CODEX), refused(1, Refusal::Level)];
    assert_eq!(bench.call(1, click), first, "it is at work all the same");
    assert_eq!(bench.stop(), [Act::Tell(SHIM)], "so it is told");
    assert!(bench.is_stopped(2), "and what it may call for is closed to it too");
}

#[test]
fn a_stop_by_name_reaches_an_agent_that_has_not_called_yet() {
    let mut bench = Bench::codex();
    assert_eq!(bench.stop_codex(), [Act::Tell(SHIM)], "it is told");
    let first = [Act::FirstCall(CODEX, SHIM), Act::JobOpened(CODEX), refused(1, Refusal::Stopped)];
    assert_eq!(bench.call(1, next_track()), first, "and the tools are closed to it");
}

#[test]
fn a_stop_right_after_a_restart_reaches_an_agent_that_was_at_work() {
    let mut bench = Bench::at_work();
    bench.connect(GROK, 2);
    bench.restart();
    bench.join(OTHER, 1);
    let mut stopped = bench.clone();
    assert_eq!(stopped.stop(), [Act::Tell(OTHER)], "though it has not called since");
    let closed = [CODEX, GROK].map(|agent| stopped.agent(agent).closed);
    assert_eq!(closed, [Some(Closed::UntilContinue), None], "it, and not one that did nothing");
    assert_eq!(bench.until_due(10 * MINUTE), [Act::JobEnded(CODEX)], "its job ends as any does");
    bench.restart();
    bench.stop();
    assert_eq!(bench.agent(CODEX).closed, None, "and stays ended");
}

#[test]
fn a_stop_that_names_no_agent_tells_those_at_work() {
    let mut bench = Bench::at_work();
    bench.wait(MINUTE);
    assert_eq!(bench.clone().stop(), [Act::Tell(SHIM)], "it called in the last minute");
    bench.wait(1);
    assert_eq!(bench.stop(), [], "and now it did not");
    assert!(bench.is_stopped(2), "its tools are closed all the same");
    assert_eq!(bench.stop(), [Act::Tell(SHIM)], "it goes on trying, so it is told now");
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    bench.wait(5 * MINUTE);
    assert_eq!(bench.stop(), [Act::Cancel(id(2)), Act::Tell(SHIM)], "a call of it was running");
}

#[test]
fn a_stop_by_name_always_tells_the_agent_and_the_user() {
    let mut bench = Bench::codex();
    bench.join(OTHER, 1);
    assert_eq!(bench.stop_codex(), [Act::Tell(SHIM), Act::Tell(OTHER)], "both its windows");
    assert_eq!(bench.told(SHIM, Told::Stopped), [], "one of them");
    assert_eq!(bench.told(OTHER, Told::Stopped), [came_of(Told::Stopped, true)], "and the other");
    assert_eq!(bench.told(OTHER, Told::Stopped), [], "once");
    assert_eq!(bench.told(Connection(9), Told::Stopped), [], "nor of one nobody told");
}

#[test]
fn the_user_hears_the_worst_of_it_within_five_seconds() {
    let outcomes = [
        (Some(Told::Stopped), Some(Told::Stopped), Told::Stopped, false),
        (Some(Told::NotSeenToStop), Some(Told::Stopped), Told::NotSeenToStop, false),
        (Some(Told::NotSeenToStop), Some(Told::NotReached), Told::NotReached, true),
        (Some(Told::Stopped), None, Told::NotReached, true),
        (None, None, Told::NotReached, true),
    ];
    for (one, two, worst, aloud) in outcomes {
        let mut bench = Bench::at_work();
        bench.join(OTHER, 1);
        assert_eq!(bench.stop(), [Act::Tell(SHIM), Act::Tell(OTHER)], "both are told");
        let mut out = one.map_or_else(Vec::new, |told| bench.told(SHIM, told));
        out.extend(two.map_or_else(Vec::new, |told| bench.told(OTHER, told)));
        if out.is_empty() {
            out = bench.until_due(TELL);
        }
        assert_eq!(out, [came_of(worst, aloud)], "of {one:?} and {two:?}");
        assert_eq!(bench.told(OTHER, Told::Stopped), [], "what comes later changes nothing");
    }
    let mut bench = Bench::at_work();
    bench.join(OTHER, 1);
    bench.stop();
    bench.told(SHIM, Told::NotSeenToStop);
    bench.told(SHIM, Told::Stopped);
    let worst = [came_of(Told::NotSeenToStop, false)];
    assert_eq!(bench.told(OTHER, Told::Stopped), worst, "the first word of each counts");
}

#[test]
fn word_that_comes_after_five_seconds_counts_for_nothing_though_the_timer_is_later_still() {
    let mut bench = Bench::at_work();
    bench.stop();
    bench.now += TELL;
    let not_reached = [came_of(Told::NotReached, true)];
    assert_eq!(bench.told(SHIM, Told::Stopped), not_reached, "the user had to be told by then");
}

#[test]
fn a_plain_stop_is_talked_about_once_and_only_while_the_agent_is_there() {
    let mut bench = Bench::at_work();
    bench.stop();
    let first = bench.told(SHIM, Told::NotReached);
    assert_eq!(first, [came_of(Told::NotReached, true)], "the user may count on it");
    assert!(bench.is_stopped(2), "the agent goes on trying");
    bench.stop();
    let next = bench.told(SHIM, Told::NotReached);
    assert_eq!(next, [came_of(Told::NotReached, false)], "and by the next stop they know");
    bench.stop_codex();
    let named = bench.told(SHIM, Told::NotReached);
    assert_eq!(named, [came_of(Told::NotReached, true)], "unless they ask by name");
    let mut bench = Bench::at_work();
    bench.input(|guests, now, out| guests.left(SHIM, now, out));
    let gone = bench.stop();
    assert_eq!(gone, [came_of(Told::NotReached, false)], "one that is gone needs no word");
    let mut leaves = Bench::at_work();
    leaves.stop();
    let mut goes_on = leaves.clone();
    leaves.input(|guests, now, out| guests.left(SHIM, now, out));
    assert_eq!(leaves.until_due(TELL), [came_of(Told::NotReached, false)], "nor one that went");
    goes_on.go_on(None);
    let open = goes_on.until_due(TELL);
    assert_eq!(open, [came_of(Told::NotReached, false)], "nor is a word said of tools now open");
}

#[test]
fn an_agent_is_not_told_again_while_it_is_being_told() {
    let mut bench = Bench::at_work();
    bench.stop();
    bench.wait(SECOND);
    assert_eq!(bench.stop(), [], "the same agent, the same window");
    let first = bench.clone().told(SHIM, Told::NotReached);
    assert_eq!(first, [came_of(Told::NotReached, true)], "the user still hears of the first");
    assert_eq!(bench.stop_codex(), [], "nor by name");
    let came = bench.told(SHIM, Told::NotSeenToStop);
    assert_eq!(came, [came_of(Told::NotSeenToStop, true)], "which the user then hears about");
    assert_eq!(bench.stop(), [Act::Tell(SHIM)], "the next stop tells it again");
}

#[test]
fn a_stop_that_tells_no_other_window_does_not_put_off_what_came_of_the_last() {
    let mut bench = Bench::at_work();
    bench.stop();
    bench.wait(TELL - 1);
    assert_eq!(bench.stop(), [], "it is being told");
    assert_eq!(bench.until_due(1), [came_of(Told::NotReached, true)], "five seconds after that");
}

#[test]
fn a_window_that_was_opened_since_the_last_stop_is_told_too() {
    let mut bench = Bench::at_work();
    bench.stop();
    bench.told(SHIM, Told::Stopped);
    bench.stop();
    bench.wait(SECOND);
    bench.join(OTHER, 1);
    assert_eq!(bench.stop_codex(), [Act::Tell(OTHER)], "and the first one not again");
    assert_eq!(bench.told(SHIM, Told::Stopped), [], "it is not all of it");
    bench.wait(TELL - 1);
    let worst = bench.until_due(1);
    assert_eq!(worst, [came_of(Told::NotReached, true)], "the new one has five seconds as well");
}

#[test]
fn an_agent_with_no_connection_is_not_reached() {
    let mut bench = Bench::at_work();
    bench.input(|guests, now, out| guests.left(SHIM, now, out));
    assert_eq!(bench.stop_codex(), [came_of(Told::NotReached, true)], "it called a moment ago");
    bench.join(OTHER, 1);
    assert!(
        bench.call_by(OTHER, 2, next_track()) == [refused(2, Refusal::Stopped)],
        "its next call tells it"
    );
}

#[test]
fn what_came_of_a_stop_is_told_though_the_agent_is_gone() {
    let mut bench = Bench::at_work();
    bench.stop_codex();
    let ended = bench.disconnect(CODEX, Some(user()));
    assert_eq!(ended, [Act::Close(SHIM), Act::JobEnded(CODEX)], "disconnected meanwhile");
    assert_eq!(bench.told(SHIM, Told::Stopped), [came_of(Told::Stopped, true)], "it stopped");
}

#[test]
fn a_stop_that_names_an_agent_eileen_does_not_know_does_nothing() {
    let mut bench = Bench::at_work();
    let before = bench.guests.clone();
    let stop = Stop::agent(user(), Route::new("goose").unwrap());
    assert_eq!(bench.input(|guests, now, out| guests.stop(stop, now, out)), [], "no such agent");
    assert_eq!(bench.guests, before, "nothing changed");
    assert_eq!(stop.named().map(|agent| agent.to_string()).as_deref(), Some("goose"), "its name");
}

#[test]
fn a_stopped_agents_question_can_be_asked_again_when_it_goes_on() {
    let mut bench = Bench::at_work();
    bench.call(2, open("a.example"));
    bench.stop();
    assert_eq!(bench.agent(CODEX).denials, 0, "a stop is no answer to it");
    bench.go_on(None);
    let anew = bench.call(3, open("a.example"));
    assert_eq!(anew, [Act::Ask(site(3, "a.example"))], "the user is asked anew");
}
