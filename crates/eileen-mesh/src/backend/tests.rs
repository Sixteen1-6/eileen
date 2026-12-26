use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};

use eileen_contracts::ids::{AgentInputId, Untrusted};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{AgentEvent, MAX_TEXT_BYTES};
use eileen_rt::{channel, task};
use tokio::sync::broadcast::Sender;
use tokio::time::{Instant, sleep};

use super::*;

/// What a look at the agent gives.
type Look = fn(Duration) -> Option<Result<AgentState, MeshError>>;

/// A computer whose one agent is what the clock says it is.
struct Fake {
    since: Instant,
    look: Look,
    /// How long its answers take.
    takes: Duration,
    looks: AtomicUsize,
    events: Sender<MeshEvent>,
}

impl Carry for Fake {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn carry<'a>(&'a self, _: &'a MachineId, _: &'a str, _: Body) -> Pending<'a, Body> {
        Box::pin(async {
            self.looks.fetch_add(1, Ordering::Relaxed);
            let Some(state) = (self.look)(self.since.elapsed()) else {
                return std::future::pending().await;
            };
            sleep(self.takes).await;
            let page = AgentPage { agent: agent(state?), first_kept: 1, entries: Vec::new() };
            Ok(serde_json::to_value(page).unwrap().as_object().unwrap().clone())
        })
    }

    fn events(&self) -> broadcast::Receiver<MeshEvent> {
        self.events.subscribe()
    }
}

const fn id(number: u128) -> AgentId {
    AgentId::from_parts(1, number)
}

fn agent(state: AgentState) -> Agent {
    Agent {
        id: id(1),
        route: Route::CLAUDE,
        label: Untrusted::new(String::new()),
        folder: Untrusted::new(String::new()),
        state,
        since: None,
        question: None,
        wants: None,
        home: None,
        last: 0,
    }
}

fn here() -> MachineId {
    MachineId::from_random([1; 16])
}

fn fake(look: Look) -> Carried<Fake> {
    let (events, _) = channel::broadcast(const { NonZeroUsize::new(4).unwrap() });
    let (since, takes) = (Instant::now(), Duration::ZERO);
    Carried(Fake { since, look, takes, looks: AtomicUsize::new(0), events })
}

fn news(number: u128, event: AgentEvent) -> Happened {
    let entry = AgentEntry { seq: 1, at: WallTime(0), event };
    Happened::News(AgentNews { agent: id(number), entry })
}

fn turn_ended() -> AgentEvent {
    AgentEvent::TurnEnded { failed: false, summary: Untrusted::new(String::new()) }
}

/// Waits a minute at most while `told` is told, each at its second, and gives what came of it, how
/// long it took and how often the agent was looked at.
async fn waited(
    look: Look,
    told: Vec<(u64, MachineId, Happened)>,
) -> (Result<AgentState, MeshError>, Duration, usize) {
    let backend = fake(look);
    let (events, began) = (backend.0.events.clone(), Instant::now());
    task::spawn("test.tell", async move {
        for (second, machine, what) in told {
            sleep(Duration::from_secs(second).saturating_sub(began.elapsed())).await;
            let _unheard = events.send(MeshEvent { machine, what });
        }
    });
    let (machine, within) = (here(), Duration::from_secs(60));
    let agent = backend.wait(&machine, id(1), within).await;
    let looks = backend.0.looks.load(Ordering::Relaxed);
    (agent.map(|agent| agent.state), began.elapsed(), looks)
}

/// Idle from the third second on.
const IDLE_AT_THREE: Look = |elapsed| {
    let idle = elapsed >= Duration::from_secs(3);
    Some(Ok(if idle { AgentState::Idle } else { AgentState::Working }))
};

#[tokio::test(start_paused = true)]
async fn a_wait_ends_as_soon_as_the_end_of_the_turn_is_told() {
    let there = MachineId::from_random([2; 16]);
    let said = AgentEvent::Said { text: Untrusted::new("x".to_owned()) };
    let told = vec![
        (1, here(), news(1, said)),
        (1, here(), news(2, turn_ended())),
        (2, there, news(1, turn_ended())),
        (3, here(), news(1, turn_ended())),
    ];
    let (state, took, looks) = waited(IDLE_AT_THREE, told).await;
    assert_eq!((state, took), (Ok(AgentState::Idle), Duration::from_secs(3)));
    assert_eq!(looks, 2, "what others do, and what it says, is no reason to look");
}

