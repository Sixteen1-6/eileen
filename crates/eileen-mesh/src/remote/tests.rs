use eileen_contracts::ids::{AgentId, Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEntry, AgentEvent, AgentList, AgentNews, AgentPage, AgentState, PermitAnswer, PermitBy,
    ReadAgent, WantNeed, name,
};
use serde_json::json;
use tokio::time::sleep;

use super::state::SLEPT;
use super::*;
use crate::agents::{NO_MODE, NOT_SHOWN};
use crate::host::tests::body;
use crate::node::{BAD_REQUEST, TOO_LARGE};
use crate::permit::tests::{permit, want};

const SECOND: Duration = Duration::from_secs(1);

fn remote() -> (Remote, broadcast::Receiver<MeshEvent>) {
    let (events, heard) = broadcast::channel(16);
    (Remote::new(MachineId::from_random([1; 16]), events), heard)
}

fn run(number: u8) -> RunId {
    RunId::from_random([number; 16])
}

/// A connection comes up, whose node has just refused to list its agents.
fn link(remote: &Remote) {
    remote.up(&run(1));
    let asked = made(remote);
    assert_eq!(asked.last().map(String::as_str), Some(name::LIST));
    for (id, name) in (10..).zip(asked) {
        let refused = || Err(Refusal::new(BAD_REQUEST, ""));
        let answer = if name == name::LIST { refused() } else { Ok(Body::new()) };
        remote.heard(Heard::Answer { id, answer });
    }
}

/// The names of what is made now, each under its place from 10 on.
fn made(remote: &Remote) -> Vec<String> {
    let mut made = Vec::new();
    remote.state().make(|name, _| {
        made.push(name.to_owned());
        Ok(9 + made.len() as u64)
    });
    made
}

