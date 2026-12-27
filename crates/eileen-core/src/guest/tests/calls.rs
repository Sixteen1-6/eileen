//! What needs the user: when they are asked, and what their answer is good for.

use eileen_contracts::ids::ToolName;
use eileen_contracts::jobs::Tier;

use super::super::{
    Act, Answer, Connection, MAX_ALLOWED, Need, NotYet, Question, Refusal, Reply, Standing,
};
use super::{
    ANSWER, Bench, CODEX, GROK, KEEP, QUESTION, SHIM, Want, asked, focus, id, next_track, not_yet,
    open, refused, render, result, site, still_running, user,
};

#[test]
fn a_call_that_needs_nothing_runs_at_once() {
    let mut bench = Bench::at_work();
    assert_eq!(bench.call(2, next_track()), [Act::Run(id(2))], "in the step it came in");
    assert_eq!(bench.done(2), [result(2, 2)], "and is answered when it is done");
    assert_eq!(bench.done(2), [Act::Forget(id(2))], "once");
    let look = Want { tier: Tier::Observe, ..next_track() };
    assert_eq!(bench.call(3, look), [Act::Run(id(3))], "as is one that changes nothing");
}

#[test]
fn a_call_that_no_yes_could_allow_is_refused_at_once() {
    let mut bench = Bench::codex();
    let tool = |name: &str| ToolName::new(name).unwrap();
    let click = Want { tool: tool("desktop_click"), op: String::new(), ..next_track() };
    let first = [Act::FirstCall(CODEX, SHIM), Act::JobOpened(CODEX), refused(1, Refusal::Level)];
    assert_eq!(bench.call(1, click), first, "not its level, though the agent is at work");
    let grade = Want { op: "apply_drx".to_owned(), ..render() };
    assert_eq!(bench.call(2, grade), [refused(2, Refusal::Level)], "nor is this op of a tool");
    let settings = Want { tool: tool("settings_apply"), op: String::new(), ..next_track() };
    assert_eq!(bench.call(3, settings), [refused(3, Refusal::Never)], "a tool no level has");
    let blocked = Want { tier: Tier::Blocked, ..next_track() };
    assert_eq!(bench.call(4, blocked.clone()), [refused(4, Refusal::Never)], "a tier for nobody");
    let stranger = bench.call_by(Connection(7), 5, next_track());
    assert_eq!(stranger, [refused(5, Refusal::Ended)], "a connection with no key");
    bench.call(6, next_track());
    bench.until_due(ANSWER);
    let again = bench.call(7, blocked);
    assert_eq!(again, [refused(7, Refusal::Never)], "nor does one get what is started already");
}

#[test]
fn what_the_user_said_is_void_once_a_call_is_for_nobody() {
    let mut bench = Bench::at_work();
    let blocked = Want { tier: Tier::Blocked, ..render() };
    bench.call(2, render());
    bench.until_due(ANSWER);
    bench.answer(&asked(2, Need::Yes), Answer::Yes);
    assert_eq!(bench.call(3, blocked.clone()), [refused(3, Refusal::Never)], "whatever they said");
    assert_eq!(bench.call(4, render()), [Act::Ask(asked(4, Need::Yes))], "which was for then");
    let over = [
        not_yet(4, NotYet::MadeAgain),
        Act::Withdraw(asked(4, Need::Yes)),
        refused(5, Refusal::Never),
    ];
    assert_eq!(bench.call(5, blocked), over, "nor does a question stay up that changes nothing");
    assert_eq!(bench.agent(CODEX).denials, 1, "but it got no yes, as after a no");
}

#[test]
fn a_consequential_action_is_asked_about_each_time() {
    let mut bench = Bench::at_work();
    for n in [2, 3] {
        assert_eq!(bench.call(n, render()), [Act::Ask(asked(n, Need::Yes))], "a question");
        let answer = if n == 2 { Answer::Yes } else { Answer::FromNowOn };
        assert_eq!(bench.answer(&asked(n, Need::Yes), answer), [Act::Run(id(n))], "runs it");
        assert_eq!(bench.done(n), [result(n, n)], "once");
    }
    assert_eq!(bench.call(4, render()), [Act::Ask(asked(4, Need::Yes))], "no yes is for ever");
    let no = bench.answer(&asked(4, Need::Yes), Answer::No);
    assert_eq!(no, [refused(4, Refusal::Denied)], "and a no is told");
}

