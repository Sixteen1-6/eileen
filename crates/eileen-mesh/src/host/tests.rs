use std::collections::BTreeMap;
use std::task::{Context, Poll};

use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentPage, AgentState, AnswerAgent, MAX_TEXT_BYTES, OneAgent, QuestionPart, ReadAgent,
    TellAgent,
};
use eileen_stdx::clock::ManualClock;
use serde::Serialize;
use serde_json::json;
use tokio::io::{DuplexStream, duplex};
use tokio::time::{Instant, sleep};

use super::*;
use crate::agents::{ENDED, SERVES};
use crate::conn::tests::slow;
use crate::conn::{Accepted, MAX_UNSENT, accept, dial};
use crate::link::Fresh;
use crate::node::{About, MachineId, RunId};
use crate::roster::Roster;

/// Entries that are more than may wait unsent, and fewer than may wait for a connection.
const BURST: usize = MAX_UNSENT / MAX_TEXT_BYTES + 100;

/// Plays a session by its task's first word.
struct Player;

impl SessionStarter for Player {
    fn offers(&self) -> Vec<RouteOffer> {
        vec![RouteOffer { route: Route::CLAUDE, version: None }]
    }

    fn run(&self, start: StartAgent, mut session: Session) -> Running {
        match start.task.as_str() {
            "refuse" => panic!("a starter that panics"),
            "stopped as it is refused" => {
                stop_the_first(&session.host);
                panic!("a starter that panics");
            }
            "stopped as it is made" => stop_the_first(&session.host),
            "stopped once it left" => return Box::pin(Leaving(session.host)),
            _ => {}
        }
        Box::pin(async move {
            session.report(AgentEvent::Started { model: None, folder: None });
            match start.task.as_str() {
                "panic" => panic!("a session that panics"),
                "stopped as it leaves" => {
                    stop_the_first(&session.host);
                    return AgentEnd::Exited;
                }
                "told as it leaves" => {
                    let host = session.host.clone();
                    drop(session);
                    drop(host.ask(name::TELL, tell(1, 1, "more")).unwrap());
                    return AgentEnd::SignIn;
                }
                "leave" => return AgentEnd::SignIn,
                "hang" => std::future::pending().await,
                "flood" => {
                    for _ in 0..MAX_NEWS.get() * 2 {
                        session.report(said("x"));
                    }
                }
                many @ ("burst" | "two megabytes") => {
                    for _ in 0..if many == "burst" { BURST } else { 128 } {
                        session.report(said(&"x".repeat(MAX_TEXT_BYTES)));
                    }
                }
                "huge" => {
                    // Characters that take six bytes each on the way.
                    let text = Untrusted::new("\u{1}".repeat(MAX_TEXT_BYTES));
                    let choices = vec![text.clone(); 16];
                    _ = session.ask(vec![QuestionPart { text, choices }; 16]);
                }
                "deep" => {
                    // As deep as what a vendor's program prints can be read at all.
                    let input = (0..126).fold(json!("x"), |inner, _| json!([inner]));
                    session.report(AgentEvent::ToolUsed {
                        id: Untrusted::new("t1".to_owned()),
                        tool: Untrusted::new("Write".to_owned()),
                        input: Untrusted::new(input),
                    });
                }
                "ask" => {
                    let parts = vec![QuestionPart {
                        text: Untrusted::new("which?".into()),
                        choices: vec![],
                    }];
                    let question = session.ask(parts).unwrap();
                    let answered = session.next().await;
                    assert_eq!(answered, Some(Told::Answer(question, vec!["blue".into()])));
                    session.report(said("blue it is"));
                }
                "wonder" => {
                    let text = Untrusted::new("which?".into());
                    session.ask(vec![QuestionPart { text, choices: vec![] }]).unwrap();
                }
                _ => {}
            }
            while let Some(told) = session.next().await {
                match told {
                    Told::Message(_, text) => session.report(said(&text)),
                    Told::Interrupt => session.report(AgentEvent::TurnEnded {
                        failed: false,
                        summary: Untrusted::new(String::new()),
                    }),
                    Told::Answer(..) => {}
                }
            }
            assert_ne!(start.task, "spite", "a session that panics when it must end");
            // Not what is recorded: it was told to end.
            AgentEnd::Exited
        })
    }
}

/// A session that ends by itself, and is told to stop after that.
struct Leaving(Host);

impl Future for Leaving {
    type Output = AgentEnd;

    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<AgentEnd> {
        Poll::Ready(AgentEnd::Exited)
    }
}

impl Drop for Leaving {
    fn drop(&mut self) {
        stop_the_first(&self.0);
    }
}

/// Stops agent 1, as its home may at any moment.
fn stop_the_first(host: &Host) {
    drop(host.ask(name::STOP, one(1)).unwrap());
}

