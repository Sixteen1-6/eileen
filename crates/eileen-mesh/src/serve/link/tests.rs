mod faults;

use std::collections::BTreeMap;
use std::future::ready;
use std::pin::pin;

use eileen_contracts::mesh::{AgentEnd, AgentEvent, AgentPage, AgentState, ModeNow, ReadAgent};
use tokio::io::{DuplexStream, duplex};
use tokio::sync::broadcast;
use tokio::task::yield_now;
use tokio::time::{Instant, sleep};

use super::*;
use crate::agents::{Modes, SERVES};
use crate::backend::{Happened, MeshEvent};
use crate::conn::tests::slow;
use crate::conn::{Accepted, SILENT_AFTER, accept, dial};
use crate::host::MAX_NEWS;
use crate::host::tests::{BURST, body, ended, host, id, one, page, settle, start, tell};
use crate::link::Fresh;
use crate::mode::tests::{all, mode};
use crate::node::{About, MachineId, RunId};
use crate::roster::Roster;

const SECOND: Duration = Duration::from_secs(1);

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

/// Runs a connection until it ends.
async fn talk(
    conn: Conn<DuplexStream>,
    host: Option<&Host>,
    remote: Option<&Remote>,
) -> (End, Link<DuplexStream>) {
    let mut link = Link::new(conn, host, remote.cloned());
    let end = link.run().await;
    (end, link)
}