#[test]
fn a_yes_from_now_on_is_for_one_agent_and_one_site() {
    let mut bench = Bench::at_work();
    assert_eq!(bench.call(2, open("github.com")), [Act::Ask(site(2, "github.com"))], "asks");
    let yes = bench.answer(&site(2, "github.com"), Answer::FromNowOn);
    assert_eq!(yes, [Act::Run(id(2))], "yes");
    assert_eq!(bench.call(3, open("github.com")), [Act::Run(id(3))], "and never again");
    let other = site(4, "gist.github.com");
    assert_eq!(bench.call(4, open("gist.github.com")), [Act::Ask(other)], "but for another host");
    bench.connect(GROK, 2);
    bench.join(Connection(2), 2);
    let groks = Question::Call {
        agent: GROK,
        call: id(5),
        need: Need::Standing(Standing::Site("github.com".to_owned())),
    };
    let grok = bench.call_by(Connection(2), 5, open("github.com"));
    assert!(grok.contains(&Act::Ask(groks)), "and for another agent: {grok:?}");
    bench.restart();
    bench.join(SHIM, 1);
    assert_eq!(bench.call(6, open("github.com")), [Act::Run(id(6))], "a restart keeps it");
}

#[test]
fn a_yes_from_now_on_is_for_a_site_a_scheme_or_an_app() {
    let mut bench = Bench::at_work();
    let kinds = [Standing::Site, Standing::Scheme, Standing::App];
    for (n, kind) in (2..).zip(kinds) {
        let standing = kind("mail".to_owned());
        let request = Want { standing: Some(standing.clone()), ..next_track() };
        let question = asked(n, Need::Standing(standing));
        assert_eq!(bench.call(n, request), [Act::Ask(question.clone())], "each kind is asked");
        assert_eq!(bench.answer(&question, Answer::FromNowOn), [Act::Run(id(n))], "and allowed");
    }
    let look = Want { tier: Tier::Observe, ..open("news.example") };
    assert_eq!(bench.call(5, look), [Act::Ask(site(5, "news.example"))], "for a look as well");
}

#[test]
fn a_consequential_action_is_asked_about_where_the_agent_is_allowed_too() {
    let mut bench = Bench::at_work();
    let app = |name: &str| Standing::App(name.to_owned());
    let quick = |name| Want { standing: Some(app(name)), args: String::new(), ..next_track() };
    let risky = |name| Want { tier: Tier::Consequential, ..quick(name) };
    bench.call(2, quick("resolve"));
    let yes = bench.answer(&asked(2, Need::Standing(app("resolve"))), Answer::FromNowOn);
    assert_eq!(yes, [Act::Run(id(2))], "the app is allowed");
    assert_eq!(bench.call(3, risky("resolve")), [Act::Ask(asked(3, Need::Yes))], "for the easy");
    bench.answer(&asked(3, Need::Yes), Answer::Yes);
    bench.done(2);
    bench.done(3);
    bench.call(4, quick("notes"));
    bench.until_due(ANSWER);
    bench.answer(&asked(4, Need::Standing(app("notes"))), Answer::Yes);
    let again = bench.call(5, risky("notes"));
    assert_eq!(again, [Act::Ask(asked(5, Need::Yes))], "nor is a yes to the easy one for it");
}

#[test]
fn a_yes_covers_no_more_than_the_question() {
    let mut bench = Bench::at_work();
    bench.call(2, open("a.example"));
    let once = bench.answer(&site(2, "a.example"), Answer::Yes);
    assert_eq!(once, [Act::Run(id(2))], "only this once");
    assert_eq!(bench.call(3, open("a.example")), [Act::Ask(site(3, "a.example"))], "so it asks");
    let mail = Standing::Scheme("mailto".to_owned());
    let link = Want { standing: Some(mail.clone()), ..next_track() };
    bench.answer(&site(3, "a.example"), Answer::EverySite);
    assert_eq!(bench.call(4, open("b.example")), [Act::Run(id(4))], "every site");
    let scheme = asked(5, Need::Standing(mail));
    assert_eq!(bench.call(5, link.clone()), [Act::Ask(scheme.clone())], "is no link scheme");
    assert_eq!(bench.answer(&scheme, Answer::EverySite), [Act::Run(id(5))], "runs once");
    let again = bench.call(6, link);
    assert!(matches!(again.as_slice(), [Act::Ask(_)]), "but allows no scheme: {again:?}");
}

