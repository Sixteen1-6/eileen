use std::collections::BTreeMap;
use std::time::Duration;

use eileen_contracts::mesh::AgentState;
use tokio::io::{DuplexStream, duplex};
use tokio::time::sleep;

use super::*;
use crate::agents::SERVES;
use crate::conn::{Accepted, accept, dial};
use crate::host::MAX_NEWS;
use crate::host::tests::{BURST, host, id, one, page, settle, start, tell};
use crate::link::Fresh;
use crate::node::{About, MachineId};
use crate::roster::Roster;

fn about() -> About {
    About {
        machine: MachineId::from_random([0; 16]),
        release: "0.1.0".to_owned(),
        can: BTreeMap::new(),
        serves: SERVES,
        expects: None,
    }
}

/// The asking computer's end of a connection, and the host's.
async fn linked(room: usize) -> (Conn<DuplexStream>, Conn<DuplexStream>) {
    let roster = |seed: u8| Roster::new([seed; 16], [seed; 32]).unwrap();
    let (mut asks, mut runs) = (roster(1), roster(2));
    asks.pair(runs.keys().public(), "runs", None).unwrap();
    runs.pair(asks.keys().public(), "asks", Some("asks:4848")).unwrap();
    let (near, far) = duplex(room);
    let (near, far) = tokio::join!(
        dial(near, &asks, runs.keys().public(), about(), Fresh::new([3; 33])),
        accept(far, &runs, about(), || None, Fresh::new([4; 33])),
    );
    let Accepted::Linked(far) = far.unwrap() else { panic!("it asked to link") };
    (near.unwrap(), *far)
}

#[tokio::test(start_paused = true)]
async fn a_home_starts_an_agent_and_hears_what_it_does_until_it_leaves() {
    let host = host();
    let (mut home, mut here) = linked(1 << 16).await;
    let asks = async {
        let asked = home.ask(name::START, &start(1, "work")).unwrap();
        let mut heard = Vec::new();
        let mut answered = false;
        while heard.len() < 2 || !answered {
            match home.next().await.unwrap() {
                Heard::Answer { id, answer } => {
                    assert_eq!(id, asked);
                    answer.unwrap();
                    answered = true;
                }
                Heard::Event { name, with } => {
                    assert_eq!(name, name::ENTRY);
                    let news: AgentNews = serde_json::from_value(Value::Object(with)).unwrap();
                    assert_eq!(news.agent, id(1));
                    heard.push(news.entry);
                }
                Heard::Greeted(_) | Heard::Ask { .. } | Heard::Expired(_) => panic!("not said"),
            }
        }
        home.close().await;
        heard
    };
    let (end, heard) = tokio::join!(talk(&mut here, Some(&host), None), asks);
    assert_eq!(end, End::Closed);
    let page = page(&host, 1);
    assert_eq!(heard, page.entries, "the same entries, in order");
    assert_eq!(page.agent.state, AgentState::Working, "it works on after the home left");
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_is_no_home_gets_no_orders_done_and_hears_nothing() {
    let host = host();
    host.ask(name::START, start(1, "work")).unwrap();
    let (mut other, mut here) = linked(1 << 16).await;
    let asks = async {
        for (asked, with) in
            [(name::LIST, Body::new()), (name::START, start(2, "work")), (name::STOP, one(1))]
        {
            let id = other.ask(asked, &with).unwrap();
            let Heard::Answer { id: answered, answer } = other.next().await.unwrap() else {
                panic!("an entry reached it")
            };
            assert_eq!((answered, answer.unwrap_err().code.as_str()), (id, NOT_ALLOWED));
        }
        host.ask(name::TELL, tell(1, 1, "secret")).unwrap();
        tokio::select! {
            heard = other.next() => panic!("{heard:?}"),
            () = sleep(Duration::from_secs(5)) => {}
        }
        other.close().await;
    };
    assert_eq!(tokio::join!(talk(&mut here, None, None), asks).0, End::Closed);
    assert_eq!(page(&host, 1).agent.state, AgentState::Working);
}

#[tokio::test(start_paused = true)]
async fn a_home_that_falls_behind_is_cut_off_and_reads_the_rest() {
    let host = host();
    let (mut home, mut here) = linked(256).await;
    let talk = async {
        let end = talk(&mut here, Some(&host), None).await;
        drop(here);
        end
    };
    let asks = async {
        settle().await;
        host.ask(name::START, start(1, "flood")).unwrap();
        loop {
            if let Err(end) = home.next().await {
                break end;
            }
        }
    };
    assert_eq!(tokio::join!(talk, asks), (End::Cut, End::Cut));
    assert_eq!(page(&host, 1).agent.last, 2 + 2 * MAX_NEWS.get() as u64, "nothing was lost here");
}

#[tokio::test(start_paused = true)]
async fn a_burst_waits_for_the_connection_and_cuts_nobody_off() {
    let host = host();
    let (mut home, mut here) = linked(1 << 16).await;
    let asks = async {
        settle().await;
        host.ask(name::START, start(1, "burst")).unwrap();
        let mut entries = 0;
        while entries < BURST + 2 {
            entries += usize::from(matches!(home.next().await.unwrap(), Heard::Event { .. }));
        }
        home.close().await;
    };
    assert_eq!(tokio::join!(talk(&mut here, Some(&host), None), asks).0, End::Closed);
}