#[tokio::test(start_paused = true)]
async fn a_wait_ends_though_the_end_of_the_turn_was_never_told() {
    let (state, took, looks) = waited(IDLE_AT_THREE, Vec::new()).await;
    assert_eq!((state, took, looks), (Ok(AgentState::Idle), Duration::from_secs(10), 2));
    // Its computer no longer had what it did, so the end may have been among that.
    let lost = |number| Happened::Lost { agent: id(number), until: 9 };
    let gone = |number| Happened::Gone { agent: id(number) };
    for told in [[lost(2), lost(1)], [gone(2), gone(1)]] {
        let told = told.into_iter().zip(3..).map(|(what, second)| (second, here(), what));
        let (state, took, looks) = waited(IDLE_AT_THREE, told.collect()).await;
        assert_eq!((state, took, looks), (Ok(AgentState::Idle), Duration::from_secs(4), 2));
    }
    // One that missed some events looks at once, for the same reason.
    let burst = (0..9).map(|_| (4, here(), Happened::Away)).collect();
    let (state, took, _) = waited(IDLE_AT_THREE, burst).await;
    assert_eq!((state, took), (Ok(AgentState::Idle), Duration::from_secs(4)));
}

#[tokio::test(start_paused = true)]
async fn a_wait_outlasts_a_computer_that_is_away_for_a_while() {
    let away = |elapsed: Duration| {
        let back = elapsed >= Duration::from_secs(25);
        Some(if back { Ok(AgentState::Idle) } else { Err(MeshError::Away("asleep".to_owned())) })
    };
    let (state, took, _) = waited(away, vec![(25, here(), Happened::Up)]).await;
    assert_eq!((state, took), (Ok(AgentState::Idle), Duration::from_secs(25)));

    let gone = |_| Some(Err(MeshError::Away("asleep".to_owned())));
    let (state, took, _) = waited(gone, Vec::new()).await;
    let asleep = MeshError::Away("asleep".to_owned());
    assert_eq!((state, took), (Err(asleep), Duration::from_secs(60)), "it says why at the end");
}

/// Works until this second, and then its computer says nothing more.
fn silent_from(second: u64, elapsed: Duration) -> Option<Result<AgentState, MeshError>> {
    (elapsed < Duration::from_secs(second)).then_some(Ok(AgentState::Working))
}

#[tokio::test(start_paused = true)]
async fn a_wait_says_that_a_computer_fell_silent_and_not_what_it_said_before() {
    let silent = |_| None;
    let (state, took, looks) = waited(silent, Vec::new()).await;
    assert_eq!((state, took, looks), (Err(MeshError::NoAnswer), Duration::from_secs(60), 1));
    let (state, took, looks) = waited(|elapsed| silent_from(5, elapsed), Vec::new()).await;
    assert_eq!((state, took, looks), (Err(MeshError::NoAnswer), Duration::from_secs(60), 2));
    // One that was asked only just now may well be there still.
    let told = vec![(56, here(), news(1, turn_ended()))];
    let (state, took, _) = waited(|elapsed| silent_from(56, elapsed), told).await;
    assert_eq!((state, took), (Ok(AgentState::Working), Duration::from_secs(60)), "as last seen");
}

const WORKS: Look = |_| Some(Ok(AgentState::Working));

#[tokio::test(start_paused = true)]
async fn a_wait_ends_with_its_time_and_after_a_day_at_the_latest() {
    let day = Duration::from_hours(24);
    let second = Duration::from_secs(1);
    // Between two looks, and past what a clock can count.
    for (within, takes) in [(second * 13, second * 13), (day * 2, day), (Duration::MAX, day)] {
        let (backend, machine) = (fake(WORKS), here());
        let agent = backend.wait(&machine, id(1), within).await.unwrap();
        assert_eq!((agent.state, backend.0.since.elapsed()), (AgentState::Working, takes));
    }
}

#[tokio::test(start_paused = true)]
async fn a_wait_looks_once_however_short_it_is() {
    let looks = async |takes| {
        let (mut backend, machine) = (fake(WORKS), here());
        backend.0.takes = Duration::from_secs(takes);
        let agent = backend.wait(&machine, id(1), Duration::ZERO).await;
        (agent.map(|agent| agent.state), backend.0.since.elapsed().as_secs())
    };
    assert_eq!(looks(4).await, (Ok(AgentState::Working), 4));
    assert_eq!(looks(6).await, (Err(MeshError::NoAnswer), 5), "but not for ever");
}

