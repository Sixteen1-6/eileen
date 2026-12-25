//! Who is connected, at which level, and when that ends.

use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::{Route, TurnSource};

use super::super::{
    Act, Answer, Call, Connection, Given, Guests, Level, MAX_AGENTS, MAX_CONNECTIONS, MAX_ENDED,
    Need, NotAsked, NotJoined, Now, Question, Refusal, Request, Seen, Stop, User,
};
use super::{
    ANSWER, Bench, CODEX, DAY, GROK, MINUTE, QUESTION, SHIM, Want, asked, connecting, id, key,
    next_track, open, refused, render, site, user,
};

/// A connection that is not [`SHIM`].
const OTHER: Connection = Connection(2);

/// A day by the time of day, us.
const DAY_US: i64 = 24 * 3_600_000_000;

/// The question that a program asked.
const fn by_a_program(agent: Route) -> Question {
    Question::Connect { agent, program: true, stopped: false }
}

/// The time on both clocks, with the time of day `us` later than it should be.
fn with_clock_ahead(bench: &Bench, us: i64) -> Now {
    let now = bench.at();
    Now { wall: WallTime(now.wall.0 + us), ..now }
}

/// Codex asks for the next track at such a time.
fn call_with_clock_ahead(bench: &mut Bench, n: u64, us: i64) -> Vec<Act> {
    let (now, mut out) = (with_clock_ahead(bench, us), Vec::new());
    let Want { tool, op, args, .. } = next_track();
    let call = Call { id: id(n), connection: SHIM, request: Request { tool, op, args } };
    bench.guests.call(call, now, &mut out);
    out
}

#[test]
fn only_a_yes_connects_an_agent() {
    let mut bench = Bench::new();
    let question = connecting(CODEX);
    assert_eq!(
        bench.ask_to_connect(CODEX, Some(user())),
        Ok(vec![Act::Ask(question.clone())]),
        "asks"
    );
    assert!(bench.guests.table().agents.is_empty(), "a question connects nobody");
    assert_eq!(bench.answer(&connecting(GROK), Answer::Yes), [], "a yes to another question");
    assert_eq!(bench.answer(&by_a_program(CODEX), Answer::Yes), [], "or to one like it");
    assert!(bench.guests.table().agents.is_empty(), "connects nobody either");
    assert_eq!(bench.answer(&question, Answer::Yes), [Act::MakeKey(CODEX)], "the user's yes does");
    assert_eq!(bench.answer(&question, Answer::Yes), [], "once");
    let codex = bench.agent(CODEX);
    assert_eq!((codex.level, codex.allowed.len()), (Level::Actions, 0), "it starts small");
}

#[test]
fn a_program_joins_with_the_agents_key_and_no_other() {
    let mut bench = Bench::new();
    bench.connect(CODEX, 1);
    bench.connect(GROK, 2);
    assert_eq!(bench.joining(SHIM, 1), Ok(CODEX), "a key says which agent it is");
    assert_eq!(bench.joining(OTHER, 2), Ok(GROK), "and nothing else does");
    assert_eq!(bench.joining(Connection(3), 3), Err(NotJoined::Unknown), "a made-up key");
}

#[test]
fn a_program_asks_only_while_the_user_has_not_said_no() {
    let mut bench = Bench::new();
    let asked = bench.ask_to_connect(CODEX, None);
    assert_eq!(asked, Ok(vec![Act::Ask(by_a_program(CODEX))]), "the question says a program asked");
    assert_eq!(bench.ask_to_connect(GROK, None), Err(NotAsked::Open), "one question at a time");
    assert_eq!(bench.answer(&by_a_program(CODEX), Answer::No), [], "no");
    assert_eq!(bench.ask_to_connect(CODEX, None), Err(NotAsked::Barred), "it cannot ask again");
    assert_eq!(bench.ask_to_connect(GROK, None), Err(NotAsked::Barred), "nor under another name");
    bench.restart();
    assert_eq!(bench.ask_to_connect(CODEX, None), Err(NotAsked::Barred), "nor after a restart");
    bench.ask_to_connect(CODEX, Some(user())).unwrap();
    assert_eq!(bench.ask_to_connect(CODEX, None), Err(NotAsked::Barred), "nor when the user asks");
    bench.answer(&connecting(CODEX), Answer::Yes);
    assert!(bench.ask_to_connect(GROK, None).is_ok(), "until they connect an agent themselves");
}