#[test]
fn every_site_is_an_answer_about_sites_alone() {
    let mut bench = Bench::at_work();
    let mail = Standing::Scheme("mailto".to_owned());
    bench.call(2, Want { standing: Some(mail.clone()), ..next_track() });
    let scheme = asked(2, Need::Standing(mail));
    assert_eq!(bench.answer(&scheme, Answer::EverySite), [Act::Run(id(2))], "it runs once");
    assert_eq!(bench.call(3, open("a.example")), [Act::Ask(site(3, "a.example"))], "no site");
}

#[test]
fn a_consequential_action_on_a_site_is_one_question() {
    let mut bench = Bench::at_work();
    let send = Want { tier: Tier::Consequential, ..open("mail.example") };
    assert_eq!(bench.call(2, send), [Act::Ask(asked(2, Need::Yes))], "about the action");
    assert_eq!(bench.answer(&asked(2, Need::Yes), Answer::Yes), [Act::Run(id(2))], "runs it");
    assert_eq!(bench.agent(CODEX).allowed.len(), 0, "and allows the site nothing more");
    assert_eq!(bench.call(3, open("mail.example")), [Act::Ask(site(3, "mail.example"))], "so");
}

#[test]
fn a_yes_past_the_most_an_agent_is_allowed_counts_once() {
    let mut bench = Bench::at_work();
    for n in 0..=u64::try_from(MAX_ALLOWED).unwrap() {
        let host = format!("{n}.example");
        bench.call(n + 2, open(&host));
        let yes = bench.answer(&site(n + 2, &host), Answer::FromNowOn);
        assert_eq!(yes, [Act::Run(id(n + 2))], "each runs");
        bench.done(n + 2);
    }
    assert_eq!(bench.agent(CODEX).allowed.len(), MAX_ALLOWED, "a bounded list");
    let last = format!("{MAX_ALLOWED}.example");
    assert_eq!(bench.call(999, open(&last)), [Act::Ask(site(999, &last))], "it is asked again");
}

#[test]
fn an_answer_that_takes_longer_than_the_client_waits_is_not_lost() {
    let mut bench = Bench::at_work();
    bench.call(2, render());
    assert_eq!(bench.until_due(ANSWER), [not_yet(2, NotYet::Answer)], "answered in time");
    assert_eq!(bench.call(3, render()), [], "the same call waits on the same question");
    bench.wait(ANSWER - 1);
    let yes = bench.answer(&asked(2, Need::Yes), Answer::Yes);
    assert_eq!(yes, [Act::Run(id(3))], "and runs with the yes");
    assert_eq!(bench.until_due(1), [still_running(3)], "it has its own 45 s, and no more");
    assert_eq!(bench.done(3), [], "nobody waits when it is done");
    assert_eq!(bench.call(4, render()), [result(4, 3)], "so the next call gets the result");
    assert_eq!(bench.call(5, render()), [Act::Ask(asked(5, Need::Yes))], "and the one after asks");
}

#[test]
fn a_yes_with_no_call_waiting_starts_nothing_until_the_agent_calls_again() {
    let mut bench = Bench::at_work();
    bench.call(2, render());
    bench.until_due(ANSWER);
    assert_eq!(bench.answer(&asked(2, Need::Yes), Answer::Yes), [], "nothing runs by itself");
    bench.wait(KEEP - 1);
    assert_eq!(bench.call(3, render()), [Act::Run(id(3))], "the same call does");
    bench.done(3);
    bench.call(4, render());
    bench.until_due(ANSWER);
    bench.answer(&asked(4, Need::Yes), Answer::Yes);
    assert_eq!(bench.until_due(KEEP), [], "but a yes is good for five minutes");
    assert_eq!(bench.call(5, render()), [Act::Ask(asked(5, Need::Yes))], "then it is asked again");
}