#[tokio::test(start_paused = true)]
async fn what_happens_during_the_first_look_is_not_missed() {
    let (mut backend, machine) = (fake(IDLE_AT_THREE), here());
    backend.0.takes = Duration::from_secs(4);
    let events = backend.0.events.clone();
    let ends = async {
        sleep(Duration::from_secs(3)).await;
        events.send(MeshEvent { machine: here(), what: news(1, turn_ended()) }).unwrap();
    };
    let (agent, ()) = tokio::join!(backend.wait(&machine, id(1), Duration::from_secs(60)), ends);
    let took = backend.0.since.elapsed();
    assert_eq!((agent.unwrap().state, took), (AgentState::Idle, Duration::from_secs(8)));
}

#[test]
fn an_agent_needs_somebody_unless_it_works_or_only_the_person_can_help_it() {
    let needs = |state, question| needs_somebody(&Agent { question, ..agent(state) });
    assert!(needs(AgentState::Idle, None) && needs(AgentState::Ended, None));
    assert!(!needs(AgentState::Starting, None) && !needs(AgentState::Working, None));
    assert!(needs(AgentState::Waiting, Some(4)), "it asks something");
    assert!(!needs(AgentState::Waiting, None), "a permission, which is the person's to give");
}

/// A computer that tells nothing: the one receiver it gives is closed.
struct Closed(Carried<Fake>, std::sync::Mutex<Option<broadcast::Receiver<MeshEvent>>>);

impl Carry for Closed {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        self.0.0.machines()
    }

    fn carry<'a>(&'a self, machine: &'a MachineId, name: &'a str, with: Body) -> Pending<'a, Body> {
        self.0.0.carry(machine, name, with)
    }

    fn events(&self) -> broadcast::Receiver<MeshEvent> {
        self.1.lock().unwrap().take().unwrap()
    }
}

#[tokio::test(start_paused = true)]
async fn a_wait_goes_on_when_nothing_is_told_any_more() {
    let mut backend = fake(IDLE_AT_THREE);
    let (closed, _) = channel::broadcast(const { NonZeroUsize::new(1).unwrap() });
    let receiver = closed.subscribe();
    drop(closed);
    backend.0.since = Instant::now();
    let backend = Carried(Closed(backend, std::sync::Mutex::new(Some(receiver))));
    let (machine, began) = (here(), Instant::now());
    let agent = backend.wait(&machine, id(1), Duration::from_secs(60)).await.unwrap();
    assert_eq!((agent.state, began.elapsed()), (AgentState::Idle, Duration::from_secs(10)));
    assert_eq!(backend.0.0.0.looks.load(Ordering::Relaxed), 2, "it does not spin");
}

/// A computer that answers with these pages, in this order.
struct Pages(std::sync::Mutex<Vec<AgentPage>>);

impl Carry for Pages {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn carry<'a>(&'a self, _: &'a MachineId, _: &'a str, _: Body) -> Pending<'a, Body> {
        let page = self.0.lock().unwrap().remove(0);
        Box::pin(
            async move { Ok(serde_json::to_value(page).unwrap().as_object().unwrap().clone()) },
        )
    }

    fn events(&self) -> broadcast::Receiver<MeshEvent> {
        channel::broadcast(NonZeroUsize::MIN).1
    }
}

/// The backend of a computer that answers with these pages.
fn pages(pages: Vec<AgentPage>) -> Carried<Pages> {
    Carried(Pages(std::sync::Mutex::new(pages)))
}

#[tokio::test(start_paused = true)]
async fn a_permission_ends_a_wait_only_when_it_is_news() {
    // Each look finds another one open, or none.
    let looks = [(3, 4), (4, 9), (0, 9), (5, 9)];
    let page = |(wants, last): (u64, u64)| {
        let wants = Some(wants).filter(|wants| *wants > 0);
        let agent = Agent { wants, last, ..agent(AgentState::Waiting) };
        AgentPage { agent, first_kept: 1, entries: Vec::new() }
    };
    let backend = pages(looks.map(page).to_vec());
    let (machine, within) = (here(), Duration::from_secs(60));
    let told = needs_or_wants(&backend, &machine, id(1), 4, within).await.unwrap();
    assert_eq!(told.wants, Some(5), "all by entry 4 was told before");

    // To everybody else it is nothing that ends a wait, and what does still ends this one.
    let backend = pages(vec![page((5, 9)); 6]);
    let waited = backend.wait(&machine, id(1), within).await.unwrap();
    assert_eq!((waited.wants, backend.0.0.lock().unwrap().len()), (Some(5), 0));
    let idle = AgentPage { agent: agent(AgentState::Idle), ..page((0, 9)) };
    let backend = pages(vec![idle]);
    let rests = needs_or_wants(&backend, &machine, id(1), 9, within).await.unwrap();
    assert_eq!(rests.state, AgentState::Idle);
}