/// How a request ends, and after how long.
async fn carried(remote: &Remote, name: &str) -> (Result<Body, MeshError>, Duration) {
    let asked = Instant::now();
    let answer = remote.carry(name, Body::new()).await;
    (answer, asked.elapsed())
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_is_away_is_waited_for_until_a_minute_after_it_was_lost() {
    let (remote, _events) = remote();
    let (answer, took) = carried(&remote, "one").await;
    assert_eq!((answer, took), (Err(MeshError::Away("it was not seen yet".into())), AWAY_DEADLINE));
    let (answer, took) = carried(&remote, "one").await;
    assert!(matches!(answer, Err(MeshError::Away(_))));
    assert_eq!(took, Duration::ZERO, "it has been away for too long already");

    link(&remote);
    sleep(100 * SECOND).await;
    remote.away("it was cut", AWAY_DEADLINE);
    sleep(20 * SECOND).await;
    let (answer, took) = carried(&remote, "one").await;
    assert_eq!((answer, took), (Err(MeshError::Away("it was cut".into())), 40 * SECOND));
    link(&remote);
    assert!(made(&remote).is_empty(), "nobody waits for it any more");
}

#[tokio::test(start_paused = true)]
async fn a_request_is_made_again_after_a_cut_and_gets_its_answer() {
    let (remote, _events) = remote();
    let connections = async {
        sleep(SECOND).await;
        link(&remote);
        assert_eq!(made(&remote), ["one"]);
        remote.away("it was cut", AWAY_DEADLINE);
        sleep(50 * SECOND).await;
        link(&remote);
        assert_eq!(made(&remote), ["one"], "again");
        remote.heard(Heard::Answer { id: 10, answer: Ok(Body::new()) });
    };
    let (ended, ()) = tokio::join!(carried(&remote, "one"), connections);
    assert_eq!(ended, (Ok(Body::new()), 51 * SECOND));
}

#[tokio::test(start_paused = true)]
async fn a_request_that_may_have_been_carried_out_says_so_when_it_ends() {
    let (remote, _events) = remote();
    let connections = async {
        link(&remote);
        // The connection comes and goes, and each time takes the request with it.
        for _ in 0..20 {
            sleep(5 * SECOND).await;
            drop(made(&remote));
            remote.away("it was cut", AWAY_DEADLINE);
            sleep(5 * SECOND).await;
            link(&remote);
        }
    };
    let (ended, ()) = tokio::join!(carried(&remote, "one"), connections);
    assert_eq!(ended, (Err(MeshError::NoAnswer), CARRY_DEADLINE));

    let cut = async {
        sleep(SECOND).await;
        assert_eq!(made(&remote), ["two"]);
        remote.away("it was cut", AWAY_DEADLINE);
    };
    let (ended, ()) = tokio::join!(carried(&remote, "two"), cut);
    assert_eq!(ended, (Err(MeshError::NoAnswer), SECOND + AWAY_DEADLINE));
}

#[tokio::test(start_paused = true)]
async fn a_request_that_a_connection_never_had_room_for_was_not_asked() {
    let (remote, _events) = remote();
    link(&remote);
    let (answer, took) = carried(&remote, "one").await;
    let Err(MeshError::Refused(refusal)) = answer else { panic!("{answer:?}") };
    assert_eq!((refusal.code.as_str(), took), (BUSY, CARRY_DEADLINE));
}

#[tokio::test(start_paused = true)]
async fn a_request_past_all_places_is_refused_at_once() {
    let (remote, _events) = remote();
    let waits: Vec<_> = (0..MAX_CARRIED)
        .map(|_| {
            let (asker, answer) = oneshot::channel();
            remote.state().ask("one", Body::new(), asker, Duration::ZERO).unwrap();
            answer
        })
        .collect();
    let (answer, took) = carried(&remote, "one more").await;
    let Err(MeshError::Refused(refusal)) = answer else { panic!("{answer:?}") };
    assert_eq!((refusal.code.as_str(), took), (BUSY, Duration::ZERO));
    drop(waits);
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_never_lists_its_agents_is_what_a_request_ends_with() {
    let (remote, _events) = remote();
    let silent = async {
        remote.up(&run(1));
        assert_eq!(made(&remote), [name::MODE, name::LIST]);
        remote.heard(Heard::Answer { id: 10, answer: Ok(Body::new()) });
        remote.heard(Heard::Expired(11));
        loop {
            assert_eq!(made(&remote), [name::LIST], "again and again, and nothing else");
            sleep(20 * SECOND).await;
            remote.heard(Heard::Expired(10));
        }
    };
    let (answer, took) = tokio::select! {
        ended = carried(&remote, "one") => ended,
        _ = silent => panic!("it goes on"),
    };
    let unlisted = "it did not list its agents".to_owned();
    assert_eq!((answer, took), (Err(MeshError::Away(unlisted)), CARRY_DEADLINE));
}

#[tokio::test(start_paused = true)]
async fn a_request_outlives_a_cut_however_long_eileen_has_been_running() {
    let (remote, _events) = remote();
    link(&remote);
    sleep(300 * SECOND).await;
    let cut = async {
        sleep(SECOND).await;
        remote.away("it was cut", AWAY_DEADLINE);
        sleep(10 * SECOND).await;
        link(&remote);
        assert_eq!(made(&remote), ["one"], "it was asked just now");
        remote.heard(Heard::Answer { id: 10, answer: Ok(Body::new()) });
    };
    let (ended, ()) = tokio::join!(carried(&remote, "one"), cut);
    assert_eq!(ended, (Ok(Body::new()), 11 * SECOND));
}

#[tokio::test(start_paused = true)]
async fn a_late_cut_gives_a_request_no_more_time() {
    let (remote, _events) = remote();
    link(&remote);
    let cut = async {
        sleep(100 * SECOND).await;
        remote.away("it was cut", AWAY_DEADLINE);
    };
    let (ended, ()) = tokio::join!(carried(&remote, "one"), cut);
    assert_eq!(ended, (Err(MeshError::Away("it was cut".to_owned())), CARRY_DEADLINE));
}

#[tokio::test(start_paused = true)]
async fn what_was_asked_before_a_sleep_is_not_made_after_it() {
    let (remote, _events) = remote();
    link(&remote);
    let sleeps = async {
        assert_eq!(made(&remote), ["one"]);
        remote.away("it was cut", AWAY_DEADLINE);
        sleep(SECOND).await;
        remote.sleep(3600 * SECOND);
        link(&remote);
        assert_eq!(made(&remote), Vec::<String>::new());
    };
    let later = async {
        sleep(SECOND / 2).await;
        carried(&remote, "two").await
    };
    let (one, two, ()) = tokio::join!(carried(&remote, "one"), later, sleeps);
    assert_eq!(one, (Err(MeshError::NoAnswer), SECOND), "it may have been carried out");
    assert_eq!(two, (Err(MeshError::Away(SLEPT.to_owned())), SECOND / 2));

    let answers = async {
        sleep(SECOND).await;
        assert_eq!(made(&remote), ["three"], "what is asked now is made");
        remote.heard(Heard::Answer { id: 10, answer: Ok(Body::new()) });
    };
    let (three, ()) = tokio::join!(carried(&remote, "three"), answers);
    assert_eq!(three, (Ok(Body::new()), SECOND));
}

#[tokio::test(start_paused = true)]
async fn after_a_page_that_took_long_the_next_asks_for_less() {
    let (remote, _events) = remote();
    link(&remote);
    let wanted = ReadAgent { agent: AgentId::from_parts(1, 1), after: 0, limit: 100 };
    let page = json!({ "entries": [0, 0, 0, 0] }).as_object().unwrap().clone();
    let mut limits = Vec::new();
    for _ in 0..3 {
        let connection = async {
            remote.state().make(|_, with| {
                limits.push(with["limit"].clone());
                Ok(10)
            });
            sleep(10 * SECOND).await;
            remote.heard(Heard::Answer { id: 10, answer: Ok(page.clone()) });
        };
        let (came, ()) = tokio::join!(remote.carry(name::READ, body(&wanted)), connection);
        assert_eq!(came, Ok(page.clone()));
    }
    assert_eq!(limits, [100, 2, 2], "as many as come in five seconds");
}

#[tokio::test(start_paused = true)]
async fn a_request_that_nobody_waits_for_any_more_is_not_made() {
    let (remote, _events) = remote();
    tokio::select! {
        answer = remote.carry("one", Body::new()) => panic!("{answer:?}"),
        () = sleep(SECOND) => {}
    }
    link(&remote);
    assert!(made(&remote).is_empty(), "nobody would hear the answer");
}

#[tokio::test(start_paused = true)]
async fn nobody_waits_for_a_computer_that_does_not_return() {
    let (remote, _events) = remote();
    link(&remote);
    let leaves = async {
        sleep(SECOND).await;
        remote.away("it was cut", AWAY_DEADLINE);
        remote.away("it is paired no more", Duration::ZERO);
    };
    let ((answer, took), ()) = tokio::join!(carried(&remote, "one"), leaves);
    assert_eq!((answer, took), (Err(MeshError::Away("it is paired no more".into())), SECOND));
    assert_eq!(carried(&remote, "two").await.1, Duration::ZERO, "nor does a later request");
}

#[tokio::test]
async fn the_agents_of_an_earlier_run_are_told_as_gone() {
    let (remote, mut events) = remote();
    remote.up(&run(1));
    remote.state().make(|_, _| Ok(1));
    let none = AgentList { routes: Vec::new(), agents: Vec::new() };
    remote.heard(Heard::Answer { id: 1, answer: Ok(body(&none)) });
    let agent = AgentId::from_parts(1, 1);
    let entry = AgentEntry {
        seq: 1,
        at: WallTime(5),
        event: AgentEvent::Started { model: None, folder: None },
    };
    let news = AgentNews { agent, entry };
    remote.heard(Heard::Event { name: name::ENTRY.to_owned(), with: body(&news) });
    remote.up(&run(1));
    remote.up(&run(2));
    for what in [Happened::News(news), Happened::Gone { agent }] {
        let machine = MachineId::from_random([1; 16]);
        assert_eq!(events.try_recv().unwrap(), MeshEvent { machine, what });
    }
    assert!(events.try_recv().is_err(), "nothing else happened");
}

/// The entry that says so may be lost, and then only an answer shows it.
#[tokio::test(start_paused = true)]
async fn what_an_agent_wants_no_more_is_not_open_here_once_somebody_answers_it() {
    let agent = Agent {
        id: AgentId::from_parts(1, 1),
        route: Route::CLAUDE,
        label: Untrusted::new("fixer".to_owned()),
        folder: Untrusted::new("~/work".to_owned()),
        state: AgentState::Waiting,
        since: None,
        question: None,
        wants: Some(1),
        home: None,
        last: 1,
    };
    let list = AgentList { routes: Vec::new(), agents: vec![agent.clone()] };
    let wants = AgentEvent::Wants(want(&[WantNeed::Yes]));
    let entries = vec![AgentEntry { seq: 1, at: WallTime(5), event: wants }];
    let page = AgentPage { agent: agent.clone(), entries, first_kept: 1 };
    let refused = |code| Err(Refusal::new(code, ""));
    let taken = Ok(body(&Agent { wants: None, ..agent }));
    for (answer, open) in [
        (taken, 0),
        (refused(ENDED), 0),
        (refused(NO_AGENT), 0),
        (refused(NOT_OPEN), 0),
        (refused(NOT_YOURS), 0),
        // The yes did not count, and the agent waits still.
        (refused(NOT_SHOWN), 1),
        (refused(NO_MODE), 1),
        (refused(TOO_LARGE), 1),
        (refused(BAD_REQUEST), 1),
    ] {
        let (remote, _events) = remote();
        remote.up(&run(1));
        assert_eq!(made(&remote), [name::MODE, name::LIST]);
        for (id, answer) in [(10, Body::new()), (11, body(&list))] {
            remote.heard(Heard::Answer { id, answer: Ok(answer) });
        }
        assert_eq!(made(&remote), [name::READ]);
        remote.heard(Heard::Answer { id: 10, answer: Ok(body(&page)) });
        assert_eq!(remote.wants().len(), 1);
        let yes = permit(&want(&[WantNeed::Yes]), PermitAnswer::AllowOnce, PermitBy::Person);
        let hears = async {
            assert_eq!(made(&remote), [name::PERMIT]);
            remote.heard(Heard::Answer { id: 10, answer: answer.clone() });
        };
        let (given, ()) = tokio::join!(remote.permit(PermitAgent { request: 1, ..yes }), hears);
        assert_eq!((given.is_ok(), remote.wants().len()), (answer.is_ok(), open), "{answer:?}");
    }
}
