//! What an agent wants a permission for, and whose answer counts.

use eileen_contracts::mesh::{PermitAnswer, PermitBy, Want, WantNeed};

use super::*;
use crate::permit::tests::{permit, want};

/// Another computer that this one joined too.
fn other() -> MachineId {
    MachineId::parse("laptop").unwrap()
}

/// Agent 1 wants what needs a yes. Gives the number, and what it wants.
fn wants(agents: &mut Agents) -> (u64, Want) {
    let want = want(&[WantNeed::Yes]);
    let news = agents.record(id(1), AgentEvent::Wants(want.clone()), NOW);
    assert_eq!(news.len(), 1);
    (news[0].seq, want)
}

fn answer(request: u64, want: &Want, answer: PermitAnswer) -> PermitAgent {
    PermitAgent { request, ..permit(want, answer, PermitBy::Person) }
}

fn yes(request: u64, want: &Want) -> PermitAgent {
    answer(request, want, PermitAnswer::AllowOnce)
}

fn no(request: u64, want: &Want) -> PermitAgent {
    answer(request, want, PermitAnswer::Deny)
}

fn agent(agents: &mut Agents) -> Agent {
    page(agents, 1, u64::MAX, 1).agent
}

fn events(news: Vec<AgentEntry>) -> Vec<AgentEvent> {
    news.into_iter().map(|entry| entry.event).collect()
}

const fn settled_as(request: u64, how: PermitEnd) -> AgentEvent {
    AgentEvent::Permitted { request, how }
}

#[test]
fn a_call_that_was_permitted_runs_once() {
    let mut agents = started();
    let (first, want) = wants(&mut agents);
    let shown = agent(&mut agents);
    assert_eq!(
        (shown.state, shown.wants, shown.question),
        (AgentState::Waiting, Some(first), None)
    );
    assert_eq!(shown.home.as_deref(), Some("desk"));

    let allowed = PermitAgent { words: Some("only today".to_owned()), ..yes(first, &want) };
    let settled = ask(&mut agents, name::PERMIT, &allowed).unwrap();
    assert_eq!(settled.order, Some(Order::Permit(allowed.clone())));
    assert_eq!(events(settled.news), [settled_as(first, PermitEnd::Allowed)]);
    let shown = agent(&mut agents);
    assert_eq!((shown.state, shown.wants), (AgentState::Working, None));

    // The same answer again, after a lost connection, also once a later one was given.
    let (second, _) = wants(&mut agents);
    let settled = ask(&mut agents, name::PERMIT, &no(second, &want)).unwrap();
    assert_eq!(events(settled.news), [settled_as(second, PermitEnd::Denied)]);
    let again = ask(&mut agents, name::PERMIT, &allowed).unwrap();
    assert_eq!((again.order, again.news), (None, Vec::new()));
    // Another one comes too late, and there is no request that was never made.
    for late in [no(first, &want), yes(second, &want), yes(first, &want), yes(1, &want)] {
        assert_eq!(refused(&mut agents, name::PERMIT, &late), NOT_OPEN, "{late:?}");
    }
}

#[test]
fn only_the_computer_that_started_an_agent_permits_it_something() {
    let mut agents = started();
    let (request, want) = wants(&mut agents);
    for from in [None, Some(&other())] {
        for given in [yes(request, &want), no(request, &want)] {
            let refusal = agents.ask(from, name::PERMIT, body(&given), &offers(), NOW).unwrap_err();
            assert_eq!(refusal.code, NOT_YOURS);
        }
    }
    assert_eq!(agent(&mut agents).wants, Some(request), "it is open still");
    ask(&mut agents, name::PERMIT, &yes(request, &want)).unwrap();

    // One that nobody is known to have started is nobody's to permit something.
    let mut agents = Agents::default();
    agents.ask(None, name::START, body(&start(1)), &offers(), NOW).unwrap();
    let (request, want) = wants(&mut agents);
    for from in [None, Some(&home())] {
        let given = body(&yes(request, &want));
        let refusal = agents.ask(from, name::PERMIT, given, &offers(), NOW).unwrap_err();
        assert_eq!(refusal.code, NOT_YOURS);
    }
}

#[test]
fn a_yes_to_less_than_all_of_it_leaves_the_request_open_for_a_no() {
    let mut agents = started();
    let (request, want) = wants(&mut agents);
    let less = PermitAgent { shown: String::new(), ..yes(request, &want) };
    assert_eq!(refused(&mut agents, name::PERMIT, &less), NOT_SHOWN);
    let by_rule = PermitAgent { by: PermitBy::Rule, ..yes(request, &want) };
    let lasts = answer(request, &want, PermitAnswer::AllowSame);
    for none in [by_rule, lasts] {
        assert_eq!(refused(&mut agents, name::PERMIT, &none), BAD_REQUEST, "{none:?}");
    }
    let by_the_mode = PermitAgent { by: PermitBy::Bypass, ..yes(request, &want) };
    assert_eq!(refused(&mut agents, name::PERMIT, &by_the_mode), NO_MODE, "nobody here sees it");
    let long = PermitAgent { words: Some("x".repeat(MAX_LABEL_BYTES + 1)), ..yes(request, &want) };
    assert_eq!(refused(&mut agents, name::PERMIT, &long), TOO_LARGE);
    assert_eq!(agent(&mut agents).wants, Some(request));
    let no = PermitAgent { answer: PermitAnswer::Deny, by: PermitBy::Rule, ..less };
    let settled = ask(&mut agents, name::PERMIT, &no).unwrap();
    assert_eq!(settled.order, Some(Order::Permit(no)));
}