fn said(text: &str) -> AgentEvent {
    AgentEvent::Said { text: Untrusted::new(text.to_owned()) }
}

fn host() -> Host {
    Host::new(Box::new(Player), Arc::new(ManualClock::new(WallTime(5))))
}

fn id(number: u128) -> AgentId {
    AgentId::from_parts(1, number)
}

fn body(request: &impl Serialize) -> Body {
    serde_json::to_value(request).unwrap().as_object().unwrap().clone()
}

fn start(number: u128, task: &str) -> Body {
    body(&StartAgent {
        agent: id(number),
        route: Route::CLAUDE,
        label: "fixer".to_owned(),
        folder: "~/work".to_owned(),
        model: None,
        task: task.to_owned(),
    })
}

fn tell(number: u128, input: u128, text: &str) -> Body {
    let input = AgentInputId::from_parts(1, input);
    body(&TellAgent { agent: id(number), input, text: text.to_owned() })
}

fn one(number: u128) -> Body {
    body(&OneAgent { agent: id(number) })
}

fn page(host: &Host, number: u128) -> AgentPage {
    let read = body(&ReadAgent { agent: id(number), after: 0, limit: 256 });
    serde_json::from_value(Value::Object(host.ask(name::READ, read).unwrap())).unwrap()
}

fn events(host: &Host, number: u128) -> Vec<AgentEvent> {
    page(host, number).entries.into_iter().map(|entry| entry.event).collect()
}

/// Lets every task run as far as it can.
async fn settle() {
    sleep(Duration::from_millis(1)).await;
}

const fn ended(reason: AgentEnd) -> AgentEvent {
    AgentEvent::Ended { reason }
}

