//! What an agent needs the person's permission for, as the tools tell it.

use std::sync::atomic::{AtomicU64, Ordering};

use eileen_contracts::mesh::name;
use tokio::time::sleep_until;

use super::*;
use crate::backend::{Carried, Carry, Happened};
use crate::node::Body;
use crate::permit;
use crate::tools::fit::written;
use crate::tools::needs::{Heard, WANT_ROOM, WANT_ROOM_AMONG_MANY, want};

const NOW: WallTime = WallTime(0);

fn words(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}

/// The entry in which an agent wants to run `command`, which takes a permission because of `why`.
pub(super) fn wants(command: &str, why: &str) -> AgentEntry {
    let shows = [("command", command), ("the agent says", "Builds it")];
    let shows = shows.map(|(what, text)| WantText { what: words(what), text: words(text) });
    let why = [why, "Another reason."];
    let why = why.map(|text| WantReason { rule: words("a rule"), text: words(text), about: None });
    let want = permit::tests::want(&[WantNeed::Yes]);
    let want = Want { shows: shows.to_vec(), why: why.to_vec(), waits_s: 1_800, ..want };
    AgentEntry { seq: 7, at: NOW, event: AgentEvent::Wants(want) }
}

#[test]
fn what_an_agent_wants_is_told_in_a_line_with_the_first_reason() {
    let entry = wants("cd site &&\n  make\tall", "It writes\noutside.");
    let shown = want(&entry, WallTime(60_000_000), WANT_ROOM).unwrap();
    assert_eq!((shown.entry, shown.tool, shown.waits_another_s), (7, words("Bash"), 1_740));
    assert_eq!(shown.on, Some(words("cd site && make all")));
    assert_eq!(shown.why, Some(words("It writes outside.")));
    let over = want(&entry, WallTime(i64::MAX), WANT_ROOM).unwrap();
    assert_eq!(over.waits_another_s, 0);

    let bare = Want { shows: Vec::new(), why: Vec::new(), ..permit::tests::want(&[]) };
    let bare = AgentEntry { event: AgentEvent::Wants(bare), ..entry };
    let shown = want(&bare, NOW, WANT_ROOM).unwrap();
    assert_eq!((shown.on, shown.why), (None, None));

    let said = AgentEntry { event: AgentEvent::Said { text: words("ls") }, ..entry };
    assert_eq!(want(&said, NOW, WANT_ROOM), None, "it wants nothing there");
}

#[test]
fn what_an_agent_wants_keeps_to_its_room() {
    let long = wants(&"\"word\" ".repeat(9_000), &"because ".repeat(900));
    for most in [WANT_ROOM, WANT_ROOM_AMONG_MANY] {
        let shown = want(&long, NOW, most).unwrap();
        let (on, why) = (shown.on.as_ref().unwrap().get(), shown.why.as_ref().unwrap().get());
        assert!(on.contains('…') && why.contains('…'), "{shown:?}");
        assert!(on.len() > why.len(), "what it is about tells more: {shown:?}");
        let room = written(&shown);
        assert!(room <= most && room + 10 > most, "{room} of {most}");
    }
    let short = want(&wants(&"word ".repeat(200), "Why."), NOW, WANT_ROOM).unwrap();
    assert_eq!(short.on.unwrap().get().len(), 999, "it has what the reason does not take");
    assert_eq!(want(&long, NOW, 60), None, "not even its form has room");
}

fn shown(number: u128, last: u64) -> MeshAgent {
    MeshAgent {
        agent: AgentId::from_parts(1, number),
        name: words("notes"),
        machine: "Desk".to_owned(),
        route: Route::CLAUDE,
        folder: None,
        state: MeshState::NeedsPermission,
        for_s: None,
        asks: None,
        last,
    }
}

const fn nothing() -> MeshWaitOutput {
    MeshWaitOutput {
        ready: Vec::new(),
        needs_permission: Vec::new(),
        working: Vec::new(),
        away: Vec::new(),
        lost: Vec::new(),
    }
}

#[test]
fn a_caller_knows_what_an_agent_wants_from_its_recap_too() {
    // One that asks something can wait for a permission as well.
    let recap = |number, wants| MeshRecap {
        agent: shown(number, 9),
        task: None,
        told: None,
        question: None,
        wants,
        said: None,
        failed: false,
        ended: None,
        tools: Vec::new(),
        more_tools: 0,
        until: 9,
        older: 0,
    };
    let wanted = want(&wants("make all", "It builds."), NOW, WANT_ROOM);
    let mut heard = Heard::default();
    heard.add(&MeshWaitOutput { ready: vec![recap(1, wanted), recap(2, None)], ..nothing() });
    assert_eq!([1, 2].map(|one| heard.of(AgentId::from_parts(1, one))), [9, 0]);
}