#[test]
fn a_question_nobody_answers_counts_as_a_no() {
    let mut bench = Bench::new();
    bench.ask_to_connect(CODEX, None).unwrap();
    let question = by_a_program(CODEX);
    assert_eq!(bench.until_due(30 * MINUTE), [Act::Withdraw(question.clone())], "it is taken down");
    assert_eq!(bench.answer(&question, Answer::Yes), [], "a yes comes too late");
    assert!(bench.guests.table().agents.is_empty(), "nobody is connected");
    assert_eq!(bench.ask_to_connect(CODEX, None), Err(NotAsked::Barred), "nor asks again");
}

#[test]
fn any_no_to_connecting_an_agent_keeps_programs_from_asking() {
    let mut bench = Bench::codex();
    bench.ask_to_connect(GROK, Some(user())).unwrap();
    bench.answer(&connecting(GROK), Answer::No);
    assert_eq!(bench.ask_to_connect(GROK, None), Err(NotAsked::Barred), "though the user asked");
    assert_eq!(bench.ask_to_connect(CODEX, None), Err(NotAsked::Barred), "and to start one over");
}

#[test]
fn a_yes_that_comes_too_late_connects_nobody_though_the_timer_is_later_still() {
    let mut bench = Bench::new();
    bench.ask_to_connect(CODEX, Some(user())).unwrap();
    bench.now += QUESTION;
    let yes = bench.answer(&connecting(CODEX), Answer::Yes);
    assert_eq!(yes, [Act::Withdraw(connecting(CODEX))], "it is a no by then");
}

#[test]
fn the_users_own_request_takes_the_place_of_an_open_question() {
    let mut bench = Bench::new();
    bench.ask_to_connect(GROK, None).unwrap();
    let instead = [Act::Withdraw(by_a_program(GROK)), Act::Ask(connecting(CODEX))];
    assert_eq!(bench.ask_to_connect(CODEX, Some(user())), Ok(instead.to_vec()), "the user's own");
    assert_eq!(bench.answer(&by_a_program(GROK), Answer::Yes), [], "the other is gone");
    assert_eq!(
        bench.answer(&connecting(CODEX), Answer::Yes),
        [Act::MakeKey(CODEX)],
        "theirs is not"
    );
}

#[test]
fn an_agent_does_not_take_the_assistants_name() {
    let mut bench = Bench::new();
    let own = Route::new("eileen").unwrap();
    assert_eq!(bench.ask_to_connect(own, Some(user())), Err(NotAsked::OwnName), "whoever asks");
}

#[test]
fn at_most_four_agents_and_eight_connections_are_open() {
    let mut bench = Bench::new();
    for (n, name) in ["codex", "grok", "goose", "zed"].into_iter().enumerate() {
        bench.connect(Route::new(name).unwrap(), u8::try_from(n).unwrap());
    }
    assert_eq!(bench.guests.table().agents.len(), MAX_AGENTS, "four");
    let fifth = Route::new("fifth").unwrap();
    assert_eq!(bench.ask_to_connect(fifth, Some(user())), Err(NotAsked::Full), "no fifth");
    assert!(bench.ask_to_connect(CODEX, Some(user())).is_ok(), "one of the four can start over");
    let most = u64::try_from(MAX_CONNECTIONS).unwrap();
    for n in 0..most {
        assert!(bench.joining(Connection(n), 0).is_ok(), "connection {n}");
    }
    assert_eq!(bench.joining(Connection(most), 1), Err(NotJoined::Full), "of all agents together");
    bench.input(|guests, now, out| guests.left(Connection(0), now, out));
    assert!(bench.joining(Connection(most), 1).is_ok(), "one that left makes room");
}