/// A page of an agent that asks question `open`, with what its entries say.
fn page(open: Option<u64>, entries: Vec<(u64, AgentEvent)>) -> AgentPage {
    let state = if open.is_some() { AgentState::Waiting } else { AgentState::Working };
    let entry = |(seq, event)| AgentEntry { seq, at: WallTime(7), event };
    AgentPage {
        agent: Agent { question: open, ..agent(state) },
        first_kept: 1,
        entries: entries.into_iter().map(entry).collect(),
    }
}

fn asks(why: &str) -> AgentEvent {
    let text = Untrusted::new(why.to_owned());
    AgentEvent::Asked { parts: vec![QuestionPart { text, choices: Vec::new() }] }
}

#[tokio::test]
async fn a_question_somebody_else_answered_meanwhile_is_open_no_more() {
    let looks = |then| vec![page(Some(5), Vec::new()), page(then, vec![(5, asks("Why?"))])];
    let question = async |pages: Vec<AgentPage>| {
        let question = self::pages(pages).question(&here(), id(1)).await?;
        Ok(question.map(|question| (question.number, question.asked, question.parts.len())))
    };
    assert_eq!(question(looks(Some(5))).await, Ok(Some((5, WallTime(7), 1))));
    assert_eq!(question(looks(None)).await, Ok(None));
    let mut then = looks(Some(8));
    then.push(page(Some(8), vec![(8, asks("And when?"))]));
    assert_eq!(question(then).await, Ok(Some((8, WallTime(7), 1))), "another one is open");

    // One this release cannot read is not the same as none.
    for unread in [vec![], vec![(5, AgentEvent::Other)]] {
        let pages = vec![page(Some(5), Vec::new()), page(Some(5), unread)];
        assert_eq!(question(pages).await, Err(MeshError::Unreadable));
    }
    // One that asks and asks, and always somebody answers first.
    let backend = pages((1..99).map(|number| page(Some(number), Vec::new())).collect());
    assert_eq!(backend.question(&here(), id(1)).await, Err(MeshError::NoAnswer));
    let left = backend.0.0.lock().unwrap().len();
    assert!(left > 80, "{left} left: not for ever");
}

#[tokio::test]
async fn a_page_holds_what_was_asked_for_whatever_its_computer_sends() {
    let said = |seq: u64| (seq, AgentEvent::Said { text: Untrusted::new(seq.to_string()) });
    let gets = async |sent: Vec<u64>, after, limit| {
        let backend = pages(vec![page(None, sent.into_iter().map(said).collect())]);
        let page = backend.read(&here(), ReadAgent { agent: id(1), after, limit }).await.unwrap();
        page.entries.iter().map(|entry| entry.seq).collect::<Vec<_>>()
    };
    assert_eq!(gets((1..=9).collect(), 0, 3).await, [1, 2, 3], "no more than were wanted");
    assert_eq!(gets((1..=900).collect(), 0, u16::MAX).await.len(), usize::from(MAX_ENTRIES));
    assert_eq!(gets((1..=9).collect(), 7, 9).await, [8, 9], "none that the reader has");
    assert_eq!(gets(vec![4, 4, 2, 6], 1, 9).await, [4, 6], "each once and in order");
    assert!(gets((1..=9).collect(), u64::MAX, 1).await.is_empty(), "the agent alone");

    let long = AgentEvent::Said { text: Untrusted::new("x".repeat(MAX_TEXT_BYTES + 1)) };
    let backend = pages(vec![page(None, vec![(1, long)])]);
    let page = backend.read(&here(), ReadAgent { agent: id(1), after: 0, limit: 1 }).await.unwrap();
    let AgentEvent::Said { text } = &page.entries[0].event else { panic!("{page:?}") };
    let cut = text.get().len();
    assert!((MAX_TEXT_BYTES / 2..=MAX_TEXT_BYTES).contains(&cut), "{cut}");
}

/// A computer with this agent, which did that. It gives two entries at a time, and says that there
/// are more than it has.
struct Story(Agent, Vec<AgentEntry>);

