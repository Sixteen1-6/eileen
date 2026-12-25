//! Which agents run on another computer, as far as it has said.

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::AgentEnd;

use super::*;

fn id(number: u128) -> AgentId {
    AgentId::from_parts(1, number)
}

fn agent(number: u128, state: AgentState) -> Agent {
    Agent {
        id: id(number),
        route: Route::CLAUDE,
        label: Untrusted::new(format!("agent {number}")),
        folder: Untrusted::new("~/work".to_owned()),
        state,
        since: None,
        question: None,
        wants: None,
        home: None,
        last: 1,
    }
}

/// Entry `seq` of an agent.
fn news(number: u128, seq: u64, event: AgentEvent) -> AgentNews {
    AgentNews { agent: id(number), entry: AgentEntry { seq, at: WallTime(0), event } }
}

const ENDS: AgentEvent = AgentEvent::Ended { reason: AgentEnd::Exited };

/// Those that run there, once these were listed.
fn listed(agents: &[Agent]) -> Follow {
    let mut follow = Follow::default();
    follow.list(agents);
    follow
}

fn running(follow: &Follow) -> Vec<AgentId> {
    follow.running().into_iter().map(|(id, _)| id).collect()
}

#[test]
fn one_that_was_just_started_is_known_by_its_name() {
    let mut follow = Follow::default();
    let one = agent(1, AgentState::Starting);
    follow.is(&one);
    assert_eq!(running(&follow), [], "nothing is followed before the first list");
    follow.list(&[]);
    follow.is(&one);
    assert_eq!(follow.running(), [(id(1), Who::of(&one))]);
    assert!(follow.knows(id(1)) && !follow.knows(id(2)), "the bypass mode can be on for it");
    assert_eq!(follow.next(), None, "its first entry is on its way");
    let first = news(1, 1, AgentEvent::Started { model: None, folder: None });
    assert_eq!(follow.news(first.clone()), Some(Happened::News(first)));
}

/// Its entry says that it has ended, the list, a page or another answer does, or it is not there
/// any more. A word that comes late does not bring it back.
#[test]
fn one_that_has_ended_runs_no_more_however_that_is_heard() {
    let (runs, ended) = (agent(1, AgentState::Working), agent(1, AgentState::Ended));
    let page = AgentPage { agent: ended.clone(), first_kept: 1, entries: Vec::new() };
    let heard: [&dyn Fn(&mut Follow); 7] = [
        &|follow| drop(follow.news(news(1, 2, ENDS))),
        &|follow| drop(follow.list(std::slice::from_ref(&ended))),
        &|follow| drop(follow.page(id(1), Some(page.clone()))),
        &|follow| follow.is(&ended),
        &|follow| drop(follow.list(&[])),
        &|follow| drop(follow.refused(id(1), true)),
        &|follow| drop(follow.start_over()),
    ];
    for (which, hears) in heard.iter().enumerate() {
        let mut follow = listed(std::slice::from_ref(&runs));
        assert_eq!(running(&follow), [id(1)]);
        hears(&mut follow);
        assert_eq!(running(&follow), [], "{which}");
        follow.is(&runs);
        assert_eq!(running(&follow), [], "{which}: a late word");
    }
    assert_eq!(running(&listed(&[ended])), [], "it had ended before");
}

#[test]
fn so_many_agents_run_there_and_no_more() {
    let many = MAX_FOLLOWED as u128;
    let all: Vec<_> = (1..=many + 1).map(|number| agent(number, AgentState::Working)).collect();
    let mut follow = listed(&all);
    let newest: Vec<_> = (2..=many + 1).map(id).collect();
    assert_eq!(running(&follow), newest);
    let another = agent(many + 2, AgentState::Working);
    follow.is(&another);
    assert_eq!(running(&follow), newest, "no place is free");
    follow.news(news(5, 2, ENDS));
    assert_eq!(running(&follow).len(), MAX_FOLLOWED - 1);
    follow.is(&another);
    assert_eq!(running(&follow).len(), MAX_FOLLOWED, "one that ended makes room");
}