#[test]
fn it_is_forgotten_at_last_what_a_caller_was_told_of_the_oldest_agents() {
    let told = |number, last| {
        let needs_permission = vec![MeshNeed { agent: shown(number, last), wants: None }];
        MeshWaitOutput { needs_permission, ..nothing() }
    };
    let mut heard = Heard::default();
    assert_eq!(heard.of(AgentId::from_parts(1, 1)), 0);
    for (last, knows) in [(5, 5), (9, 9), (7, 9)] {
        heard.add(&told(1, last));
        assert_eq!(heard.of(AgentId::from_parts(1, 1)), knows, "{last}");
    }
    for number in 2..=1_024 {
        heard.add(&told(number, 3));
    }
    let knows =
        |heard: &Heard| [1, 2, 1_024, 1_025].map(|one| heard.of(AgentId::from_parts(1, one)));
    assert_eq!(knows(&heard), [9, 3, 3, 0]);
    heard.add(&told(1_025, 3));
    assert_eq!(knows(&heard), [0, 3, 3, 3]);
}

/// Wants a permission from the third second on.
const WANTS: u128 = 1;
/// Is at rest whenever it is read, and has more to do by the time the agents are listed.
const RESTLESS: u128 = 2;
/// Wants a permission, which is answered after the first look at it.
const ANSWERED: u128 = 3;
/// Wants a permission, and what for cannot be read.
const UNREADABLE: u128 = 4;
/// Is at rest.
const READY: u128 = 5;

/// A computer with these five agents.
struct Desk {
    began: Instant,
    /// How often [`ANSWERED`] was read.
    looks: AtomicU64,
    /// Whether it lists its agents in the first second only.
    falls_silent: bool,
    events: broadcast::Sender<MeshEvent>,
}

impl Desk {
    /// The agent as it is listed.
    fn agent(&self, number: u128) -> Agent {
        let wants = match number {
            WANTS => self.began.elapsed() >= Duration::from_secs(3),
            ANSWERED => self.looks.load(Ordering::Relaxed) < 2,
            _ => number == UNREADABLE,
        };
        Agent {
            id: AgentId::from_parts(1, number),
            route: Route::CLAUDE,
            label: words("notes"),
            folder: words("/home/me"),
            state: if number == READY { AgentState::Idle } else { AgentState::Working },
            since: None,
            question: None,
            wants: wants.then_some(7),
            home: None,
            last: 7,
        }
    }

    fn read(&self, read: &ReadAgent) -> Result<Value, MeshError> {
        let number = (WANTS..=READY).find(|&one| AgentId::from_parts(1, one) == read.agent);
        let number = number.unwrap();
        if number == ANSWERED {
            self.looks.fetch_add(1, Ordering::Relaxed);
        }
        if number == UNREADABLE && read.after < 7 {
            return Err(MeshError::Unreadable);
        }
        let mut agent = self.agent(number);
        if number == RESTLESS {
            agent.state = AgentState::Idle;
        }
        let entries = vec![wants("make all", "It builds.")];
        Ok(json!(AgentPage { agent, first_kept: 1, entries }))
    }
}

impl Carry for Desk {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        let reach = Reach::Up { since: NOW, release: words("1") };
        let id = Some(MachineId::from_random([1; 16]));
        Box::pin(async { Ok(vec![Machine { id, label: "Desk".to_owned(), reach }]) })
    }

    fn carry<'a>(&'a self, _: &'a MachineId, name: &'a str, with: Body) -> Pending<'a, Body> {
        let answer = if name != name::LIST {
            self.read(&serde_json::from_value(Value::Object(with)).unwrap())
        } else if self.falls_silent && self.began.elapsed() >= Duration::from_secs(1) {
            Err(MeshError::NoAnswer)
        } else {
            let agents = (WANTS..=READY).map(|number| self.agent(number)).collect();
            Ok(json!(AgentList { routes: Vec::new(), agents }))
        };
        Box::pin(async move { Ok(answer?.as_object().unwrap().clone()) })
    }

    fn events(&self) -> Receiver<MeshEvent> {
        self.events.subscribe()
    }
}