#[tokio::test(start_paused = true)]
async fn an_agent_starts_is_told_and_stops() {
    let host = host();
    host.ask(name::START, start(1, "work")).unwrap();
    // The same start again starts nothing, and a message before it is ready waits for it.
    host.ask(name::START, start(1, "work")).unwrap();
    host.ask(name::TELL, tell(1, 1, "more")).unwrap();
    settle().await;
    let page = page(&host, 1);
    assert_eq!(page.agent.state, AgentState::Working);
    assert_eq!(page.entries[0].at, WallTime(5), "the host's clock");
    assert_eq!(
        events(&host, 1)[2..],
        [AgentEvent::Started { model: None, folder: None }, said("more")]
    );

    host.ask(name::INTERRUPT, one(1)).unwrap();
    settle().await;
    assert!(matches!(events(&host, 1).last(), Some(AgentEvent::TurnEnded { .. })));
    // It ends at once, and each time for the reason it was given, not its own.
    for number in 1..=20 {
        host.ask(name::START, start(number, "work")).unwrap();
        settle().await;
        host.ask(name::STOP, one(number)).unwrap();
        settle().await;
        assert_eq!(events(&host, number).last(), Some(&ended(AgentEnd::Stopped)), "{number}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_reaches_the_session_under_the_number_it_was_given() {
    let host = host();
    host.ask(name::START, start(1, "ask")).unwrap();
    settle().await;
    let asked = page(&host, 1);
    assert_eq!(asked.agent.state, AgentState::Waiting);
    let answer =
        AnswerAgent { agent: id(1), question: asked.agent.last, answers: vec!["blue".to_owned()] };
    host.ask(name::ANSWER, body(&answer)).unwrap();
    settle().await;
    assert_eq!(events(&host, 1).last(), Some(&said("blue it is")));
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_tells_that_its_question_is_withdrawn() {
    let host = host();
    let mut news = host.news();
    host.ask(name::START, start(1, "wonder")).unwrap();
    settle().await;
    let question = page(&host, 1).agent.question.unwrap();
    host.ask(name::INTERRUPT, one(1)).unwrap();
    settle().await;
    let page = page(&host, 1);
    let mut told = Vec::new();
    while told.len() < page.entries.len() {
        told.push(news.try_recv().unwrap().entry);
    }
    assert_eq!(told, page.entries, "each is told, in order");
    let withdrawn = AgentEvent::Settled { question, answered: false };
    assert!(told.iter().any(|entry| entry.event == withdrawn), "{told:?}");
    assert_eq!(page.agent.state, AgentState::Idle);
}

#[tokio::test(start_paused = true)]
async fn every_agent_ends_once_however_its_session_does() {
    let host = host();
    let ends = [
        ("leave", AgentEnd::SignIn),
        ("panic", AgentEnd::Exited),
        ("refuse", AgentEnd::Exited),
        ("hang", AgentEnd::Stopped),
        ("spite", AgentEnd::Stopped),
    ];
    for (number, (task, reason)) in (1..).zip(ends) {
        host.ask(name::START, start(number, task)).unwrap();
        settle().await;
        if task == "spite" {
            host.ask(name::STOP, one(number)).unwrap();
            settle().await;
        }
        if task == "hang" {
            let asked = Instant::now();
            host.ask(name::STOP, one(number)).unwrap();
            host.ask(name::STOP, one(number)).unwrap();
            host.0.ended.notified().await;
            assert_eq!(asked.elapsed(), STOP_DEADLINE);
        }
        let events = events(&host, number);
        let ends = events.iter().filter(|event| matches!(event, AgentEvent::Ended { .. }));
        assert_eq!((ends.count(), events.last()), (1, Some(&ended(reason))), "{task}");
    }
    assert!(host.book().live.is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_is_stopped_begins_nothing_more() {
    let host = host();
    host.ask(name::START, start(1, "work")).unwrap();
    settle().await;
    host.ask(name::TELL, tell(1, 1, "one more thing")).unwrap();
    host.ask(name::STOP, one(1)).unwrap();
    settle().await;
    let events = events(&host, 1);
    assert_eq!(events.last(), Some(&ended(AgentEnd::Stopped)));
    assert!(!events.contains(&said("one more thing")), "{events:?}");
}

#[tokio::test(start_paused = true)]
async fn a_session_that_takes_no_orders_is_ended() {
    let host = host();
    host.ask(name::START, start(1, "hang")).unwrap();
    settle().await;
    for input in 0..=MAX_ORDERS.get() {
        host.ask(name::TELL, tell(1, input as u128, "still there?")).unwrap();
    }
    let refused = host.ask(name::TELL, tell(1, 1000, "still there?")).unwrap_err();
    assert_eq!(refused.code, ENDED, "it is being ended");
    sleep(STOP_DEADLINE * 2).await;
    assert_eq!(events(&host, 1).last(), Some(&ended(AgentEnd::Exited)));
}

#[tokio::test(start_paused = true)]
async fn an_agent_stopped_before_it_began_is_never_started() {
    let host = host();
    // Its starter would panic, which would be another end.
    host.ask(name::START, start(1, "refuse")).unwrap();
    host.ask(name::STOP, one(1)).unwrap();
    settle().await;
    let task = |text: &str| {
        let text = Untrusted::new(text.to_owned());
        AgentEvent::Told { input: None, text }
    };
    assert_eq!(events(&host, 1), [task("refuse"), ended(AgentEnd::Stopped)]);

    // Its session is there by then, and still never begins.
    let host = self::host();
    let made = "stopped as it is made";
    host.ask(name::START, start(1, made)).unwrap();
    settle().await;
    assert_eq!(events(&host, 1), [task(made), ended(AgentEnd::Stopped)]);
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_was_stopped_ended_for_that_reason_however_late_it_was_stopped() {
    for task in ["stopped as it is refused", "stopped as it leaves", "stopped once it left"] {
        let host = host();
        host.ask(name::START, start(1, task)).unwrap();
        settle().await;
        assert_eq!(events(&host, 1).last(), Some(&ended(AgentEnd::Stopped)), "{task}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_is_told_something_as_it_leaves_still_says_why_it_left() {
    let host = host();
    host.ask(name::START, start(1, "told as it leaves")).unwrap();
    settle().await;
    assert_eq!(events(&host, 1).last(), Some(&ended(AgentEnd::SignIn)));
}

#[tokio::test(start_paused = true)]
async fn a_session_cannot_record_what_is_the_hosts_to_say() {
    let host = host();
    host.ask(name::START, start(1, "ask")).unwrap();
    settle().await;
    let before = page(&host, 1).agent.last;
    let (_, told) = channel::bounded("test", MAX_ORDERS);
    let session = Session { host: host.clone(), agent: id(1), told };
    let settled = AgentEvent::Settled { question: before, answered: true };
    let told = AgentEvent::Told { input: None, text: Untrusted::new("x".to_owned()) };
    for event in [ended(AgentEnd::Stopped), settled, told] {
        session.report(event);
    }
    assert_eq!(page(&host, 1).agent.last, before);
    session.report(said("x"));
    assert_eq!(page(&host, 1).agent.last, before + 1);
}

#[tokio::test(start_paused = true)]
async fn a_host_that_closes_ends_its_agents_and_starts_no_more() {
    let host = host();
    host.close().await;
    let host = self::host();
    for (number, task) in [(1, "work"), (2, "hang")] {
        host.ask(name::START, start(number, task)).unwrap();
    }
    settle().await;
    let closing = Instant::now();
    host.close().await;
    assert_eq!(closing.elapsed(), STOP_DEADLINE);
    assert_eq!(host.ask(name::START, start(3, "work")).unwrap_err().code, BUSY);
    host.book().closed = false;
    for number in [1, 2] {
        assert_eq!(events(&host, number).last(), Some(&ended(AgentEnd::NodeClosed)), "{number}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_host_closes_in_time_whatever_an_agent_does() {
    let host = host();
    // In the book, with nothing that would ever say it is gone.
    let offers = Player.offers();
    host.book().agents.ask(name::START, start(1, "work"), &offers, WallTime(5)).unwrap();
    let closing = Instant::now();
    host.close().await;
    assert!(closing.elapsed() < STOP_DEADLINE * 2, "{:?}", closing.elapsed());
    host.book().closed = false;
    assert_eq!(events(&host, 1).last(), Some(&ended(AgentEnd::NodeClosed)));
}

/// Knows once what it can start, and panics when it is asked again.
#[derive(Default)]
struct Forgetful(std::sync::atomic::AtomicBool);

impl SessionStarter for Forgetful {
    fn offers(&self) -> Vec<RouteOffer> {
        assert!(!self.0.swap(true, std::sync::atomic::Ordering::Relaxed), "asked again");
        Player.offers()
    }

    fn run(&self, start: StartAgent, session: Session) -> Running {
        Player.run(start, session)
    }
}

#[tokio::test(start_paused = true)]
async fn what_can_start_is_looked_up_only_to_list_or_to_start() {
    let clock = Arc::new(ManualClock::new(WallTime(5)));
    let host = Host::new(Box::new(Forgetful::default()), clock);
    host.ask(name::START, start(1, "work")).unwrap();
    settle().await;
    host.ask(name::TELL, tell(1, 1, "more")).unwrap();
    host.ask(name::INTERRUPT, one(1)).unwrap();
    host.ask(name::STOP, one(1)).unwrap();
    settle().await;
    assert_eq!(events(&host, 1).last(), Some(&ended(AgentEnd::Stopped)));
}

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
    let (end, heard) = tokio::join!(host.talk(&mut here, true), asks);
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
    assert_eq!(tokio::join!(host.talk(&mut here, false), asks).0, End::Closed);
    assert_eq!(host.book().agents.running(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_home_that_falls_behind_is_cut_off_and_reads_the_rest() {
    let host = host();
    let (mut home, mut here) = linked(256).await;
    let talk = async {
        let end = host.talk(&mut here, true).await;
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
    assert_eq!(tokio::join!(host.talk(&mut here, true), asks).0, End::Closed);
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
    let talks = host.talk(&mut here, true);
    let (end, since, (heard_end, ends)) = tokio::join!(talks, closes, hears);
    assert_eq!((end, heard_end), (End::HostClosed, End::Closed));
    assert_eq!(since.elapsed(), Duration::ZERO, "it waits no longer than the home needs");
    let both = [1, 2].map(|number| (id(number), ended(AgentEnd::NodeClosed)));
    assert_eq!(ends, both);
    // One that comes later is let go at once, and so is one that gives no orders.
    for home in [true, false] {
        let (_other, mut here) = linked(1 << 16).await;
        assert_eq!(host.talk(&mut here, home).await, End::HostClosed, "{home}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_slow_home_still_hears_how_its_agents_ended_when_this_computer_closes() {
    let host = host();
    let (mut home, mut here) = linked_over(slow(2 * 1024 * 1024)).await;
    let closes = async {
        settle().await;
        host.ask(name::START, start(1, "burst")).unwrap();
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
    let (end, (), (heard_end, last)) = tokio::join!(host.talk(&mut here, true), closes, hears);
    assert_eq!((end, heard_end), (End::HostClosed, End::Closed), "a goodbye, not a cut");
    let last: AgentNews = serde_json::from_value(Value::Object(last)).unwrap();
    assert_eq!(last.entry.event, ended(AgentEnd::NodeClosed));
}

#[tokio::test(start_paused = true)]
async fn a_home_too_slow_for_the_last_of_it_is_cut_off_and_hears_nothing_twice() {
    let host = host();
    let (mut home, mut here) = linked_over(slow(100 * 1024)).await;
    let talks = async {
        let end = host.talk(&mut here, true).await;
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
    assert!((20..100).contains(&numbers.len()), "{}", numbers.len());
    assert!(numbers.iter().copied().eq(1..=numbers.len() as u64), "in order: {numbers:?}");
}

#[tokio::test(start_paused = true)]
async fn a_home_that_does_not_read_keeps_this_computer_from_closing_no_longer_than_that() {
    let host = host();
    let (_home, mut here) = linked(256).await;
    let closes = async {
        settle().await;
        host.ask(name::START, start(1, "burst")).unwrap();
        settle().await;
        host.close().await;
        Instant::now()
    };
    let (end, since) = tokio::join!(host.talk(&mut here, true), closes);
    assert_eq!((end, since.elapsed()), (End::HostClosed, LAST_NEWS_DEADLINE));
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
    assert_eq!(tokio::join!(host.talk(&mut here, true), asks).0, End::Closed);
}
