mod faults;

use std::collections::BTreeMap;
use std::future::ready;
use std::time::Duration;

use eileen_contracts::mesh::{AgentEnd, AgentEvent, AgentPage, AgentState, ReadAgent};
use tokio::io::{DuplexStream, duplex};
use tokio::time::{Instant, sleep};

use super::*;
use crate::agents::SERVES;
use crate::backend::{Happened, MeshError, MeshEvent};
use crate::conn::tests::slow;
use crate::conn::{Accepted, accept, dial};
use crate::host::MAX_NEWS;
use crate::host::tests::{BURST, body, ended, host, id, one, page, settle, start, tell};
use crate::link::Fresh;
use crate::node::{About, MachineId, RunId};
use crate::remote::AWAY_DEADLINE;
use crate::roster::Roster;

fn about() -> About {
    About {
        machine: MachineId::from_random([0; 16]),
        run: RunId::from_random([5; 16]),
        release: "0.1.0".to_owned(),
        can: BTreeMap::new(),
        serves: SERVES,
        expects: None,
    }
}

/// The asking computer's end of a connection, and the host's.
async fn linked(room: usize) -> (Conn<DuplexStream>, Conn<DuplexStream>) {
    linked_over(duplex(room)).await
}

async fn linked_over(
    (near, far): (DuplexStream, DuplexStream),
) -> (Conn<DuplexStream>, Conn<DuplexStream>) {
    let roster = |seed: u8| Roster::new([seed; 16], [seed; 32]).unwrap();
    let (mut asks, mut runs) = (roster(1), roster(2));
    asks.pair(runs.keys().public(), "runs", None).unwrap();
    runs.pair(asks.keys().public(), "asks", Some("asks:4848")).unwrap();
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

#[tokio::test(start_paused = true)]
async fn a_home_hears_how_its_agents_ended_when_this_computer_closes() {
    let host = host();
    let (mut home, mut here) = linked(1 << 16).await;
    let closes = async {
        settle().await;
        for (number, task) in [(1, "work"), (2, "hang")] {
            host.ask(name::START, start(number, task)).unwrap();
        }
        settle().await;
        host.close().await;
        Instant::now()
    };
    let hears = async move {
        let mut ends = Vec::new();
        loop {
            match home.next().await {
                Ok(Heard::Event { with, .. }) => {
                    let news: AgentNews = serde_json::from_value(Value::Object(with)).unwrap();
                    if matches!(news.entry.event, AgentEvent::Ended { .. }) {
                        ends.push((news.agent, news.entry.event));
                    }
                }
                Ok(heard) => panic!("{heard:?}"),
                Err(end) => break (end, ends),
            }
        }
    };
    let talks = talk(&mut here, Some(&host), None);
    let (end, since, (heard_end, ends)) = tokio::join!(talks, closes, hears);
    assert_eq!((end, heard_end), (End::HostClosed, End::Closed));
    assert_eq!(since.elapsed(), Duration::ZERO, "it waits no longer than the home needs");
    let both = [1, 2].map(|number| (id(number), ended(AgentEnd::NodeClosed)));
    assert_eq!(ends, both);
    // One that comes later is let go at once.
    let (_home, mut here) = linked(1 << 16).await;
    assert_eq!(talk(&mut here, Some(&host), None).await, End::HostClosed);
}

#[tokio::test(start_paused = true)]
async fn a_slow_home_still_hears_how_its_agents_ended_when_this_computer_closes() {
    let host = host();
    // What waits to be sent takes longer than a goodbye may.
    let (mut home, mut here) = linked_over(slow(60 * 1024)).await;
    let closes = async {
        settle().await;
        host.ask(name::START, start(1, "work")).unwrap();
        for input in 1..=3 {
            // It says all of this back.
            host.ask(name::TELL, tell(1, input, &"x".repeat(1 << 16))).unwrap();
        }
        settle().await;
        host.close().await;
    };
    let hears = async move {
        let mut last = None;
        loop {
            match home.next().await {
                Ok(Heard::Event { with, .. }) => last = Some(with),
                Ok(heard) => panic!("{heard:?}"),
                Err(end) => break (end, last.unwrap()),
            }
        }
    };
    let talks = talk(&mut here, Some(&host), None);
    let (end, (), (heard_end, last)) = tokio::join!(talks, closes, hears);
    assert_eq!((end, heard_end), (End::HostClosed, End::Closed), "a goodbye, not a cut");
    let last: AgentNews = serde_json::from_value(Value::Object(last)).unwrap();
    assert_eq!(last.entry.event, ended(AgentEnd::NodeClosed));
}

#[tokio::test(start_paused = true)]
async fn a_home_too_slow_for_the_last_of_it_is_cut_off_and_hears_nothing_twice() {
    let host = host();
    let (mut home, mut here) = linked_over(slow(20 * 1024)).await;
    let talks = async {
        let end = talk(&mut here, Some(&host), None).await;
        // Not needed, and it must go on where the talk was broken off.
        here.close().await;
        end
    };
    let closes = async {
        settle().await;
        host.ask(name::START, start(1, "two megabytes")).unwrap();
        settle().await;
        host.close().await;
    };
    let hears = async move {
        let mut numbers = Vec::new();
        loop {
            match home.next().await {
                Ok(Heard::Event { with, .. }) => {
                    let news: AgentNews = serde_json::from_value(Value::Object(with)).unwrap();
                    numbers.push(news.entry.seq);
                }
                Ok(heard) => panic!("{heard:?}"),
                Err(end) => break (end, numbers),
            }
        }
    };
    let (end, (), (heard_end, numbers)) = tokio::join!(talks, closes, hears);
    assert_eq!((end, heard_end), (End::HostClosed, End::Cut));
    assert!((5..20).contains(&numbers.len()), "{}", numbers.len());
    assert!(numbers.iter().copied().eq(1..=numbers.len() as u64), "in order: {numbers:?}");
}

#[tokio::test(start_paused = true)]
async fn a_home_that_does_not_read_keeps_this_computer_from_closing_no_longer_than_that() {
    let takes_orders = Remote::new(MachineId::from_random([2; 16]), broadcast::channel(16).0);
    for remote in [None, Some(&takes_orders)] {
        let host = host();
        let (_home, mut here) = linked(256).await;
        let closes = async {
            settle().await;
            host.ask(name::START, start(1, "burst")).unwrap();
            settle().await;
            host.close().await;
            Instant::now()
        };
        let (end, since) = tokio::join!(talk(&mut here, Some(&host), remote), closes);
        assert_eq!((end, since.elapsed()), (End::HostClosed, LAST_NEWS_DEADLINE));
    }
}

#[tokio::test(start_paused = true)]
async fn whatever_an_agent_does_reaches_its_home() {
    let host = host();
    let (mut home, mut here) = linked(1 << 16).await;
    let asks = async {
        for (number, task) in [(1, "huge"), (2, "deep")] {
            home.ask(name::START, &start(number, task)).unwrap();
            // Told as it happens, and read again later.
            let mut told = None;
            while told.is_none() {
                if let Heard::Event { with, .. } = home.next().await.unwrap() {
                    let news: AgentNews = serde_json::from_value(Value::Object(with)).unwrap();
                    told = (news.entry.seq == 3).then_some(news.entry);
                }
            }
            let read = body(&ReadAgent { agent: id(number), after: 2, limit: 1 });
            let read = home.ask(name::READ, &read).unwrap();
            let page = loop {
                if let Heard::Answer { id, answer } = home.next().await.unwrap()
                    && id == read
                {
                    break answer.unwrap();
                }
            };
            let page: AgentPage = serde_json::from_value(Value::Object(page)).unwrap();
            assert_eq!(page.entries.first(), told.as_ref(), "{task}");
        }
        home.close().await;
    };
    assert_eq!(tokio::join!(talk(&mut here, Some(&host), None), asks).0, End::Closed);
}

#[tokio::test(start_paused = true)]
async fn what_the_home_asks_is_settled_before_it_is_told_more() {
    let host = host();
    host.ask(name::START, start(1, "work")).unwrap();
    let (mut home, mut here) = linked(1 << 16).await;
    let asks = async {
        settle().await;
        let asked: Vec<_> = (0..16).map(|_| home.ask(name::STOP, &one(1)).unwrap()).collect();
        tokio::select! {
            biased;
            heard = home.next() => panic!("{heard:?}"),
            // They have left by now.
            () = ready(()) => {}
        }
        for input in 0..50 {
            host.ask(name::TELL, tell(1, input, "x")).unwrap();
        }
        for asked in asked {
            let next = home.next().await.unwrap();
            assert!(matches!(next, Heard::Answer { id, .. } if id == asked), "{next:?}");
        }
        home.close().await;
    };
    assert_eq!(tokio::join!(talk(&mut here, Some(&host), None), asks).0, End::Closed);
}

#[tokio::test(start_paused = true)]
async fn an_order_leaves_at_once_and_what_comes_of_it_is_told() {
    let host = host();
    let (mut home, mut here) = linked(1 << 16).await;
    let (events, mut hears) = broadcast::channel(16);
    let machine = MachineId::from_random([2; 16]);
    let remote = Remote::new(machine.clone(), events);
    let orders = async {
        settle().await;
        let asked = Instant::now();
        remote.carry(name::START, start(1, "work")).await.unwrap();
        assert!(asked.elapsed() < Duration::from_millis(10), "{:?}", asked.elapsed());
        settle().await;
        for seq in 1..=2 {
            let MeshEvent { machine: of, what } = hears.recv().await.unwrap();
            let Happened::News(AgentNews { agent, entry }) = what else { panic!("{what:?}") };
            assert_eq!((of, agent, entry.seq), (machine.clone(), id(1), seq));
        }
    };
    tokio::select! {
        end = talk(&mut here, Some(&host), None) => panic!("{end}"),
        end = talk(&mut home, None, Some(&remote)) => panic!("{end}"),
        () = orders => {}
    }

    // Once the connection is over, the computer is away.
    here.close().await;
    assert_eq!(talk(&mut home, None, Some(&remote)).await, End::Closed);
    let asked = Instant::now();
    let away = Err(MeshError::Away(End::Closed.to_string()));
    assert_eq!(remote.carry(name::LIST, Body::new()).await, away);
    assert_eq!(asked.elapsed(), AWAY_DEADLINE);
}

#[tokio::test(start_paused = true)]
async fn each_computer_can_be_the_others_home() {
    let (ours, theirs) = (host(), host());
    let (mut near, mut far) = linked(1 << 16).await;
    let remote = || Remote::new(MachineId::from_random([2; 16]), broadcast::channel(16).0);
    let (them, us) = (remote(), remote());
    let orders = async {
        them.carry(name::START, start(1, "there")).await.unwrap();
        us.carry(name::START, start(2, "here")).await.unwrap();
    };
    tokio::select! {
        end = talk(&mut near, Some(&ours), Some(&them)) => panic!("{end}"),
        end = talk(&mut far, Some(&theirs), Some(&us)) => panic!("{end}"),
        () = orders => {}
    }
    let first = |host, number| page(host, number).entries.remove(0).event;
    for (host, number, words) in [(&theirs, 1, "there"), (&ours, 2, "here")] {
        let AgentEvent::Told { text, .. } = first(host, number) else { panic!("its task") };
        assert_eq!(text.get(), words);
    }
}