/// The tools of a computer that is linked to [`Desk`].
struct Home {
    tools: MeshTools,
    began: Instant,
    events: broadcast::Sender<MeshEvent>,
}

impl Home {
    fn new() -> Self {
        Self::whose_desk(false)
    }

    /// One whose desk `falls_silent`, or does not.
    fn whose_desk(falls_silent: bool) -> Self {
        let (began, events) = (Instant::now(), broadcast::channel(1).0);
        let looks = AtomicU64::new(0);
        let desk = Carried(Desk { began, looks, falls_silent, events: events.clone() });
        let (clock, ids) = (Arc::new(ManualClock::new(NOW)), Arc::new(SeqIds::new(1)));
        Self { tools: MeshTools::new(Arc::new(desk), clock, ids), began, events }
    }

    /// Hears in this second that something happened there.
    async fn hears(&self, second: u64) {
        sleep_until(self.began + Duration::from_secs(second)).await;
        let machine = MachineId::from_random([1; 16]);
        self.events.send(MeshEvent { machine, what: Happened::Up }).unwrap();
    }

    /// Waits for these agents, for `within` seconds at most. Gives those that need a permission,
    /// each with whether it says what for, and the second in which that was told.
    async fn wait(&self, numbers: &[u128], within: u32) -> (Vec<(AgentId, bool)>, u64) {
        let agents: Vec<_> = numbers.iter().map(|&one| AgentId::from_parts(1, one)).collect();
        let args = Untrusted::new(json!({"agents": agents, "within_s": within}));
        let result = self.tools.call("mesh_wait", &args).await;
        let [Content::Text(told)] = result.content.as_slice() else { panic!("{result:?}") };
        let told: MeshWaitOutput = serde_json::from_str(told.get()).unwrap();
        let needs = told.needs_permission.into_iter();
        let needs = needs.map(|need| (need.agent.agent, need.wants.is_some()));
        (needs.collect(), self.began.elapsed().as_secs())
    }
}

#[tokio::test(start_paused = true)]
async fn what_another_caller_was_told_meanwhile_is_still_news_to_one_that_waits() {
    let home = Home::new();
    let later = async {
        sleep_until(home.began + Duration::from_secs(3)).await;
        home.wait(&[WANTS], 45).await
    };
    // The first one looks again after ten seconds, as its other agent was given more to do.
    let (both, one) = tokio::join!(home.wait(&[WANTS, RESTLESS], 45), later);
    let wants = vec![(AgentId::from_parts(1, WANTS), true)];
    assert_eq!([one, both], [(wants.clone(), 5), (wants, 10)]);
}

#[tokio::test(start_paused = true)]
async fn what_is_answered_while_it_is_looked_up_ends_no_wait() {
    assert_eq!(Home::new().wait(&[ANSWERED], 45).await, (Vec::new(), 45));
    // It goes on at once, so what the other one wants a second later is told as soon as ever.
    let home = Home::new();
    let agents = [ANSWERED, WANTS];
    let (told, ()) = tokio::join!(home.wait(&agents, 45), home.hears(3));
    assert_eq!(told, (vec![(AgentId::from_parts(1, WANTS), true)], 5));
}

#[tokio::test(start_paused = true)]
async fn what_an_agent_wants_is_told_though_its_computer_says_nothing_more_of_it() {
    let needs = vec![(AgentId::from_parts(1, WANTS), true)];
    assert_eq!(Home::whose_desk(true).wait(&[WANTS], 45).await, (needs, 12));
}

#[tokio::test(start_paused = true)]
async fn that_an_agent_waits_is_told_though_nobody_can_read_what_for() {
    let needs = vec![(AgentId::from_parts(1, UNREADABLE), false)];
    assert_eq!(Home::new().wait(&[UNREADABLE], 45).await, (needs, 2));
}

#[tokio::test(start_paused = true)]
async fn whether_a_rule_answers_a_permission_is_waited_for_only_while_nothing_else_is_to_tell() {
    let needs = vec![(AgentId::from_parts(1, UNREADABLE), false)];
    let told = async |agents: &[u128], within| Home::new().wait(agents, within).await;
    assert_eq!(told(&[UNREADABLE], 1).await, (needs.clone(), 1), "its time is over before");
    assert_eq!(told(&[UNREADABLE, READY], 45).await, (needs, 0), "another one is ready");
}