#[test]
fn connecting_an_agent_again_starts_it_over() {
    let mut bench = Bench::codex();
    bench.guests.raise(CODEX, user(), bench.at(), &mut Vec::new()).unwrap();
    bench.answer(&Question::Raise { agent: CODEX }, Answer::Yes);
    bench.call(1, open("github.com"));
    bench.answer(&site(1, "github.com"), Answer::FromNowOn);
    bench.ask_to_connect(CODEX, Some(user())).unwrap();
    assert_eq!(bench.call(2, next_track()), [Act::Run(id(2))], "until the yes nothing changes");
    let over = [
        refused(1, Refusal::Ended),
        Act::Cancel(id(1)),
        refused(2, Refusal::Ended),
        Act::Cancel(id(2)),
        Act::Close(SHIM),
        Act::JobEnded(CODEX),
        Act::MakeKey(CODEX),
    ];
    assert_eq!(bench.answer(&connecting(CODEX), Answer::Yes), over, "its calls and job end");
    let codex = bench.agent(CODEX);
    assert_eq!((codex.level, codex.allowed.len()), (Level::Actions, 0), "nothing is allowed");
    assert_eq!(bench.joining(OTHER, 1), Err(NotJoined::Ended), "the old key has ended");
    let late = bench.call(3, next_track());
    assert_eq!(late, [refused(3, Refusal::Ended)], "as has its connection");
}

#[test]
fn connecting_an_agent_again_forgets_the_noes_and_that_every_site_was_allowed() {
    let mut bench = Bench::codex();
    bench.call(1, open("a.example"));
    bench.answer(&site(1, "a.example"), Answer::EverySite);
    bench.call(2, render());
    bench.answer(&asked(2, Need::Yes), Answer::No);
    let codex = bench.agent(CODEX);
    assert_eq!((codex.every_site, codex.denials), (true, 1), "both are known");
    bench.connect(CODEX, 2);
    let codex = bench.agent(CODEX);
    assert_eq!((codex.every_site, codex.denials), (false, 0), "and neither after it");
}

#[test]
fn disconnecting_ends_an_agent_at_once() {
    let mut bench = Bench::at_work();
    bench.guests.raise(CODEX, user(), bench.at(), &mut Vec::new()).unwrap();
    let ended = bench.disconnect(CODEX, Some(user()));
    let raising = Question::Raise { agent: CODEX };
    assert_eq!(
        ended,
        [Act::Close(SHIM), Act::Withdraw(raising.clone()), Act::JobEnded(CODEX)],
        "all"
    );
    assert_eq!(bench.answer(&raising, Answer::Yes), [], "nothing of it is left to answer");
    assert!(bench.guests.table().agents.is_empty(), "it is forgotten");
    assert_eq!(bench.joining(OTHER, 1), Err(NotJoined::Ended), "but for its key");
    bench.restart();
    assert_eq!(bench.joining(OTHER, 1), Err(NotJoined::Ended), "after a restart too");
}

#[test]
fn what_is_kept_for_an_agent_goes_with_it_and_other_questions_stay() {
    let mut bench = Bench::at_work();
    bench.call(2, next_track());
    bench.until_due(ANSWER);
    bench.done(2);
    bench.ask_to_connect(GROK, Some(user())).unwrap();
    let ended = bench.disconnect(CODEX, Some(user()));
    let all = [Act::Close(SHIM), Act::Forget(id(2)), Act::JobEnded(CODEX)];
    assert_eq!(ended, all, "nobody can come for the result");
    let yes = bench.answer(&connecting(GROK), Answer::Yes);
    assert_eq!(yes, [Act::MakeKey(GROK)], "the question about another agent was still open");
}