#[test]
fn a_no_with_no_call_waiting_is_told_to_the_next_one() {
    let mut bench = Bench::at_work();
    bench.call(2, render());
    bench.until_due(ANSWER);
    assert_eq!(bench.answer(&asked(2, Need::Yes), Answer::No), [], "nobody to tell yet");
    assert_eq!(bench.call(3, render()), [refused(3, Refusal::Denied)], "the same call is told");
    assert_eq!(bench.call(4, render()), [Act::Ask(asked(4, Need::Yes))], "once");
    bench.answer(&asked(4, Need::Yes), Answer::Yes);
    bench.done(4);
    bench.call(5, render());
    bench.until_due(ANSWER);
    bench.answer(&asked(5, Need::Yes), Answer::No);
    assert_eq!(bench.until_due(KEEP), [], "nor is it kept for ever");
    assert_eq!(bench.call(6, render()), [Act::Ask(asked(6, Need::Yes))], "a new question");
}

#[test]
fn a_yes_that_comes_too_late_starts_nothing_though_the_timer_is_later_still() {
    let mut bench = Bench::at_work();
    bench.call(2, render());
    bench.now += QUESTION;
    let over =
        [Act::Withdraw(asked(2, Need::Yes)), refused(2, Refusal::NoAnswer), Act::JobEnded(CODEX)];
    assert_eq!(bench.answer(&asked(2, Need::Yes), Answer::Yes), over, "it is a no by then");
}

#[test]
fn a_question_nobody_answers_is_declined_after_thirty_minutes() {
    let mut bench = Bench::at_work();
    let question = asked(2, Need::Yes);
    bench.call(2, render());
    bench.until_due(ANSWER);
    bench.wait(QUESTION - ANSWER - 1);
    assert_eq!(bench.call(3, render()), [], "a call at the last moment waits too");
    let expired = [Act::Withdraw(question.clone()), refused(3, Refusal::NoAnswer)];
    assert_eq!(bench.until_due(1), expired, "and is told");
    assert_eq!(bench.agent(CODEX).denials, 1, "it counts as a no");
    assert_eq!(bench.answer(&question, Answer::Yes), [], "a yes comes too late");
    bench.call(4, render());
    bench.until_due(ANSWER);
    let withdrawn = [Act::Withdraw(asked(4, Need::Yes))];
    assert_eq!(bench.until_due(QUESTION - ANSWER), withdrawn, "with no call waiting too");
    assert_eq!(bench.call(5, render()), [refused(5, Refusal::NoAnswer)], "the next one is told");
}

#[test]
fn an_answer_to_a_question_that_is_over_counts_for_nothing() {
    let mut bench = Bench::at_work();
    let question = site(2, "a.example");
    bench.call(2, open("a.example"));
    bench.answer(&question, Answer::No);
    for late in [Answer::No, Answer::Yes, Answer::FromNowOn, Answer::EverySite] {
        assert_eq!(bench.answer(&question, late), [], "{late:?}, a second time");
        let codex = bench.agent(CODEX);
        let allowed = (codex.allowed.len(), codex.every_site);
        assert_eq!((codex.denials, allowed), (1, (0, false)), "{late:?} changes nothing");
    }
}

#[test]
fn the_newer_of_two_calls_waits_for_a_question() {
    let mut bench = Bench::at_work();
    bench.call(2, render());
    let replaced = bench.call(3, render());
    assert_eq!(replaced, [not_yet(2, NotYet::MadeAgain)], "a client that gave up says nothing");
    let yes = bench.answer(&asked(2, Need::Yes), Answer::Yes);
    assert_eq!(yes, [Act::Run(id(3))], "it renders once");
}

#[test]
fn a_yes_is_for_the_target_the_user_saw() {
    let mut bench = Bench::at_work();
    let on = |target: &str| Want { target: target.to_owned(), ..render() };
    bench.call(2, on("window 1"));
    let moved = [
        not_yet(2, NotYet::MadeAgain),
        Act::Withdraw(asked(2, Need::Yes)),
        Act::Ask(asked(3, Need::Yes)),
    ];
    assert_eq!(bench.call(3, on("window 2")), moved, "the same words about another window");
    assert_eq!(bench.answer(&asked(2, Need::Yes), Answer::Yes), [], "the old card says nothing");
    bench.until_due(ANSWER);
    bench.answer(&asked(3, Need::Yes), Answer::Yes);
    let other = bench.call(4, on("window 3"));
    assert_eq!(other, [Act::Ask(asked(4, Need::Yes))], "nor does a yes for another window");
    let spent = bench.call(5, on("window 2"));
    let anew = [
        not_yet(4, NotYet::MadeAgain),
        Act::Withdraw(asked(4, Need::Yes)),
        Act::Ask(asked(5, Need::Yes)),
    ];
    assert_eq!(spent, anew, "and it is not good later");
}

