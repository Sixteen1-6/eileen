//! What an agent on one computer wants, answered on the one that started it.

use eileen_contracts::ids::AgentId;
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEvent, AgentState, PermitAgent, PermitAnswer, PermitBy, PermitEnd, WantNeed,
};

use super::world::roster;
use super::*;
use crate::agents::NOT_OPEN;
use crate::host::tests::{body, events, id as agent, one, said, tell};
use crate::permit::tests::{permit, want};

/// The home of [`paired`], which answers what its agents want.
fn home(roster: Roster, wires: &Wires, bypass: bool) -> (Computer, Permits) {
    let home = Computer::start(parts(roster, wires, 1), Some(wires.listen(HOME).1));
    // Nothing has run yet, so nobody was greeted.
    let permits = home.node.permits(bypass).unwrap();
    assert!(home.node.permits(true).is_none(), "one alone answers");
    (home, permits)
}

/// It, connected to the computer of its agents.
async fn answers(wires: &Wires) -> (Computer, Computer, Permits) {
    let (desk, node) = paired();
    let (home, permits) = home(desk, wires, false);
    let node = Computer::start(parts(node, wires, 2), None);
    home.is_up().await;
    node.is_up().await;
    (home, node, permits)
}

/// The agents that this one started elsewhere and that run there, as far as it knows.
fn running(permits: &Permits) -> Vec<AgentId> {
    permits.agents().into_iter().map(|one| one.agent).collect()
}

/// Two computers that start agents on a third one: a desk, a laptop, and that one.
async fn two_homes(wires: &Wires) -> [(Computer, Option<Permits>); 3] {
    let ((desk, mut node), mut laptop) = (paired(), roster(3));
    laptop.pair(key(2), "worker", None).unwrap();
    node.pair(key(3), "laptop", Some("laptop:1")).unwrap();
    let (desk, desk_permits) = home(desk, wires, false);
    let laptop = Computer::start(parts(laptop, wires, 3), Some(wires.listen("laptop:1").1));
    let laptop_permits = laptop.node.permits(false).unwrap();
    let node = Computer::start(parts(node, wires, 2), None);
    desk.is_up().await;
    laptop.is_up().await;
    [(desk, Some(desk_permits)), (laptop, Some(laptop_permits)), (node, None)]
}

/// The first request that is open, once there is one: a look after each event misses none.
async fn asked(home: &Computer, permits: &Permits) -> Request {
    let mut events = home.node.events();
    loop {
        if let Some(request) = permits.open().into_iter().next() {
            return request;
        }
        events.recv().await.unwrap();
    }
}

/// Starts agent 1 for `home`, which then wants something.
async fn wants(home: &Computer, permits: &Permits) -> Request {
    home.node.carry(&id(2), name::START, start(1, "want")).await.unwrap();
    asked(home, permits).await
}

/// How often each agent's wants were settled there, and what the agent says of it.
fn heard(node: &Computer) -> (usize, Vec<AgentEvent>) {
    let events = events(&node.host, 1);
    let settled = events.iter().filter(|event| matches!(event, AgentEvent::Permitted { .. }));
    let said = events.iter().filter(|event| matches!(event, AgentEvent::Said { .. }));
    (settled.count(), said.cloned().collect())
}

#[tokio::test(start_paused = true)]
async fn what_an_agent_there_wants_is_shown_and_answered_here() {
    let wires = Wires::default();
    let (home, node, permits) = answers(&wires).await;
    let request = wants(&home, &permits).await;
    let number = page(&node.host, 1).agent.wants.unwrap();
    let shown = Request {
        machine: id(2),
        computer: "worker".to_owned(),
        agent: agent(1),
        label: Untrusted::new("fixer".to_owned()),
        route: Route::CLAUDE,
        number,
        asked: WallTime(5),
        want: want(&[WantNeed::Yes]),
    };
    assert_eq!(request, shown);

    let words = Some("only now".to_owned());
    let given = permits
        .settle(&request, PermitAnswer::AllowOnce, PermitBy::Person, words.clone())
        .await
        .unwrap();
    assert_eq!((given.state, given.wants), (AgentState::Working, None));
    assert_eq!(permits.open(), [], "the answer says so");
    settle().await;
    let hears = vec![said("Some(ThisCall) by Person: Some(\"only now\")")];
    assert_eq!(heard(&node), (1, hears.clone()));
    // The same answer again is the same, and another one is too late.
    permits.settle(&request, PermitAnswer::AllowOnce, PermitBy::Person, words).await.unwrap();
    let late = permits.settle(&request, PermitAnswer::Deny, PermitBy::Person, None).await;
    assert!(matches!(late, Err(MeshError::Refused(refusal)) if refusal.code == NOT_OPEN));
    assert_eq!(heard(&node), (1, hears));
}