#[test]
fn only_so_many_ended_keys_are_remembered() {
    let mut bench = Bench::new();
    let last = u8::try_from(MAX_ENDED).unwrap() + 1;
    for n in 1..=last {
        bench.connect(CODEX, n);
    }
    bench.disconnect(CODEX, Some(user()));
    assert_eq!(bench.guests.table().ended.len(), MAX_ENDED, "a bounded list");
    assert_eq!(bench.joining(SHIM, last), Err(NotJoined::Ended), "the newest is on it");
    assert_eq!(bench.joining(SHIM, 1), Err(NotJoined::Unknown), "the oldest is not");
}

#[test]
fn the_last_key_made_is_the_one_that_counts() {
    let mut bench = Bench::codex();
    bench.call(1, next_track());
    let replaced = bench.input(|guests, now, out| guests.keyed(CODEX, key(9), now, out));
    let ended = [refused(1, Refusal::Ended), Act::Cancel(id(1)), Act::Close(SHIM)];
    assert_eq!(replaced, ended, "the earlier key and what came with it end");
    assert_eq!(bench.joining(OTHER, 1), Err(NotJoined::Ended), "so it no longer joins");
    assert_eq!(bench.joining(OTHER, 9), Ok(CODEX), "the last one does");
    bench.join(SHIM, 9);
    bench.call(2, open("a.example"));
    bench.until_due(ANSWER);
    bench.wait(10 * MINUTE);
    let idle = bench.input(|guests, now, out| guests.keyed(CODEX, key(10), now, out));
    let all = [
        Act::Withdraw(site(2, "a.example")),
        Act::Close(SHIM),
        Act::Close(Connection(2)),
        Act::JobEnded(CODEX),
    ];
    assert_eq!(idle, all, "a job that only a question held open ends too");
    let nobody = bench.input(|guests, now, out| guests.keyed(GROK, key(7), now, out));
    assert_eq!(nobody, [], "a key for an agent that is gone");
    assert_eq!(bench.joining(Connection(3), 7), Err(NotJoined::Ended), "opens nothing");
}

#[test]
fn a_key_nobody_uses_lapses_after_a_day() {
    let mut bench = Bench::new();
    bench.connect(CODEX, 1);
    bench.wait(DAY - 1);
    let mut in_time = bench.clone();
    in_time.join(SHIM, 1);
    in_time.wait(2 * DAY);
    assert_eq!(in_time.joining(OTHER, 1), Ok(CODEX), "one that was used in time stays good");
    bench.wait(1);
    assert_eq!(bench.joining(SHIM, 1), Err(NotJoined::Ended), "this one lets nobody in");
    assert_eq!(bench.guests.table().agents.len(), 1, "the user sees which agent it was for");
    bench.connect(CODEX, 2);
    assert_eq!(bench.joining(SHIM, 2), Ok(CODEX), "and connects it again");
}

#[test]
fn an_agent_that_does_not_call_for_ninety_days_lapses() {
    let mut bench = Bench::at_work();
    assert_eq!(bench.until_due(10 * MINUTE), [Act::JobEnded(CODEX)], "its job ends long before");
    bench.wait(DAY - 10 * MINUTE - 1);
    bench.call(2, next_track());
    bench.done(2);
    bench.until_due(10 * MINUTE);
    bench.wait(90 * DAY - 10 * MINUTE);
    assert_eq!(bench.clone().joining(OTHER, 1), Ok(CODEX), "90 days after its last call");
    bench.wait(1);
    let late = bench.joining(OTHER, 1);
    assert_eq!(late, Err(NotJoined::Ended), "91 after the call before that, which is written down");
    let open = bench.call(3, next_track());
    assert_eq!(open, [Act::JobOpened(CODEX), Act::Run(id(3))], "a connection stays while it is up");
    assert_eq!(bench.joining(OTHER, 1), Ok(CODEX), "and a call by it is a call");
}