#[test]
fn a_yes_in_one_app_is_none_for_the_same_call_in_another() {
    let mut bench = Bench::at_work();
    let within = |app: &str| Want {
        tier: Tier::Consequential,
        standing: Some(Standing::App(app.to_owned())),
        ..focus("Save")
    };
    bench.call(2, within("notes"));
    bench.until_due(ANSWER);
    bench.answer(&asked(2, Need::Yes), Answer::Yes);
    let bank = bench.call(3, within("bank"));
    assert_eq!(bank, [Act::Ask(asked(3, Need::Yes))], "though both have such a button");
}

#[test]
fn a_question_the_agent_replaces_with_another_got_no_yes_either() {
    let mut bench = Bench::at_work();
    let on = |target: u64| Want { target: format!("window {target}"), ..render() };
    assert_eq!(bench.call(2, on(2)), [Act::Ask(asked(2, Need::Yes))], "the first question");
    for n in 3..=4 {
        let next = [
            not_yet(n - 1, NotYet::MadeAgain),
            Act::Withdraw(asked(n - 1, Need::Yes)),
            Act::Ask(asked(n, Need::Yes)),
        ];
        assert_eq!(bench.call(n, on(n)), next, "question {n} takes its place");
    }
    let enough = [
        not_yet(4, NotYet::MadeAgain),
        Act::Withdraw(asked(4, Need::Yes)),
        refused(5, Refusal::AskedEnough),
    ];
    assert_eq!(bench.call(5, on(5)), enough, "but nobody is asked a fourth time");
}

#[test]
fn a_question_the_agent_takes_down_by_what_needs_no_yes_got_none_either() {
    let mut bench = Bench::at_work();
    let in_mail = Want { target: "mail".to_owned(), ..render() };
    let in_notes = Want { target: "notes".to_owned(), tier: Tier::Reversible, ..render() };
    for n in [2, 4, 6] {
        assert_eq!(bench.call(n, in_mail.clone()), [Act::Ask(asked(n, Need::Yes))], "it is asked");
        let instead = [
            not_yet(n, NotYet::MadeAgain),
            Act::Withdraw(asked(n, Need::Yes)),
            Act::Run(id(n + 1)),
        ];
        assert_eq!(bench.call(n + 1, in_notes.clone()), instead, "in vain");
        bench.done(n + 1);
    }
    let enough = [refused(8, Refusal::AskedEnough)];
    assert_eq!(bench.call(8, in_mail), enough, "and not a fourth time");
}

#[test]
fn a_call_that_goes_on_with_a_question_runs_by_its_own_facts() {
    let mut bench = Bench::at_work();
    let quiet = Want { input: false, ..render() };
    let by_hand = Want { input: true, ..render() };
    bench.call(2, quiet.clone());
    bench.call(3, by_hand.clone());
    let yes = bench.answer(&asked(2, Need::Yes), Answer::Yes);
    assert_eq!(yes, [Act::Lock(id(3))], "the call that waits needs the input lock");
    bench.locked(3);
    bench.done(3);
    bench.call(4, quiet);
    bench.until_due(ANSWER);
    bench.answer(&asked(4, Need::Yes), Answer::Yes);
    assert_eq!(
        bench.call(5, by_hand.clone()),
        [Act::Lock(id(5))],
        "as does one that comes for a yes"
    );
    bench.locked(5);
    bench.until_due(ANSWER);
    bench.call(6, Want { input: false, ..by_hand });
    let done = bench.done(5);
    assert_eq!(done, [Act::Unlock(id(5)), result(6, 5)], "but what runs keeps to the facts it has");
}

