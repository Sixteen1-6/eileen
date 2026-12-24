//! Lists of computers and their agents within the room there is, and where an agent was found.

use eileen_contracts::tools::mesh::MeshState;

use super::*;
use crate::tools::find::{Known, Machines};
use crate::tools::list::list;
use crate::tools::spec;

const NOW: WallTime = WallTime(1_000_000_000);

fn machine(number: u8, label: &str) -> Machine {
    let id = Some(MachineId::from_random([number; 16]));
    let reach = Reach::Up { since: WallTime(0), release: Untrusted::new("0.1.0".to_owned()) };
    Machine { id, label: label.to_owned(), reach }
}

/// An agent that has been in its state for `for_s` seconds.
fn agent(number: u128, state: AgentState, question: Option<u64>, for_s: i64) -> Agent {
    Agent {
        id: AgentId::from_parts(1, number),
        route: Route::CLAUDE,
        label: Untrusted::new(format!("agent {number}")),
        folder: Untrusted::new(String::new()),
        state,
        since: Some(WallTime(NOW.0 - for_s * 1_000_000)),
        question,
        last: 1,
    }
}

/// The list of these computers, each with these agents.
fn listed(computers: Vec<(Machine, Vec<Agent>)>) -> MeshListOutput {
    offering(1, computers)
}

/// The same of computers that each say `routes` times that they can start Claude.
fn offering(routes: usize, computers: Vec<(Machine, Vec<Agent>)>) -> MeshListOutput {
    let machines = Machines(computers.iter().map(|(machine, _)| machine.clone()).collect());
    let lists = computers.into_iter().map(|(_, agents)| {
        let version = Some(Untrusted::new("2.0".to_owned()));
        let routes = vec![RouteOffer { route: Route::CLAUDE, version }; routes];
        Some(Ok(AgentList { routes, agents }))
    });
    let lists = machines.0.iter().zip(lists).collect();
    let most = usize::from(spec::LIST) * 2;
    let list = list(&machines, lists, NOW, most);
    assert!(crate::tools::fit::written(&list) <= most);
    list
}

#[test]
fn agents_that_need_somebody_come_first_and_ended_ones_last() {
    use AgentState::{Ended, Idle, Starting, Waiting, Working};
    let agents = vec![
        agent(1, Ended, None, 5),
        agent(2, Working, None, 40),
        agent(3, Idle, None, 60),
        agent(4, Starting, None, 1),
        agent(5, Waiting, Some(3), 10),
        agent(6, Waiting, None, 90),
    ];
    let list = listed(vec![(machine(1, "Desk"), agents)]);
    let shown = list.machines[0].agents.iter();
    let shown: Vec<_> = shown.map(|one| (one.state, one.for_s.unwrap(), one.asks)).collect();
    let expected = [
        (MeshState::AsksYou, 10, Some(3)),
        (MeshState::Idle, 60, None),
        (MeshState::NeedsPermission, 90, None),
        (MeshState::Starting, 1, None),
        (MeshState::Working, 40, None),
        (MeshState::Ended, 5, None),
    ];
    assert_eq!(shown, expected);
}

#[test]
fn a_computer_with_many_agents_leaves_the_others_their_room() {
    let many = |from: u128, count: u128| {
        (from..from + count).map(|number| agent(number, AgentState::Idle, None, 1)).collect()
    };
    let list = listed(vec![
        (machine(1, "Desk"), many(0, 300)),
        (machine(2, "Laptop"), many(1_000, 3)),
        (machine(3, "Mac"), many(2_000, 300)),
    ]);
    let counts = list.machines.iter().map(|one| (one.agents.len(), one.left_out));
    let [(desk, desk_left), laptop, (mac, mac_left)] = counts.collect::<Vec<_>>()[..] else {
        panic!("three computers")
    };
    assert_eq!(laptop, (3, 0));
    assert_eq!((desk + desk_left as usize, mac + mac_left as usize), (300, 300));
    assert!(desk > 20 && desk.abs_diff(mac) <= 1, "{desk} and {mac}");
    assert!(list.machines.iter().all(|one| one.routes.len() == 1), "routes come first");
}

#[test]
fn a_computer_that_offers_a_thousand_routes_still_shows_its_agents() {
    let list =
        offering(1_000, vec![(machine(1, "Desk"), vec![agent(1, AgentState::Idle, None, 1)])]);
    let [desk] = &list.machines[..] else { panic!("one computer") };
    assert_eq!((desk.routes.len(), desk.agents.len(), desk.left_out), (16, 1, 0));
}

#[test]
fn an_agent_stays_on_the_computer_it_was_first_found_on() {
    let [one, other] = [1, 2].map(|number| MachineId::from_random([number; 16]));
    let agent = |number| AgentId::from_parts(1, number);
    let mut known = Known::default();
    known.learn(agent(0), &one);
    known.learn(agent(0), &other);
    assert_eq!(known.of(agent(0)), Some(one));
    for number in 1..=1_024 {
        known.learn(agent(number), &other);
    }
    assert_eq!(known.of(agent(0)), None, "the oldest is forgotten");
    assert_eq!(known.of(agent(1)), Some(other));
}