#[test]
fn a_key_that_was_brought_lapses_when_its_agent_never_calls() {
    let mut bench = Bench::codex();
    bench.wait(91 * DAY - 1);
    assert_eq!(bench.clone().joining(OTHER, 1), Ok(CODEX), "as after a last call");
    bench.wait(1);
    assert_eq!(bench.joining(OTHER, 1), Err(NotJoined::Ended), "though a program joined with it");
}

#[test]
fn a_key_lapses_no_longer_than_the_clock_is_wrong() {
    let ahead_or_behind =
        [(DAY_US - 1, true), (DAY_US, false), (1 - DAY_US, true), (-DAY_US, false)];
    for (ahead, good) in ahead_or_behind {
        let mut bench = Bench::new();
        bench.connect(CODEX, 1);
        let now = with_clock_ahead(&bench, ahead);
        let joined = bench.guests.joined(SHIM, &key(1), now, &mut Vec::new());
        assert_eq!(joined.is_ok(), good, "a new key, by a clock that is {ahead} us ahead");
        assert_eq!(bench.joining(OTHER, 1), Ok(CODEX), "and by the right one");
    }
    let mut bench = Bench::at_work();
    let years = with_clock_ahead(&bench, 1_000 * DAY_US);
    let joined = bench.guests.joined(OTHER, &key(1), years, &mut Vec::new());
    assert_eq!(joined, Err(NotJoined::Ended), "nor one that was used, by a clock years ahead");
    assert_eq!(bench.joining(OTHER, 1), Ok(CODEX), "which is good again when the clock is right");
}

#[test]
fn a_call_is_written_down_once_a_day_and_never_with_an_earlier_date() {
    let mut bench = Bench::codex();
    let connected = bench.at().wall;
    call_with_clock_ahead(&mut bench, 1, -DAY_US);
    assert_eq!(bench.agent(CODEX).seen, Seen::Called(connected), "the clock was set back since");
    let table = bench.guests.table().clone();
    bench.now += DAY - 1;
    bench.call(2, next_track());
    assert_eq!(bench.guests.table(), &table, "another call the same day changes nothing");
    bench.now += 1;
    bench.call(3, next_track());
    let next = Seen::Called(bench.at().wall);
    assert_eq!(bench.agent(CODEX).seen, next, "the next day's does");
    call_with_clock_ahead(&mut bench, 4, -9 * DAY_US);
    assert_eq!(bench.agent(CODEX).seen, next, "and one by a clock that is slow does not");
}

#[test]
fn only_what_can_approve_answers_a_question() {
    let mut bench = Bench::at_work();
    bench.call(2, render());
    bench.ask_to_connect(GROK, Some(user())).unwrap();
    let before = bench.guests.clone();
    for source in [TurnSource::Typed, TurnSource::Tray] {
        let by = User::behind(&source).unwrap();
        for question in [connecting(GROK), asked(2, Need::Yes)] {
            for answer in [Answer::No, Answer::Yes] {
                let out = bench.input(|guests, now, out| {
                    guests.answer(&question, answer, by, now, out);
                });
                assert_eq!(out, [], "{answer:?} from {source:?}");
            }
        }
    }
    assert_eq!(bench.guests, before, "they change nothing");
    let yes = bench.answer(&asked(2, Need::Yes), Answer::Yes);
    assert_eq!(yes, [Act::Run(id(2))], "and the questions stay open");
}

#[test]
fn the_question_to_connect_an_agent_anew_says_that_the_user_stopped_it() {
    let mut bench = Bench::at_work();
    bench.input(|guests, now, out| guests.stop(Stop::agent(user(), CODEX), now, out));
    let question = Question::Connect { agent: CODEX, program: true, stopped: true };
    let asked = bench.ask_to_connect(CODEX, None);
    assert_eq!(asked, Ok(vec![Act::Ask(question.clone())]), "whoever asks");
    bench.answer(&question, Answer::Yes);
    assert_eq!(bench.agent(CODEX).closed, None, "because a yes lets it go on");
}