#[test]
fn a_no_is_for_the_target_the_user_saw() {
    let mut bench = Bench::at_work();
    let on = |target: &str| Want { target: target.to_owned(), ..render() };
    bench.call(2, on("window 1"));
    bench.until_due(ANSWER);
    bench.answer(&asked(2, Need::Yes), Answer::No);
    assert_eq!(bench.call(3, on("window 2")), [Act::Ask(asked(3, Need::Yes))], "another window");
    bench.answer(&asked(3, Need::Yes), Answer::Yes);
    bench.done(3);
    let first = bench.call(4, on("window 1"));
    assert_eq!(first, [Act::Ask(asked(4, Need::Yes))], "and since then the first is new again");
    bench.answer(&asked(4, Need::Yes), Answer::Yes);
    bench.call(5, open("a.example"));
    bench.until_due(ANSWER);
    bench.answer(&site(5, "a.example"), Answer::No);
    let vouched = bench.call(6, Want { standing: None, ..open("a.example") });
    assert_eq!(vouched, [Act::Run(id(6))], "nor is it for a call that needs no yes any more");
}

#[test]
fn a_question_that_is_needed_no_more_is_taken_down() {
    let mut bench = Bench::at_work();
    bench.call(2, open("a.example"));
    bench.until_due(ANSWER);
    let vouched = Want { standing: None, ..open("a.example") };
    let runs = [Act::Withdraw(site(2, "a.example")), Act::Run(id(3))];
    assert_eq!(bench.call(3, vouched), runs, "the user opened that page themselves since");
}

#[test]
fn an_agent_has_one_question_open_and_its_other_calls_go_on() {
    let mut bench = Bench::at_work();
    bench.call(2, render());
    assert_eq!(bench.call(3, open("a.example")), [refused(3, Refusal::Asking)], "busy");
    assert_eq!(bench.call(4, next_track()), [Act::Run(id(4))], "this one needs no question");
    bench.answer(&asked(2, Need::Yes), Answer::Yes);
    let next = bench.call(5, open("a.example"));
    assert_eq!(next, [Act::Ask(site(5, "a.example"))], "and it is the next one's turn");
}

#[test]
fn after_three_noes_in_a_row_eileen_asks_nothing_more_for_an_agent() {
    let mut bench = Bench::at_work();
    let no = |bench: &mut Bench, n: u64| {
        assert_eq!(bench.call(n, render()), [Act::Ask(asked(n, Need::Yes))], "question {n}");
        bench.answer(&asked(n, Need::Yes), Answer::No);
    };
    no(&mut bench, 2);
    no(&mut bench, 3);
    bench.call(4, render());
    bench.answer(&asked(4, Need::Yes), Answer::Yes);
    bench.done(4);
    for n in 5..=7 {
        no(&mut bench, n);
    }
    assert_eq!(bench.call(8, render()), [refused(8, Refusal::AskedEnough)], "a yes started afresh");
    assert_eq!(bench.call(9, next_track()), [Act::Run(id(9))], "what needs no question still runs");
    bench.restart();
    bench.join(SHIM, 1);
    let after = bench.call(10, open("a.example"));
    assert_eq!(after, [refused(10, Refusal::AskedEnough)], "a restart does not reset the count");
    bench.input(|guests, now, out| guests.row_opened(CODEX, user(), now, out));
    assert_eq!(bench.call(11, render()), [Act::Ask(asked(11, Need::Yes))], "only the user does");
}

#[test]
fn an_agent_is_told_in_words_that_it_can_act_on() {
    let stopped = "the user stopped this; do not try again until they say so";
    assert_eq!(Refusal::Stopped.to_string(), stopped, "after a stop");
    for why in [NotYet::Facts, NotYet::Answer, NotYet::Input, NotYet::MadeAgain] {
        let told = Reply::NotYet(why).to_string();
        assert!(told.starts_with("not run yet"), "{why:?}: {told}");
    }
    assert!(Reply::StillRunning.to_string().starts_with("still running"), "of a run");
    for why in [Refusal::Full, Refusal::Asking] {
        assert!(Reply::Refused(why).to_string().starts_with("busy"), "{why:?}: {why}");
    }
    assert!(Refusal::Ended.to_string().contains("connect this agent again"), "of its key");
}
