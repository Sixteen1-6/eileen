//! A computer and its home over connections that are slow, stand still for a while or are cut.

use std::pin::pin;
use std::sync::Arc;

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::mesh::{AgentEntry, MAX_ENTRIES};
use eileen_stdx::clock::ManualClock;
use eileen_stdx::ids::SeqIds;
use serde_json::json;

use super::*;
use crate::agents::MAX_AGENTS;
use crate::backend::{Carried, Carry, Machine, Pending, Reach};
use crate::host::tests::{interrupt, said};
use crate::remote::AWAY_DEADLINE;
use crate::tools::MeshTools;

const SECOND: Duration = Duration::from_secs(1);

type Ends = (Conn<DuplexStream>, Conn<DuplexStream>);

fn remote() -> Remote {
    Remote::new(MachineId::from_random([2; 16]), broadcast::channel(1).0)
}

/// Runs both ends of a connection until `until` is over. Then it is cut.
async fn during<T>(
    (home, here): Ends,
    (remote, host): (&Remote, &Host),
    until: impl Future<Output = T>,
) -> T {
    let done = tokio::select! {
        (end, _) = talk(home, None, Some(remote)) => panic!("{end}"),
        (end, _) = talk(here, Some(host), None) => panic!("{end}"),
        done = until => done,
    };
    remote.away("it was cut", AWAY_DEADLINE);
    done
}

/// "Stop that, do this instead", of agent 1.
async fn stop_and_do_this_instead(remote: &Remote) {
    let (stops, tells) = tokio::join!(
        remote.carry(name::INTERRUPT, interrupt(1, 1)),
        remote.carry(name::TELL, tell(1, 1, "do this instead")),
    );
    assert!(stops.is_ok() && tells.is_ok(), "{stops:?} {tells:?}");
    settle().await;
}