#[test]
fn a_want_and_a_question_are_two_things() {
    let mut agents = started();
    let question = agents.record(id(1), asked(1), NOW)[0].seq;
    let (request, want) = wants(&mut agents);
    let shown = agent(&mut agents);
    assert_eq!((shown.question, shown.wants), (Some(question), Some(request)));
    let words = |question| AnswerAgent { agent: id(1), question, answers: vec!["yes".to_owned()] };
    assert_eq!(refused(&mut agents, name::ANSWER, &words(request)), NOT_OPEN);
    assert_eq!(refused(&mut agents, name::PERMIT, &yes(question, &want)), NOT_OPEN);
    // A session that takes one for the other settles nothing.
    let crossed = [
        AgentEvent::Settled { question: request, answered: false },
        settled_as(question, PermitEnd::Expired),
    ];
    for event in crossed {
        assert_eq!(agents.record(id(1), event, NOW), []);
    }

    ask(&mut agents, name::ANSWER, &words(question)).unwrap();
    assert_eq!(state(&mut agents, 1), AgentState::Waiting, "it still wants something");
    ask(&mut agents, name::PERMIT, &yes(request, &want)).unwrap();
    assert_eq!(state(&mut agents, 1), AgentState::Working);
}

#[test]
fn an_agent_that_wants_something_can_still_be_told_more() {
    let mut agents = started();
    let (request, _) = wants(&mut agents);
    let told = ask(&mut agents, name::TELL, &tell(1, 1, "leave that file alone")).unwrap();
    assert!(told.order.is_some());
    let shown = agent(&mut agents);
    assert_eq!((shown.state, shown.wants), (AgentState::Waiting, Some(request)));
}

#[test]
fn a_want_ends_with_its_time_its_turn_and_its_agent() {
    let mut agents = started();
    let (request, want) = wants(&mut agents);
    let expired = settled_as(request, PermitEnd::Expired);
    assert_eq!(events(agents.record(id(1), expired.clone(), NOW)), [expired]);
    assert_eq!(state(&mut agents, 1), AgentState::Working);
    assert_eq!(refused(&mut agents, name::PERMIT, &yes(request, &want)), NOT_OPEN);

    // Of one that nothing was left to do for, when it asked.
    agents.record(id(1), turn_ended(), NOW);
    let (request, _) = wants(&mut agents);
    agents.record(id(1), settled_as(request, PermitEnd::Expired), NOW);
    assert_eq!(state(&mut agents, 1), AgentState::Idle);

    let ((first, _), (second, _)) = (wants(&mut agents), wants(&mut agents));
    let withdrawn = |request| settled_as(request, PermitEnd::Withdrawn);
    let settled = ask(&mut agents, name::INTERRUPT, &interrupt(1, 1)).unwrap();
    assert_eq!(events(settled.news), [withdrawn(first), withdrawn(second)]);
    for over in [turn_ended(), GONE] {
        let (request, _) = wants(&mut agents);
        let news = events(agents.record(id(1), over.clone(), NOW));
        assert_eq!(news, [withdrawn(request), over], "it is never open once that is told");
    }
}

#[test]
fn an_agent_that_is_being_ended_wants_nothing_any_more() {
    let mut agents = started();
    let (request, want) = wants(&mut agents);
    assert_eq!(agents.home(id(1)), Ok(Some(&home())));
    ask(&mut agents, name::STOP, &OneAgent { agent: id(1) }).unwrap();
    let shown = agent(&mut agents);
    assert_eq!((shown.state, shown.wants), (AgentState::Working, None));
    assert_eq!(refused(&mut agents, name::PERMIT, &yes(request, &want)), ENDED);
    assert_eq!(agents.home(id(1)).unwrap_err().code, ENDED);
    assert_eq!(agents.home(id(2)).unwrap_err().code, NO_AGENT);
}

#[test]
fn an_agent_waits_for_only_so_many_permissions_and_none_too_long_to_read() {
    let mut agents = started();
    // Questions are counted for themselves.
    agents.record(id(1), asked(1), NOW);
    let (first, small) = wants(&mut agents);
    for _ in 1..MAX_OPEN_WANTS {
        wants(&mut agents);
    }
    assert_eq!(agents.record(id(1), AgentEvent::Wants(small.clone()), NOW), []);
    ask(&mut agents, name::PERMIT, &no(first, &small)).unwrap();

    let long = "x".repeat(eileen_contracts::mesh::MAX_WANT_BYTES);
    let long = Want { tool: Untrusted::new(long), ..small.clone() };
    let many = Want { needs: vec![WantNeed::Yes; 17], ..small };
    for want in [long, many] {
        assert_eq!(agents.record(id(1), AgentEvent::Wants(want), NOW), []);
    }
    wants(&mut agents);
}

#[test]
fn an_open_want_is_kept_whatever_comes_after_it() {
    let mut agents = started();
    let (request, want) = wants(&mut agents);
    for _ in 0..=KEPT_ENTRIES {
        agents.record(id(1), said("x"), NOW);
    }
    let read = page(&mut agents, 1, request - 1, 2);
    assert!(read.first_kept > request, "it would be gone");
    assert_eq!(read.entries[0].event, AgentEvent::Wants(want.clone()));
    ask(&mut agents, name::PERMIT, &yes(request, &want)).unwrap();
    let read = page(&mut agents, 1, request - 1, 2);
    assert_eq!(read.entries[0].seq, read.first_kept);
}
