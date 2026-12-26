mod modes;

use std::task::{Context, Poll};

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentPage, AgentState, AnswerAgent, InterruptAgent, MAX_TEXT_BYTES, OneAgent, PermitAgent,
    QuestionPart, ReadAgent, TellAgent, name,
};
use eileen_stdx::clock::ManualClock;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use super::*;
use crate::agents::{ENDED, MAX_OPEN_WANTS, NO_ROUTE};
use crate::conn::MAX_UNSENT;
use crate::node::RunId;
use crate::permit::tests::{permit, want};

/// Entries that are more than may wait unsent, and fewer than may wait for a connection.
pub(crate) const BURST: usize = MAX_UNSENT / MAX_TEXT_BYTES + 100;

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
            // Most look at it as they start.
            if start.task != "heedless" {
                let covered = session.covered();
                if covered != Covered::No {
                    session.report(hears(covered));
                }
            }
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
                "want and hang" => {
                    session.want(want(&[WantNeed::Yes])).unwrap();
                    std::future::pending::<()>().await;
                }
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
                task if task.starts_with("want") => wants(&mut session, task).await,
                "wonder" => {
                    let text = Untrusted::new("which?".into());
                    session.ask(vec![QuestionPart { text, choices: vec![] }]).unwrap();
                }
                _ => {}
            }
            listens(&mut session).await;
            assert_ne!(start.task, "spite", "a session that panics when it must end");
            // Not what is recorded: it was told to end.
            AgentEnd::Exited
        })
    }
}

/// Says what it is told, until it must end.
async fn listens(session: &mut Session) {
    while let Some(told) = session.next().await {
        match told {
            Told::Message(_, text) if text.starts_with("want") => wants(session, &text).await,
            Told::Message(_, text) => session.report(said(&text)),
            Told::Interrupt => session.report(AgentEvent::TurnEnded {
                failed: false,
                summary: Untrusted::new(String::new()),
            }),
            Told::Mode(covered) => session.report(hears(covered)),
            Told::Answer(..) | Told::Permit { .. } => {}
        }
    }
}

/// Wants what the task says, and says what came of it.
async fn wants(session: &mut Session, task: &str) {
    let need = if task.starts_with("want the mode") { WantNeed::Bypass } else { WantNeed::Yes };
    let covers = if task == "want to repeat" { WantCovers::SameCall } else { WantCovers::ThisCall };
    let number = match session.want(Want { covers, ..want(&[need]) }) {
        Ok(number) => number,
        Err(why) => return session.report(said(&why.to_string())),
    };
    if task == "want the mode while busy" {
        // Its program takes nothing for a while, so nobody listens here.
        sleep(Duration::from_secs(100)).await;
    }
    while let Some(told) = session.next().await {
        match told {
            Told::Permit { request, allowed, by, words } => {
                assert_eq!(request, number);
                return session.report(said(&format!("{allowed:?} by {by:?}: {words:?}")));
            }
            Told::Mode(covered) => session.report(hears(covered)),
            Told::Message(..) | Told::Answer(..) | Told::Interrupt => return,
        }
    }
}