/// How many turns of agent 1 have ended, and what it does now.
fn turns(host: &Host) -> (usize, AgentState) {
    let page = page(host, 1);
    let ends = |entry: &&AgentEntry| matches!(entry.event, AgentEvent::TurnEnded { .. });
    (page.entries.iter().filter(ends).count(), page.agent.state)
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_made_again_after_a_pause_ends_nothing_that_was_given_after_it() {
    let (remote, host) = (remote(), host());
    host.ask(name::START, start(1, "work")).unwrap();
    let (home, here) = linked(1 << 16).await;
    let pauses = async {
        let mut talks = pin!(talk(here, Some(&host), None));
        tokio::select! {
            (end, _) = &mut talks => panic!("{end}"),
            () = sleep(SECOND) => {}
        }
        // Longer than an answer may take, and too short to be given up for.
        sleep(22 * SECOND).await;
        talks.await
    };
    let orders = async {
        sleep(2 * SECOND).await;
        let asked = Instant::now();
        stop_and_do_this_instead(&remote).await;
        assert!(asked.elapsed() > 20 * SECOND, "both were asked twice: {:?}", asked.elapsed());
    };
    tokio::select! {
        (end, _) = talk(home, None, Some(&remote)) => panic!("{end}"),
        (end, _) = pauses => panic!("{end}"),
        () = orders => {}
    }
    assert_eq!(turns(&host), (1, AgentState::Working), "it does what it was told instead");
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_made_again_after_a_cut_ends_nothing_that_was_given_after_it() {
    let (remote, host) = (remote(), host());
    host.ask(name::START, start(1, "work")).unwrap();
    settle().await;
    let both_done = async {
        // Its task, its start, the end of the turn, and the message.
        while page(&host, 1).agent.last < 4 {
            settle().await;
        }
        assert_eq!(turns(&host), (1, AgentState::Working));
    };
    let network = async {
        // It carries so little that both answers are still on their way.
        during(linked_over(slow(4096)).await, (&remote, &host), both_done).await;
        during(linked(1 << 16).await, (&remote, &host), pending::<End>()).await
    };
    tokio::select! {
        end = network => panic!("{end}"),
        () = stop_and_do_this_instead(&remote) => {}
    }
    assert_eq!(turns(&host), (1, AgentState::Working), "it does what it was told instead");
}

#[tokio::test(start_paused = true)]
async fn what_was_done_before_a_cut_is_not_told_as_refused_by_a_computer_that_closes() {
    let (remote, host) = (remote(), host());
    // The second takes its time to end.
    for (number, task) in [(1, "work"), (2, "hang")] {
        host.ask(name::START, start(number, task)).unwrap();
    }
    let done = async {
        // Its task, its start and the message.
        while page(&host, 1).agent.last < 3 {
            settle().await;
        }
    };
    let network = async {
        // It carries so little that the answer is still on its way.
        during(linked_over(slow(4096)).await, (&remote, &host), done).await;
        let ends = linked(1 << 16).await;
        tokio::join!(host.close(), during(ends, (&remote, &host), pending::<End>()))
    };
    tokio::select! {
        _ = network => unreachable!(),
        answer = remote.carry(name::TELL, tell(1, 1, "deploy it")) => drop(answer.unwrap()),
    }
}

#[tokio::test(start_paused = true)]
async fn what_an_agent_says_last_while_its_home_is_away_is_heard_though_others_start() {
    let (events, mut told) = broadcast::channel(1024);
    let (remote, host) = (Remote::new(MachineId::from_random([2; 16]), events), host());
    let begin = |number: usize, task| {
        let start = start(number as u128, task);
        let remote = &remote;
        async move {
            remote.carry(name::START, start).await.unwrap();
            settle().await;
        }
    };
    let all_places = async {
        begin(1, "work").await;
        for number in 2..=MAX_AGENTS {
            begin(number, "leave").await;
        }
    };
    during(linked(1 << 16).await, (&remote, &host), all_places).await;
    host.ask(name::TELL, tell(1, 1, "the result")).unwrap();
    settle().await;
    host.ask(name::STOP, one(1)).unwrap();
    settle().await;
    // For this one another has to go before the home could read anything.
    let next = begin(MAX_AGENTS + 1, "work");
    during(linked(1 << 16).await, (&remote, &host), next).await;
    let mut last = Vec::new();
    while let Ok(MeshEvent { what, .. }) = told.try_recv() {
        match what {
            Happened::News(news) if news.agent == id(1) => last.push(news.entry.event),
            Happened::News(_) | Happened::Up | Happened::Away => {}
            missing @ (Happened::Lost { .. } | Happened::Gone { .. }) => panic!("{missing:?}"),
        }
    }
    assert_eq!(last[3..], [said("the result"), ended(AgentEnd::Stopped)]);
}

/// `behind` agents write two megabytes each while the home is away, and `now` others once it is
/// back, over a connection that carries `rate` bytes a second. Agent 1 gets one order after the
/// other meanwhile. Gives how long the slowest answer took, once the home has heard everything.
async fn busy(rate: u32, behind: u128, now: u128) -> Duration {
    let (events, mut told) = broadcast::channel(1024);
    let (remote, host) = (Remote::new(MachineId::from_random([2; 16]), events), host());
    host.ask(name::START, start(1, "work")).unwrap();
    // Whatever starts after the first list is followed from its first entry.
    during(linked(1 << 16).await, (&remote, &host), settle()).await;
    let write = |agents: std::ops::Range<u128>| {
        for number in agents {
            host.ask(name::START, start(number, "two megabytes")).unwrap();
        }
    };
    write(2..2 + behind);
    settle().await;

    let mut slowest = Duration::ZERO;
    let orders = async {
        for number in 1..=u128::MAX {
            let asked = Instant::now();
            remote.carry(name::TELL, tell(1, number, "and this")).await.unwrap();
            slowest = slowest.max(asked.elapsed());
            sleep(SECOND).await;
        }
    };
    let hears = async {
        settle().await;
        write(100..100 + now);
        // Of each its task, its start and 128 texts.
        let mut left = (behind + now) * 130;
        while left > 0 {
            match told.recv().await.unwrap().what {
                Happened::News(news) => left -= u128::from(news.agent != id(1)),
                Happened::Up | Happened::Away => {}
                missing @ (Happened::Lost { .. } | Happened::Gone { .. }) => panic!("{missing:?}"),
            }
        }
    };
    let both = async {
        tokio::select! {
            () = orders => {}
            () = hears => {}
        }
    };
    during(linked_over(slow(rate)).await, (&remote, &host), both).await;
    slowest
}

#[tokio::test(start_paused = true)]
async fn a_slow_connection_brings_everything_and_answers_each_order_in_time() {
    // None is made twice: that happens after `ASK_DEADLINE`.
    for (rate, within) in [(20, 14), (40, 7)] {
        for (behind, now) in [(3, 0), (0, 3), (2, 2)] {
            let slowest = busy(rate * 1024, behind, now).await;
            assert!(
                slowest < within * SECOND,
                "{rate} KiB/s, {behind} behind and {now} now: {slowest:?}"
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_connection_too_slow_for_whole_pages_brings_everything_all_the_same() {
    // Two pages take 40 s, and an answer is late after 20 s.
    let slowest = busy(6 * 1024, 2, 0).await;
    assert!(slowest < 60 * SECOND, "{slowest:?}");
}

#[tokio::test(start_paused = true)]
async fn people_who_read_much_at_once_all_get_a_page_and_hold_up_no_order() {
    let (remote, host) = (remote(), host());
    host.ask(name::START, start(1, "work")).unwrap();
    for number in 2..=13 {
        host.ask(name::START, start(number, "two megabytes")).unwrap();
    }
    settle().await;
    let reads: Vec<_> = (2..=13)
        .map(|number| {
            let read = ReadAgent { agent: id(number), after: 0, limit: MAX_ENTRIES };
            let (remote, read) = (remote.clone(), body(&read));
            let page = async move { remote.carry(name::READ, read).await };
            eileen_rt::task::spawn("test.read", page)
        })
        .collect();
    let orders = async {
        for number in 1..=4 {
            let asked = Instant::now();
            remote.carry(name::TELL, tell(1, number, "and this")).await.unwrap();
            assert!(asked.elapsed() < 14 * SECOND, "order {number}: {:?}", asked.elapsed());
        }
        for (read, number) in reads.into_iter().zip(2..) {
            let page = read.await.unwrap().unwrap();
            let page: AgentPage = serde_json::from_value(Value::Object(page)).unwrap();
            assert_eq!(page.agent.id, id(number));
            assert!(!page.entries.is_empty(), "agent {number}");
        }
    };
    during(linked_over(slow(20 * 1024)).await, (&remote, &host), orders).await;
}

#[tokio::test(start_paused = true)]
async fn a_question_is_heard_in_time_while_the_home_reads_what_it_missed() {
    let (events, mut told) = broadcast::channel(1024);
    let (remote, host) = (Remote::new(MachineId::from_random([2; 16]), events), host());
    during(linked(1 << 16).await, (&remote, &host), settle()).await;
    for number in 1..=3 {
        host.ask(name::START, start(number, "two megabytes")).unwrap();
    }
    settle().await;
    let questions = async {
        for number in 4..=16 {
            sleep(20 * SECOND).await;
            let asked = Instant::now();
            host.ask(name::START, start(number, "wonder")).unwrap();
            while !matches!(
                told.recv().await.unwrap().what,
                Happened::News(AgentNews { agent, entry })
                    if agent == id(number) && matches!(entry.event, AgentEvent::Asked { .. })
            ) {}
            assert!(asked.elapsed() < 13 * SECOND, "agent {number}: {:?}", asked.elapsed());
        }
    };
    during(linked_over(slow(20 * 1024)).await, (&remote, &host), questions).await;
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_is_being_read_gives_its_own_orders_in_time() {
    // Each is the other's home. One wrote eight megabytes while the other was away.
    let (events, mut told) = broadcast::channel(1024);
    let (us, them) = (Remote::new(MachineId::from_random([1; 16]), events), remote());
    let (ours, theirs) = (host(), host());
    during(linked(1 << 16).await, (&us, &ours), settle()).await;
    for number in 1..=4 {
        ours.ask(name::START, start(number, "two megabytes")).unwrap();
    }
    settle().await;
    let orders = async {
        for number in 1..=8 {
            let asked = Instant::now();
            them.carry(name::START, start(number, "work")).await.unwrap();
            assert!(asked.elapsed() < 13 * SECOND, "order {number}: {:?}", asked.elapsed());
            sleep(10 * SECOND).await;
        }
    };
    let (far, near) = linked_over(slow(20 * 1024)).await;
    tokio::select! {
        (end, _) = talk(near, Some(&ours), Some(&them)) => panic!("{end}"),
        (end, _) = talk(far, Some(&theirs), Some(&us)) => panic!("{end}"),
        () = orders => {}
    }
    let read = std::iter::from_fn(|| told.try_recv().ok());
    let read = read.filter(|event| matches!(event.what, Happened::News(_))).count();
    assert!((100..4 * 130).contains(&read), "it was read all the while: {read}");
}

#[tokio::test(start_paused = true)]
async fn many_long_orders_over_a_slow_connection_are_each_made_once() {
    let (remote, host) = (remote(), host());
    let began = Instant::now();
    let orders: Vec<_> = (1..=16)
        .map(|number| {
            let (remote, start) = (remote.clone(), start(number, &"x".repeat(1 << 16)));
            let order = async move { remote.carry(name::START, start).await };
            eileen_rt::task::spawn("test.order", order)
        })
        .collect();
    let answers = async {
        for order in orders {
            order.await.unwrap().unwrap();
        }
    };
    during(linked_over(slow(20 * 1024)).await, (&remote, &host), answers).await;
    // One after the other takes them 51 s. Another copy of any would take three seconds more.
    assert!(began.elapsed() < 53 * SECOND, "{:?}", began.elapsed());
}

/// The way to one computer, and to no other.
struct Way(Remote);

impl Carry for Way {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        let reach = Reach::Up { since: WallTime(0), release: Untrusted::new(String::new()) };
        let id = Some(MachineId::from_random([2; 16]));
        Box::pin(async { Ok(vec![Machine { id, label: "Desk".to_owned(), reach }]) })
    }

    fn carry<'a>(&'a self, _: &'a MachineId, name: &'a str, with: Body) -> Pending<'a, Body> {
        Box::pin(self.0.carry(name, with))
    }

    fn events(&self) -> broadcast::Receiver<MeshEvent> {
        broadcast::channel(1).1
    }
}

#[tokio::test(start_paused = true)]
async fn over_a_slow_connection_a_recap_of_much_still_tells_the_last_words() {
    // Over the slowest one a whole page is late, and over the next it takes six seconds.
    for (rate, covers) in [(6, 1), (20, 20), (40, 50), (1024, 80)] {
        let (remote, host) = (remote(), host());
        host.ask(name::START, start(1, "two megabytes")).unwrap();
        host.ask(name::TELL, tell(1, 1, "the last words")).unwrap();
        settle().await;
        let last = page(&host, 1).agent.last;
        let clock = Arc::new(ManualClock::new(WallTime(0)));
        let way = Arc::new(Carried(Way(remote.clone())));
        let tools = MeshTools::new(way, clock, Arc::new(SeqIds::new(1)));
        let asks = async {
            let asked = Instant::now();
            let args = Untrusted::new(json!({"agent": id(1)}));
            let recap = tools.call("mesh_recap", &args).await;
            assert!(asked.elapsed() < 48 * SECOND, "{rate} KiB/s: {:?}", asked.elapsed());
            recap.output.unwrap_or_else(|| panic!("{rate} KiB/s: {:?}", recap.content))
        };
        let recap = during(linked_over(slow(rate * 1024)).await, (&remote, &host), asks).await;
        let recap = recap.into_inner();
        assert_eq!((&recap["said"], &recap["until"]), (&json!("the last words"), &json!(last)));
        let covered = last - recap["older"].as_u64().unwrap();
        assert!(covered >= covers, "{rate} KiB/s: {covered}");
    }
}
