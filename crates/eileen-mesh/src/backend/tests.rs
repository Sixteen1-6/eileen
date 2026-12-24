use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};

use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{AgentEntry, AgentEvent};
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
        last: 0,
    }
}

fn here() -> MachineId {
    MachineId::from_random([1; 16])
}

fn fake(look: Look) -> Carried<Fake> {
    let (events, _) = channel::broadcast(const { NonZeroUsize::new(4).unwrap() });
    Carried(Fake { since: Instant::now(), look, looks: AtomicUsize::new(0), events })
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
fn idle_at_three(elapsed: Duration) -> Option<Result<AgentState, MeshError>> {
    let idle = elapsed >= Duration::from_secs(3);
    Some(Ok(if idle { AgentState::Idle } else { AgentState::Working }))
}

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
    let (state, took, looks) = waited(idle_at_three, told).await;
    assert_eq!((state, took), (Ok(AgentState::Idle), Duration::from_secs(3)));
    assert_eq!(looks, 2, "what others do, and what it says, is no reason to look");
}

#[tokio::test(start_paused = true)]
async fn a_wait_ends_though_the_end_of_the_turn_was_never_told() {
    let (state, took, looks) = waited(idle_at_three, Vec::new()).await;
    assert_eq!((state, took, looks), (Ok(AgentState::Idle), Duration::from_secs(10), 2));
    // Its computer no longer had what it did, so the end may have been among that.
    let lost = |number| Happened::Lost { agent: id(number), until: 9 };
    let told = vec![(3, here(), lost(2)), (4, here(), lost(1))];
    let (state, took, looks) = waited(idle_at_three, told).await;
    assert_eq!((state, took, looks), (Ok(AgentState::Idle), Duration::from_secs(4), 2));
    // One that missed some events looks at once, for the same reason.
    let burst = (0..9).map(|_| (4, here(), Happened::Away)).collect();
    let (state, took, _) = waited(idle_at_three, burst).await;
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

#[tokio::test(start_paused = true)]
async fn a_wait_never_outlasts_its_time() {
    let silent = |_| None;
    let (state, took, looks) = waited(silent, Vec::new()).await;
    assert_eq!((state, took, looks), (Err(MeshError::NoAnswer), Duration::from_secs(60), 1));
    let falls_silent =
        |elapsed: Duration| (elapsed < Duration::from_secs(5)).then_some(Ok(AgentState::Working));
    let (state, took, _) = waited(falls_silent, Vec::new()).await;
    assert_eq!((state, took), (Ok(AgentState::Working), Duration::from_secs(60)), "as last seen");
}

#[test]
fn an_agent_needs_somebody_unless_it_works_or_only_the_person_can_help_it() {
    let needs = |state, question| needs_somebody(&Agent { question, ..agent(state) });
    assert!(needs(AgentState::Idle, None) && needs(AgentState::Ended, None));
    assert!(!needs(AgentState::Starting, None) && !needs(AgentState::Working, None));
    assert!(needs(AgentState::Waiting, Some(4)), "it asks something");
    assert!(!needs(AgentState::Waiting, None), "a permission, which is the person's to give");
}

#[tokio::test(start_paused = true)]
async fn a_wait_goes_on_when_nothing_is_told_any_more() {
    let mut backend = fake(idle_at_three);
    // The receiver a wait makes is closed from the start.
    let (closed, _) = channel::broadcast(const { NonZeroUsize::new(1).unwrap() });
    let receiver = closed.subscribe();
    drop(closed);
    struct Closed(Carried<Fake>, std::sync::Mutex<Option<broadcast::Receiver<MeshEvent>>>);
    impl Carry for Closed {
        fn machines(&self) -> Pending<'_, Vec<Machine>> {
            self.0.0.machines()
        }
        fn carry<'a>(&'a self, on: &'a MachineId, name: &'a str, with: Body) -> Pending<'a, Body> {
            self.0.0.carry(on, name, with)
        }
        fn events(&self) -> broadcast::Receiver<MeshEvent> {
            self.1.lock().unwrap().take().unwrap()
        }
    }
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

#[tokio::test]
async fn a_question_somebody_else_answered_meanwhile_is_open_no_more() {
    let asks = Agent { question: Some(5), ..agent(AgentState::Waiting) };
    let parts = vec![QuestionPart { text: Untrusted::new("Why?".to_owned()), choices: Vec::new() }];
    let entry = AgentEntry { seq: 5, at: WallTime(7), event: AgentEvent::Asked { parts } };
    let page = |agent: &Agent, entries| AgentPage { agent: agent.clone(), first_kept: 1, entries };
    let read = |then: &Agent| {
        let pages = vec![page(&asks, Vec::new()), page(then, vec![entry.clone()])];
        Carried(Pages(std::sync::Mutex::new(pages)))
    };
    let question = read(&asks).question(&here(), id(1)).await.unwrap().unwrap();
    assert_eq!((question.number, question.asked, question.parts.len()), (5, WallTime(7), 1));
    for then in [agent(AgentState::Working), Agent { question: Some(8), ..asks.clone() }] {
        assert_eq!(read(&then).question(&here(), id(1)).await, Ok(None), "{then:?}");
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