#[tokio::test(start_paused = true)]
async fn an_agent_waits_for_nobody_where_nobody_answers() {
    // Nothing answers there; it does, and does not know the bypass mode; it knows that too.
    for (answers, hears) in
        [(None, "nobody can"), (Some(false), "the bypass mode"), (Some(true), "")]
    {
        let wires = Wires::default();
        let (desk, node) = paired();
        let home = Computer::start(parts(desk, &wires, 1), Some(wires.listen(HOME).1));
        let permits = answers.map(|bypass| home.node.permits(bypass).unwrap());
        let node = Computer::start(parts(node, &wires, 2), None);
        home.is_up().await;
        home.node.carry(&id(2), name::START, start(1, "want the mode")).await.unwrap();
        settle().await;
        let (_, said) = heard(&node);
        match said.as_slice() {
            [] => assert_eq!(permits.unwrap().open().len(), 1, "{answers:?}"),
            [AgentEvent::Said { text }] => {
                assert!(!hears.is_empty() && text.get().contains(hears), "{answers:?}: {text:?}");
            }
            more => panic!("{answers:?}: {more:?}"),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_computer_answers_only_the_agents_that_it_started() {
    let wires = Wires::default();
    let [(desk, desk_permits), (_laptop, laptop_permits), (node, _)] = two_homes(&wires).await;
    let (desk_permits, laptop_permits) = (desk_permits.unwrap(), laptop_permits.unwrap());

    let request = wants(&desk, &desk_permits).await;
    settle().await;
    assert_eq!(laptop_permits.open(), [], "it hears of it, and it is not its to answer");
    let yes =
        laptop_permits.settle(&request, PermitAnswer::AllowOnce, PermitBy::Person, None).await;
    let Err(MeshError::Refused(refusal)) = yes else { panic!("it was taken: {yes:?}") };
    assert_eq!(refusal.code, crate::agents::NOT_YOURS);
    assert_eq!(heard(&node), (0, Vec::new()));
    desk_permits.settle(&request, PermitAnswer::Deny, PermitBy::Person, None).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_computer_knows_by_name_which_agents_it_started() {
    let wires = Wires::default();
    let [(desk, desk_permits), (laptop, laptop_permits), _node] = two_homes(&wires).await;
    let (desk_permits, laptop_permits) = (desk_permits.unwrap(), laptop_permits.unwrap());
    assert_eq!(desk_permits.agents(), []);
    desk.node.carry(&id(2), name::START, start(1, "work")).await.unwrap();
    let first = Started {
        machine: id(2),
        computer: "worker".to_owned(),
        agent: agent(1),
        label: Untrusted::new("fixer".to_owned()),
        route: Route::CLAUDE,
    };
    assert_eq!(desk_permits.agents(), std::slice::from_ref(&first), "from the answer on");
    laptop.node.carry(&id(2), name::START, start(2, "work")).await.unwrap();
    settle().await;
    assert_eq!(running(&desk_permits), [agent(1)], "it hears of the other one, which is not its");
    assert_eq!(running(&laptop_permits), [agent(2)]);

    // Eileen starts again here.
    let roster = desk.disk.last();
    drop(desk_permits);
    desk.crash(&wires);
    let (desk, permits) = home(roster, &wires, false);
    assert_eq!(permits.agents(), []);
    desk.is_up().await;
    settle().await;
    assert_eq!(permits.agents(), [first]);
    desk.node.carry(&id(2), name::STOP, one(1)).await.unwrap();
    settle().await;
    assert_eq!((running(&permits), running(&laptop_permits)), (vec![], vec![agent(2)]));
}

#[tokio::test(start_paused = true)]
async fn an_agent_of_a_computer_that_is_away_runs_until_that_one_says_otherwise() {
    let wires = Wires::default();
    let (home, node, permits) = answers(&wires).await;
    for number in [1, 2] {
        home.node.carry(&id(2), name::START, start(number, "work")).await.unwrap();
    }
    wires.dark(HOME, true);
    wires.all(HOME, Line::Cut);
    node.host.ask(name::STOP, one(1)).unwrap();
    sleep(1000 * SECOND).await;
    assert_eq!(running(&permits), [agent(1), agent(2)], "nobody here can know");
    wires.dark(HOME, false);
    home.is_up().await;
    settle().await;
    assert_eq!(running(&permits), [agent(2)]);

    // Eileen starts again there, where no agent outlives it.
    let roster = node.disk.last();
    node.crash(&wires);
    settle().await;
    assert_eq!(running(&permits), [agent(2)]);
    let node = Computer::start(parts(roster, &wires, 2), None);
    home.is_up().await;
    node.is_up().await;
    settle().await;
    assert_eq!(running(&permits), []);
}

#[tokio::test(start_paused = true)]
async fn an_agent_is_known_also_when_nobody_waited_for_its_start() {
    let wires = Wires::default();
    let (home, _node, permits) = answers(&wires).await;
    wires.all(HOME, Line::Held);
    let machine = id(2);
    let started = home.node.carry(&machine, name::START, start(1, "work"));
    assert!(timeout(5 * SECOND, started).await.is_err());
    assert_eq!(running(&permits), []);
    wires.all(HOME, Line::Open);
    settle().await;
    assert_eq!(running(&permits), [agent(1)]);
}

#[tokio::test(start_paused = true)]
async fn what_a_tool_can_send_permits_nothing() {
    let wires = Wires::default();
    let (home, node, permits) = answers(&wires).await;
    let request = wants(&home, &permits).await;
    let yes = permit(&request.want, PermitAnswer::AllowOnce, PermitBy::Person);
    let yes = PermitAgent { agent: request.agent, request: request.number, ..yes };
    let sent = home.node.carry(&id(2), name::PERMIT, body(&yes)).await;
    let Err(MeshError::Refused(refusal)) = sent else { panic!("it was taken: {sent:?}") };
    assert_eq!(refusal.code, NOT_ALLOWED);
    settle().await;
    assert_eq!((permits.open().len(), heard(&node).0), (1, 0));
}

#[tokio::test(start_paused = true)]
async fn what_was_open_is_found_when_eileen_starts_again_here() {
    let wires = Wires::default();
    let (desk, node, permits) = answers(&wires).await;
    let request = wants(&desk, &permits).await;
    let roster = desk.disk.last();
    drop(permits);
    desk.crash(&wires);
    let (desk, permits) = home(roster, &wires, false);
    assert_eq!(permits.open(), []);
    let found = timeout(30 * SECOND, asked(&desk, &permits)).await.unwrap();
    assert_eq!(found, request);
    permits.settle(&found, PermitAnswer::AllowOnce, PermitBy::Person, None).await.unwrap();
    settle().await;
    assert_eq!(heard(&node), (1, vec![said("Some(ThisCall) by Person: None")]));
}

#[tokio::test(start_paused = true)]
async fn an_answer_counts_once_wherever_the_connection_is_lost() {
    // Before the answer leaves, while it is on its way, and before the other computer's word for it
    // is here.
    for before in 0..12 {
        for fault in [world::Fault::Cut, world::Fault::CutAfter] {
            let wires = Wires::default();
            let (home, node, permits) = answers(&wires).await;
            let request = wants(&home, &permits).await;
            let strike = wires.strike(HOME, before, fault);
            wires.all(HOME, Line::Cut);
            let given = permits
                .settle(&request, PermitAnswer::AllowOnce, PermitBy::Person, None)
                .await
                .unwrap();
            assert_eq!(given.wants, None, "{before} {fault:?}");
            sleep(100 * SECOND).await;
            assert!(strike.when().is_some(), "{before} {fault:?}");
            assert_eq!(
                heard(&node),
                (1, vec![said("Some(ThisCall) by Person: None")]),
                "{before} {fault:?}"
            );
            assert_eq!(permits.open(), [], "{before} {fault:?}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_to_a_computer_that_is_away_can_be_given_again() {
    let wires = Wires::default();
    let (home, node, permits) = answers(&wires).await;
    let request = wants(&home, &permits).await;
    wires.dark(HOME, true);
    wires.all(HOME, Line::Cut);
    let given = permits.settle(&request, PermitAnswer::AllowOnce, PermitBy::Person, None).await;
    assert!(matches!(given, Err(MeshError::Away(_))), "{given:?}");
    assert_eq!(permits.open(), std::slice::from_ref(&request), "it may still be waited for");
    wires.dark(HOME, false);
    home.is_up().await;
    permits.settle(&request, PermitAnswer::Deny, PermitBy::Person, None).await.unwrap();
    let denied = AgentEvent::Permitted { request: request.number, how: PermitEnd::Denied };
    assert!(events(&node.host, 1).contains(&denied));
}

/// It goes on, and nobody is left who could say yes or no.
#[tokio::test(start_paused = true)]
async fn an_agent_whose_home_was_forgotten_waits_for_nobody() {
    let wires = Wires::default();
    let (home, node, _permits) = answers(&wires).await;
    home.node.carry(&id(2), name::START, start(1, "work")).await.unwrap();
    settle().await;
    node.node.forget(key(1)).await.unwrap();
    node.host.ask(name::TELL, tell(1, 1, "want")).unwrap();
    settle().await;
    let (_, said) = heard(&node);
    let [AgentEvent::Said { text }] = said.as_slice() else { panic!("{said:?}") };
    assert!(text.get().contains("nobody can"), "{text:?}");
}

/// Whoever shows what is open looks again after each event of the node.
#[tokio::test(start_paused = true)]
async fn a_computer_that_is_forgotten_is_an_event_also_when_it_was_away() {
    for away in [false, true] {
        let wires = Wires::default();
        let (home, _node, permits) = answers(&wires).await;
        let request = wants(&home, &permits).await;
        if away {
            wires.dark(HOME, true);
            wires.all(HOME, Line::Cut);
            settle().await;
        }
        assert_eq!(permits.open(), [request], "away: {away}");
        let mut events = home.node.events();
        home.node.forget(key(2)).await.unwrap();
        assert_eq!(told(&mut events), [Happened::Away], "away: {away}");
        assert_eq!(permits.open(), [], "away: {away}");
    }
}