#[tokio::test(start_paused = true)]
async fn a_home_starts_an_agent_and_hears_what_it_does_until_it_leaves() {
    let host = host();
    let (mut home, here) = linked(1 << 16).await;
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
    let ((end, _), heard) = tokio::join!(talk(here, Some(&host), None), asks);
    assert_eq!(end, End::Closed);
    let page = page(&host, 1);
    assert_eq!(heard, page.entries, "the same entries, in order");
    assert_eq!(page.agent.state, AgentState::Working, "it works on after the home left");
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_is_no_home_gets_no_orders_done_and_hears_nothing() {
    let host = host();
    host.ask(name::START, start(1, "work")).unwrap();
    let (mut other, here) = linked(1 << 16).await;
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
    assert_eq!(tokio::join!(talk(here, None, None), asks).0.0, End::Closed);
    assert_eq!(page(&host, 1).agent.state, AgentState::Working);
}

#[tokio::test(start_paused = true)]
async fn a_home_that_falls_behind_is_cut_off_and_reads_the_rest() {
    let host = host();
    let (mut home, here) = linked(256).await;
    let talk = async { talk(here, Some(&host), None).await.0 };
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
    let (mut home, here) = linked(1 << 16).await;
    let asks = async {
        settle().await;
        host.ask(name::START, start(1, "burst")).unwrap();
        let mut entries = 0;
        while entries < BURST + 2 {
            entries += usize::from(matches!(home.next().await.unwrap(), Heard::Event { .. }));
        }
        home.close().await;
    };
    assert_eq!(tokio::join!(talk(here, Some(&host), None), asks).0.0, End::Closed);
}

#[tokio::test(start_paused = true)]
async fn a_home_hears_how_its_agents_ended_when_this_computer_closes() {
    let host = host();
    let (mut home, here) = linked(1 << 16).await;
    let serves = async {
        let (end, here) = talk(here, Some(&host), None).await;
        here.close().await;
        end
    };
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
    let (end, since, (heard_end, ends)) = tokio::join!(serves, closes, hears);
    assert_eq!((end, heard_end), (End::HostClosed, End::Closed));
    assert_eq!(since.elapsed(), Duration::ZERO, "it waits no longer than the home needs");
    let both = [1, 2].map(|number| (id(number), ended(AgentEnd::NodeClosed)));
    assert_eq!(ends, both);
    // One that comes later is let go at once.
    let (_home, here) = linked(1 << 16).await;
    assert_eq!(talk(here, Some(&host), None).await.0, End::HostClosed);
}

#[tokio::test(start_paused = true)]
async fn a_slow_home_still_hears_how_its_agents_ended_when_this_computer_closes() {
    let host = host();
    // What waits to be sent takes longer than a goodbye may.
    let (mut home, here) = linked_over(slow(60 * 1024)).await;
    let serves = async {
        let (end, here) = talk(here, Some(&host), None).await;
        here.close().await;
        end
    };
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
    let (end, (), (heard_end, last)) = tokio::join!(serves, closes, hears);
    assert_eq!((end, heard_end), (End::HostClosed, End::Closed), "a goodbye, not a cut");
    let last: AgentNews = serde_json::from_value(Value::Object(last)).unwrap();
    assert_eq!(last.entry.event, ended(AgentEnd::NodeClosed));
}

#[tokio::test(start_paused = true)]
async fn a_home_too_slow_for_the_last_of_it_is_cut_off_and_hears_nothing_twice() {
    let host = host();
    let (mut home, here) = linked_over(slow(20 * 1024)).await;
    let serves = async {
        let (end, here) = talk(here, Some(&host), None).await;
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
    let (end, (), (heard_end, numbers)) = tokio::join!(serves, closes, hears);
    assert_eq!((end, heard_end), (End::HostClosed, End::Cut));
    assert!((5..20).contains(&numbers.len()), "{}", numbers.len());
    assert!(numbers.iter().copied().eq(1..=numbers.len() as u64), "in order: {numbers:?}");
}

#[tokio::test(start_paused = true)]
async fn a_home_that_does_not_read_keeps_this_computer_from_closing_no_longer_than_that() {
    let takes_orders = Remote::new(MachineId::from_random([2; 16]), broadcast::channel(16).0);
    for remote in [None, Some(&takes_orders)] {
        let host = host();
        let (_home, here) = linked(256).await;
        let closes = async {
            settle().await;
            host.ask(name::START, start(1, "burst")).unwrap();
            settle().await;
            host.close().await;
            Instant::now()
        };
        let ((end, here), since) = tokio::join!(talk(here, Some(&host), remote), closes);
        assert_eq!((end, since.elapsed()), (End::HostClosed, Duration::ZERO));
        here.close().await;
        assert_eq!(since.elapsed(), LAST_NEWS_DEADLINE);
    }
}

#[tokio::test(start_paused = true)]
async fn a_home_that_turns_out_to_be_gone_is_not_waited_for_any_more() {
    let host = host();
    let (_home, here) = linked(256).await;
    let left = Duration::from_secs(2);
    let closes = async {
        // Nothing was heard of it for almost as long as it takes to give it up.
        sleep(SILENT_AFTER.saturating_sub(left)).await;
        host.ask(name::START, start(1, "burst")).unwrap();
        settle().await;
        host.close().await;
        Instant::now()
    };
    let ((end, here), since) = tokio::join!(talk(here, Some(&host), None), closes);
    assert_eq!((end, since.elapsed()), (End::HostClosed, Duration::ZERO));
    here.close().await;
    assert!(since.elapsed() <= left, "it was told goodbye: {:?}", since.elapsed());
}

#[tokio::test(start_paused = true)]
async fn whoever_is_left_while_this_computer_goes_on_is_told_nothing_more() {
    let host = host();
    let (mut home, here) = linked(1 << 16).await;
    let here = Link::new(here, Some(&host), None);
    host.ask(name::START, start(1, "work")).unwrap();
    settle().await;
    here.close().await;
    assert_eq!(home.next().await, Err(End::Closed));
}

#[tokio::test(start_paused = true)]
async fn a_run_that_is_dropped_and_begun_again_loses_nothing() {
    let host = host();
    let (mut home, here) = linked(256).await;
    let mut here = Link::new(here, Some(&host), None);
    let asks = async {
        home.ask(name::START, &start(1, "work")).unwrap();
        for input in 0..50 {
            home.ask(name::TELL, &tell(1, input, "more")).unwrap();
        }
        let (mut entries, mut answers) = (Vec::new(), 0);
        while answers < 51 || entries.len() < 102 {
            match home.next().await.unwrap() {
                Heard::Event { with, .. } => {
                    let news: AgentNews = serde_json::from_value(Value::Object(with)).unwrap();
                    entries.push(news.entry);
                }
                Heard::Answer { .. } => answers += 1,
                Heard::Greeted(_) | Heard::Ask { .. } | Heard::Expired(_) => {}
            }
        }
        entries
    };
    let mut asks = pin!(asks);
    let entries = loop {
        tokio::select! {
            biased;
            entries = &mut asks => break entries,
            end = here.run() => panic!("{end}"),
            // Its turn comes over and over, and each time the run is dropped.
            () = yield_now() => {}
        }
    };
    assert_eq!(entries, page(&host, 1).entries);
}

#[tokio::test(start_paused = true)]
async fn whatever_an_agent_does_reaches_its_home() {
    let host = host();
    let (mut home, here) = linked(1 << 16).await;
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
    assert_eq!(tokio::join!(talk(here, Some(&host), None), asks).0.0, End::Closed);
}

#[tokio::test(start_paused = true)]
async fn what_the_home_asks_is_settled_before_it_is_told_more() {
    let host = host();
    host.ask(name::START, start(1, "work")).unwrap();
    let (mut home, here) = linked(1 << 16).await;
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
    assert_eq!(tokio::join!(talk(here, Some(&host), None), asks).0.0, End::Closed);
}

#[tokio::test(start_paused = true)]
async fn an_order_leaves_at_once_and_what_comes_of_it_is_told() {
    let host = host();
    let (home, here) = linked(1 << 16).await;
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
        (end, _) = talk(here, Some(&host), None) => panic!("{end}"),
        (end, _) = talk(home, None, Some(&remote)) => panic!("{end}"),
        () = orders => {}
    }
}

#[tokio::test(start_paused = true)]
async fn each_computer_can_be_the_others_home() {
    let (ours, theirs) = (host(), host());
    let (near, far) = linked(1 << 16).await;
    let remote = || Remote::new(MachineId::from_random([2; 16]), broadcast::channel(16).0);
    let (them, us) = (remote(), remote());
    let orders = async {
        them.carry(name::START, start(1, "there")).await.unwrap();
        us.carry(name::START, start(2, "here")).await.unwrap();
    };
    tokio::select! {
        (end, _) = talk(near, Some(&ours), Some(&them)) => panic!("{end}"),
        (end, _) = talk(far, Some(&theirs), Some(&us)) => panic!("{end}"),
        () = orders => {}
    }
    let first = |host, number| page(host, number).entries.remove(0).event;
    for (host, number, words) in [(&theirs, 1, "there"), (&ours, 2, "here")] {
        let AgentEvent::Told { text, .. } = first(host, number) else { panic!("its task") };
        assert_eq!(text.get(), words);
    }
}

/// Entries wait for as long as home reads long pages, and home allows by the mode meanwhile.
#[tokio::test(start_paused = true)]
async fn that_a_mode_has_ended_is_told_ahead_of_entries_and_does_not_wait_with_them() {
    let host = host();
    assert!(host.modes(Modes::show));
    let (_home, here) = linked(1 << 16).await;
    let desk = here.peer().unwrap().machine.clone();
    let mut link = Link::new(here, Some(&host), None);
    let on = body(&ModeNow { bypass: vec![all(1, None), all(2, None)] });
    assert_eq!(host.ask_by(Some(&desk), name::MODE, on.clone()), Ok(on));
    host.ask_by(Some(&desk), name::START, start(1, "work")).unwrap();
    settle().await;
    for (number, quick) in [(1, true), (2, false)] {
        host.modes(|modes| modes.end(|on| on.id == mode(number)));
        let told = timeout(SECOND, event(link.orders.as_mut(), quick)).await.unwrap().unwrap();
        let ended = body(&ModeEnded { bypass: mode(number) });
        assert_eq!(told, (name::MODE_ENDED, ended), "quick: {quick}");
    }
    assert!(timeout(SECOND, event(link.orders.as_mut(), false)).await.is_err());
    let (name, _) = event(link.orders.as_mut(), true).await.unwrap();
    assert_eq!(name, name::ENTRY);
}