/// What an agent hears of the bypass mode, as it says it.
pub(crate) fn hears(covered: Covered) -> AgentEvent {
    said(if covered == Covered::No { "it is over" } else { "everything is allowed" })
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

pub(crate) fn said(text: &str) -> AgentEvent {
    AgentEvent::Said { text: Untrusted::new(text.to_owned()) }
}

pub(crate) fn host() -> Host {
    Host::new(Box::new(Player), Arc::new(ManualClock::new(WallTime(5))))
}

pub(crate) fn id(number: u128) -> AgentId {
    AgentId::from_parts(1, number)
}

pub(crate) fn body(request: &impl Serialize) -> Body {
    serde_json::to_value(request).unwrap().as_object().unwrap().clone()
}

pub(crate) fn start(number: u128, task: &str) -> Body {
    body(&StartAgent {
        agent: id(number),
        route: Route::CLAUDE,
        label: "fixer".to_owned(),
        folder: "~/work".to_owned(),
        model: None,
        task: task.to_owned(),
    })
}

pub(crate) fn tell(number: u128, input: u128, text: &str) -> Body {
    let input = AgentInputId::from_parts(1, input);
    body(&TellAgent { agent: id(number), input, text: text.to_owned() })
}

pub(crate) fn interrupt(number: u128, input: u128) -> Body {
    let input = AgentInputId::from_parts(1, input);
    body(&InterruptAgent { agent: id(number), input })
}

pub(crate) fn one(number: u128) -> Body {
    body(&OneAgent { agent: id(number) })
}

pub(crate) fn page(host: &Host, number: u128) -> AgentPage {
    let read = body(&ReadAgent { agent: id(number), after: 0, limit: 256 });
    serde_json::from_value(Value::Object(host.ask(name::READ, read).unwrap())).unwrap()
}

pub(crate) fn events(host: &Host, number: u128) -> Vec<AgentEvent> {
    page(host, number).entries.into_iter().map(|entry| entry.event).collect()
}

/// Lets every task run as far as it can.
pub(crate) async fn settle() {
    sleep(Duration::from_millis(1)).await;
}

pub(crate) const fn ended(reason: AgentEnd) -> AgentEvent {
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

    host.ask(name::INTERRUPT, interrupt(1, 1)).unwrap();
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
    host.ask(name::INTERRUPT, interrupt(1, 1)).unwrap();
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
            host.changed().await;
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
    let session = Session { host: host.clone(), agent: id(1), told, covered: false };
    let settled = AgentEvent::Settled { question: before, answered: true };
    let told = AgentEvent::Told { input: None, text: Untrusted::new("x".to_owned()) };
    // Nobody would hear that it wants something, nor the session that somebody was faster.
    let wants = AgentEvent::Wants(want(&[WantNeed::Yes]));
    let desk = home(&host, &[can::PERMITS]);
    host.ask_by(Some(&desk), name::START, start(2, "want")).unwrap();
    settle().await;
    let request = page(&host, 2).agent.wants.unwrap();
    let (_, told_too) = channel::bounded("test", MAX_ORDERS);
    let wanting = Session { host: host.clone(), agent: id(2), told: told_too, covered: false };
    wanting.report(AgentEvent::Permitted { request, how: PermitEnd::Expired });
    assert_eq!(page(&host, 2).agent.wants, Some(request));
    for event in [ended(AgentEnd::Stopped), settled, told, wants] {
        session.report(event);
    }
    assert_eq!(page(&host, 1).agent.last, before);
    session.report(said("x"));
    assert_eq!(page(&host, 1).agent.last, before + 1);
}

/// The computer that starts agents, once it greeted and said that it `can` do this.
fn home(host: &Host, can: &[&str]) -> MachineId {
    let peer = peer(can);
    host.greeted(&peer);
    peer.machine
}

/// A home that serves these.
fn peer(can: &[&str]) -> Peer {
    let can = can.iter().map(|&name| (name.to_owned(), 1)).collect();
    let (run, release) = (RunId::from_random([1; 16]), "0.1.0".to_owned());
    Peer { machine: MachineId::parse("desk").unwrap(), run, release, version: 1, can }
}

#[tokio::test(start_paused = true)]
async fn an_agent_asks_for_a_permission_only_where_its_home_can_give_it() {
    let host = host();
    let nobody = CannotAsk::Nobody.to_string();
    let no_bypass = CannotAsk::NoBypass.to_string();
    let knows: [(&[&str], [Option<&str>; 2]); 3] = [
        (&[], [Some(&nobody); 2]),
        (&[can::PERMITS], [None, Some(&no_bypass)]),
        (&[can::PERMITS, can::BYPASS], [None; 2]),
    ];
    for (number, (can, hears)) in (0..).step_by(2).zip(knows) {
        for (number, (task, hears)) in (number..).zip(["want", "want the mode"].iter().zip(hears)) {
            let desk = home(&host, can);
            host.ask_by(Some(&desk), name::START, start(number, task)).unwrap();
            settle().await;
            let page = page(&host, number);
            assert_eq!(page.agent.wants.is_none(), hears.is_some(), "{can:?} {task}");
            if let Some(hears) = hears {
                assert_eq!(events(&host, number).last(), Some(&said(hears)), "{can:?} {task}");
            }
        }
    }
    // Of one that nobody is known to have started, nobody can be asked.
    host.ask(name::START, start(9, "want")).unwrap();
    settle().await;
    assert_eq!(events(&host, 9).last(), Some(&said(&nobody)));
}

#[tokio::test(start_paused = true)]
async fn a_session_hears_the_answer_to_what_it_wants() {
    let host = host();
    let desk = home(&host, &[can::PERMITS]);
    for (number, answer, allowed) in [
        (1, PermitAnswer::AllowOnce, Some(WantCovers::ThisCall)),
        (2, PermitAnswer::AllowSame, Some(WantCovers::SameCall)),
        (3, PermitAnswer::Deny, None),
    ] {
        host.ask_by(Some(&desk), name::START, start(number, "want to repeat")).unwrap();
        settle().await;
        let request = page(&host, number).agent.wants.unwrap();
        let words = Some("mind the lock".to_owned());
        let given = permit(&want(&[WantNeed::Yes]), answer, PermitBy::Person);
        let given = PermitAgent { agent: id(number), request, words, ..given };
        host.ask_by(Some(&desk), name::PERMIT, body(&given)).unwrap();
        settle().await;
        let heard = said(&format!("{allowed:?} by Person: Some(\"mind the lock\")"));
        assert_eq!(events(&host, number).last(), Some(&heard));
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_is_told_why_it_cannot_ask() {
    let host = host();
    let desk = home(&host, &[can::PERMITS]);
    host.ask_by(Some(&desk), name::START, start(1, "work")).unwrap();
    settle().await;
    let (_, told) = channel::bounded("test", MAX_ORDERS);
    let session = Session { host: host.clone(), agent: id(1), told, covered: false };
    let small = want(&[WantNeed::Yes]);
    let long = Want { needs: vec![WantNeed::Yes; 17], ..small.clone() };
    assert_eq!(session.want(long), Err(CannotAsk::TooLong));
    assert_eq!(session.want(want(&[])), Err(CannotAsk::Nobody), "nobody's yes would be enough");
    let first = session.want(small.clone()).unwrap();
    for _ in 1..MAX_OPEN_WANTS {
        session.want(small.clone()).unwrap();
    }
    assert_eq!(session.want(small.clone()), Err(CannotAsk::TooMany));
    assert!(session.give_up(first, PermitEnd::Expired));
    session.want(small.clone()).unwrap();
    host.ask(name::STOP, one(1)).unwrap();
    assert_eq!(session.want(small), Err(CannotAsk::Ended));
}

#[tokio::test(start_paused = true)]
async fn a_session_gives_up_only_what_nobody_has_answered() {
    let host = host();
    let desk = home(&host, &[can::PERMITS]);
    host.ask_by(Some(&desk), name::START, start(1, "work")).unwrap();
    settle().await;
    let (_, told) = channel::bounded("test", MAX_ORDERS);
    let session = Session { host: host.clone(), agent: id(1), told, covered: false };
    let call = want(&[WantNeed::Yes]);
    let ends = |host: &Host| {
        let events = events(host, 1).into_iter();
        events.filter(|event| matches!(event, AgentEvent::Permitted { .. })).collect::<Vec<_>>()
    };
    for how in [PermitEnd::Expired, PermitEnd::Withdrawn] {
        let request = session.want(call.clone()).unwrap();
        for not_its_own in [PermitEnd::Allowed, PermitEnd::Denied, PermitEnd::Other] {
            assert!(!session.give_up(request, not_its_own), "{not_its_own:?}");
        }
        assert_eq!(page(&host, 1).agent.wants, Some(request));
        assert!(session.give_up(request, how));
        assert!(!session.give_up(request, how), "once");
        assert_eq!(ends(&host).last(), Some(&AgentEvent::Permitted { request, how }));
    }

    // The person was faster, and that is what everybody hears.
    let before = ends(&host);
    let request = session.want(call.clone()).unwrap();
    let yes = permit(&call, PermitAnswer::AllowOnce, PermitBy::Person);
    let yes = body(&PermitAgent { agent: id(1), request, ..yes });
    host.ask_by(Some(&desk), name::PERMIT, yes).unwrap();
    assert!(!session.give_up(request, PermitEnd::Expired));
    let allowed = AgentEvent::Permitted { request, how: PermitEnd::Allowed };
    assert_eq!(ends(&host), [before, vec![allowed]].concat());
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
async fn a_host_that_closes_says_of_what_it_did_that_it_did_it() {
    let host = host();
    let desk = home(&host, &[can::PERMITS]);
    let blue = |question| AnswerAgent { agent: id(2), question, answers: vec!["blue".into()] };
    let yes = |request| {
        let yes = permit(&want(&[WantNeed::Yes]), PermitAnswer::AllowOnce, PermitBy::Person);
        body(&PermitAgent { agent: id(4), request, ..yes })
    };
    // The first takes its time to end.
    let did = [
        (name::START, start(1, "hang")),
        (name::START, start(2, "wonder")),
        (name::START, start(4, "want")),
        (name::TELL, tell(1, 1, "more")),
        (name::INTERRUPT, interrupt(1, 1)),
        (name::ANSWER, body(&blue(3))),
        (name::PERMIT, yes(3)),
        (name::STOP, one(2)),
    ];
    for (asked, with) in &did {
        host.ask_by(Some(&desk), asked, with.clone()).unwrap();
        settle().await;
    }
    let read = body(&ReadAgent { agent: id(1), after: 0, limit: 1 });
    let refused = [
        (name::START, start(3, "work")),
        (name::TELL, tell(1, 2, "more")),
        (name::INTERRUPT, interrupt(1, 2)),
        (name::ANSWER, body(&blue(4))),
        (name::PERMIT, yes(4)),
        (name::TELL, tell(3, 1, "more")),
        (name::LIST, Body::new()),
        (name::READ, read),
    ];
    let asks = async {
        settle().await;
        let ask = |asked, with| host.ask_by(Some(&desk), asked, with);
        for (asked, with) in did {
            ask(asked, with.clone()).unwrap_or_else(|no| panic!("{asked} {with:?}: {no}"));
        }
        for (asked, with) in refused {
            assert_eq!(ask(asked, with).unwrap_err().code, BUSY, "{asked}");
        }
    };
    tokio::join!(host.close(), asks);
}

#[tokio::test(start_paused = true)]
async fn a_host_closes_in_time_whatever_an_agent_does() {
    let host = host();
    // In the book, with nothing that would ever say it is gone.
    let offers = Player.offers();
    host.book().agents.ask(None, name::START, start(1, "work"), &offers, WallTime(5)).unwrap();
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
    host.ask(name::INTERRUPT, interrupt(1, 1)).unwrap();
    host.ask(name::STOP, one(1)).unwrap();
    settle().await;
    assert_eq!(events(&host, 1).last(), Some(&ended(AgentEnd::Stopped)));
}

/// Cannot say what it can start.
struct Faulty;

impl SessionStarter for Faulty {
    fn offers(&self) -> Vec<RouteOffer> {
        panic!("a starter that panics")
    }

    fn run(&self, start: StartAgent, session: Session) -> Running {
        Player.run(start, session)
    }
}

#[tokio::test(start_paused = true)]
async fn a_starter_that_panics_when_it_is_asked_what_can_start_offers_nothing() {
    let host = Host::new(Box::new(Faulty), Arc::new(ManualClock::new(WallTime(5))));
    let list = host.ask(name::LIST, Body::new()).unwrap();
    assert_eq!((&list["routes"], &list["agents"]), (&json!([]), &json!([])));
    let refusal = host.ask(name::START, start(1, "work")).unwrap_err();
    assert_eq!(refusal.code, NO_ROUTE);
}