impl Carry for Story {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn carry<'a>(&'a self, _: &'a MachineId, _: &'a str, with: Body) -> Pending<'a, Body> {
        let read: ReadAgent = serde_json::from_value(with.into()).unwrap();
        let next = self.1.iter().filter(|entry| entry.seq > read.after).take(2);
        let agent = Agent { last: 99, ..self.0.clone() };
        let page = AgentPage { agent, first_kept: 1, entries: next.cloned().collect() };
        Box::pin(
            async move { Ok(serde_json::to_value(page).unwrap().as_object().unwrap().clone()) },
        )
    }

    fn events(&self) -> broadcast::Receiver<MeshEvent> {
        channel::broadcast(NonZeroUsize::MIN).1
    }
}

#[tokio::test(start_paused = true)]
async fn the_end_of_a_turn_is_found_on_whichever_page_it_is() {
    let said = || AgentEvent::Said { text: Untrusted::new("x".to_owned()) };
    let entry = |seq| {
        let event = if seq == 7 { turn_ended() } else { said() };
        AgentEntry { seq, at: WallTime(7), event }
    };
    let backend = Carried(Story(agent(AgentState::Working), (1..10).map(entry).collect()));
    let second = Duration::from_secs(1);
    for (since, sees, takes) in [(0, true, 0), (5, true, 0), (6, true, 0), (7, false, 12)] {
        let began = Instant::now();
        let (_, seen) = turn_over(&backend, &here(), id(1), since, second * 12).await.unwrap();
        assert_eq!((seen, began.elapsed()), (sees, second * takes), "after entry {since}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_asks_something_is_still_in_its_turn() {
    let asks = Agent { question: Some(3), ..agent(AgentState::Waiting) };
    let backend = Carried(Story(asks, Vec::new()));
    let (began, within) = (Instant::now(), Duration::from_secs(12));
    let (last, seen) = turn_over(&backend, &here(), id(1), 2, within).await.unwrap();
    assert_eq!((last.state, seen, began.elapsed()), (AgentState::Waiting, false, within));
}

/// A computer that answers for agent 1, whichever was asked for.
struct Answers;

impl Carry for Answers {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn carry<'a>(&'a self, _: &'a MachineId, _: &'a str, _: Body) -> Pending<'a, Body> {
        let agent = serde_json::to_value(agent(AgentState::Idle)).unwrap();
        Box::pin(async move { Ok(agent.as_object().unwrap().clone()) })
    }

    fn events(&self) -> broadcast::Receiver<MeshEvent> {
        channel::broadcast(NonZeroUsize::MIN).1
    }
}

#[tokio::test]
async fn an_answer_about_another_agent_is_no_answer() {
    let (machine, other) = (here(), id(2));
    let backend = || pages(vec![page(None, Vec::new())]);
    let read = ReadAgent { agent: other, after: 0, limit: 1 };
    assert_eq!(backend().read(&machine, read).await, Err(MeshError::Unreadable));
    assert!(backend().read(&machine, ReadAgent { agent: id(1), ..read }).await.is_ok());

    let backend = Carried(Answers);
    for agent in [id(1), other] {
        let start = StartAgent {
            agent,
            route: Route::CLAUDE,
            label: String::new(),
            folder: String::new(),
            model: None,
            task: String::new(),
        };
        let input = AgentInputId::from_parts(1, 1);
        let answers = [
            backend.start(&machine, start).await,
            backend.tell(&machine, TellAgent { agent, input, text: String::new() }).await,
            backend.answer(&machine, AnswerAgent { agent, question: 1, answers: vec![] }).await,
            backend.interrupt(&machine, InterruptAgent { agent, input }).await,
            backend.stop(&machine, agent).await,
        ];
        for answer in answers {
            assert_eq!(answer.is_ok(), agent == id(1), "{answer:?}");
        }
    }
}

#[test]
fn only_what_time_may_mend_may_pass() {
    let refused = |code| MeshError::Refused(Refusal::new(code, ""));
    for passes in [MeshError::Away(String::new()), MeshError::NoAnswer, refused(BUSY)] {
        assert!(passes.may_pass(), "{passes:?}");
    }
    let never = [MeshError::NoMachine, MeshError::Restarted, MeshError::Unreadable];
    for stays in never.into_iter().chain([refused("no_agent")]) {
        assert!(!stays.may_pass(), "{stays:?}");
    }
}