#[test]
fn a_program_cannot_have_a_stop_forgotten() {
    let connected_anew_after = |stop: Option<Stop>, by: Option<User>| {
        let mut bench = Bench::at_work();
        if let Some(stop) = stop {
            bench.input(|guests, now, out| guests.stop(stop, now, out));
        }
        bench.disconnect(CODEX, by);
        assert!(bench.guests.table().agents.is_empty(), "either may end an agent");
        bench.ask_to_connect(CODEX, None).map(|_| ())
    };
    for stop in [Stop::agent(user(), CODEX), Stop::everything(user(), Given::ByHand)] {
        let hidden = connected_anew_after(Some(stop), None);
        assert_eq!(hidden, Err(NotAsked::Barred), "the question would say nothing of {stop:?}");
        let theirs = connected_anew_after(Some(stop), Some(user()));
        assert_eq!(theirs, Ok(()), "but the user knows what they stopped");
    }
    assert_eq!(connected_anew_after(None, None), Ok(()), "with no stop there is nothing to hide");

    let mut bench = Bench::at_work();
    bench.input(|guests, now, out| guests.stop(Stop::agent(user(), CODEX), now, out));
    bench.ask_to_connect(GROK, None).unwrap();
    bench.disconnect(CODEX, None);
    assert_eq!(bench.answer(&by_a_program(GROK), Answer::Yes), [Act::MakeKey(GROK)], "a yes to it");
    assert_eq!(bench.ask_to_connect(CODEX, None), Err(NotAsked::Barred), "is not one of their own");
}

#[test]
fn the_user_alone_raises_an_agent_and_is_asked_first() {
    let mut bench = Bench::codex();
    let raising = Question::Raise { agent: CODEX };
    let raise = |bench: &mut Bench, agent| {
        let (now, mut out) = (bench.at(), Vec::new());
        bench.guests.raise(agent, user(), now, &mut out).map(|()| out)
    };
    assert_eq!(raise(&mut bench, GROK), Err(NotAsked::NoAgent), "nobody by that name");
    assert_eq!(raise(&mut bench, CODEX), Ok(vec![Act::Ask(raising.clone())]), "a question");
    assert_eq!(bench.answer(&raising, Answer::No), [], "no");
    assert_eq!(bench.agent(CODEX).level, Level::Actions, "leaves it where it was");
    assert!(!bench.guests.table().barred, "and is not about connecting");
    raise(&mut bench, CODEX).unwrap();
    assert_eq!(bench.answer(&raising, Answer::Yes), [Act::ToolsChanged(CODEX)], "yes");
    assert_eq!(bench.agent(CODEX).level, Level::SeeAndControl, "raises it");
    assert_eq!(raise(&mut bench, CODEX), Err(NotAsked::Raised), "once");
}

#[test]
fn raising_an_agent_takes_the_place_of_a_programs_question_and_not_the_other_way_round() {
    let mut bench = Bench::codex();
    bench.ask_to_connect(GROK, None).unwrap();
    let raising = Question::Raise { agent: CODEX };
    let raise = bench.input(|guests, now, out| guests.raise(CODEX, user(), now, out).unwrap());
    let instead = [Act::Withdraw(by_a_program(GROK)), Act::Ask(raising)];
    assert_eq!(raise, instead, "one question about an agent itself is open at a time");
    assert_eq!(bench.ask_to_connect(GROK, None), Err(NotAsked::Open), "and this is the user's");
}

#[test]
fn a_machine_with_no_agents_has_nothing_to_do() {
    let bench = Bench::new();
    assert_eq!(bench.guests, Guests::default(), "empty");
    assert_eq!(bench.guests.next_deadline(), None, "it sets no timer");
}
