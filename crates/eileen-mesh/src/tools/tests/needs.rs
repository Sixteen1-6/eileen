//! What an agent needs the person's permission for, as the tools tell it.

use std::sync::atomic::{AtomicU64, Ordering};

use eileen_contracts::ids::MonoTime;
use eileen_contracts::mesh::name;
use eileen_stdx::clock::Clock;
use tokio::time::{advance, sleep, sleep_until};

use super::*;
use crate::agents::NO_AGENT;
use crate::backend::{Carried, Carry, Happened};
use crate::node::Body;
use crate::permit;
use crate::tools::fit::{halves, written};
use crate::tools::needs::{Heard, KNOWN_FOR, WANT_ROOM, WANT_ROOM_AMONG_MANY, want};
use crate::tools::spec;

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
    assert_eq!(shown.on, Some(words("cd site && ⏎ make all")));
    assert_eq!(shown.why, Some(words("It writes outside.")));
    let over = want(&entry, WallTime(i64::MAX), WANT_ROOM).unwrap();
    assert_eq!(over.waits_another_s, 0);

    // Whoever hears of it must not take a command for a part of the comment before it.
    let shown = want(&wants("true # tidy\r\n\n  rm -rf site\n", "Why."), NOW, WANT_ROOM).unwrap();
    assert_eq!(shown.on, Some(words("true # tidy ⏎ rm -rf site")));

    let bare = Want { shows: Vec::new(), why: Vec::new(), ..permit::tests::want(&[]) };
    let bare = AgentEntry { event: AgentEvent::Wants(bare), ..entry };
    let shown = want(&bare, NOW, WANT_ROOM).unwrap();
    assert_eq!((shown.on, shown.why), (None, None));

    let said = AgentEntry { event: AgentEvent::Said { text: words("ls") }, ..entry };
    assert_eq!(want(&said, NOW, WANT_ROOM), None, "it wants nothing there");
}

#[test]
fn what_an_agent_wants_keeps_to_its_room() {
    let mut long = wants(&"\"word\" ".repeat(9_000), &"because ".repeat(900));
    let AgentEvent::Wants(it) = &mut long.event else { panic!("it wants something") };
    it.tool = words(&"tool".repeat(300));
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

const fn id(number: u128) -> AgentId {
    AgentId::from_parts(1, number)
}

#[tokio::test(start_paused = true)]
async fn what_a_caller_was_told_is_news_again_after_a_while() {
    let mut heard = Heard::default();
    assert_eq!((heard.of(id(1)), heard.until(id(1))), (0, None));
    let until = Instant::now() + KNOWN_FOR;
    // Of two waits side by side, the one that ends last may have looked first.
    for (want, knows) in [(5, 5), (9, 9), (7, 9)] {
        heard.add(id(1), want, KNOWN_FOR);
        assert_eq!((heard.of(id(1)), heard.until(id(1))), (knows, Some(until)), "{want}");
    }
    assert_eq!((heard.of(id(2)), heard.until(id(2))), (0, None));
    advance(KNOWN_FOR.saturating_sub(Duration::from_millis(1))).await;
    assert_eq!(heard.of(id(1)), 9);
    advance(Duration::from_millis(1)).await;
    assert_eq!((heard.of(id(1)), heard.until(id(1))), (0, None));
    heard.add(id(1), 7, KNOWN_FOR);
    assert_eq!(heard.of(id(1)), 7, "nobody knows of the ninth any more");
}

#[tokio::test(start_paused = true)]
async fn of_a_thousand_agents_the_one_told_longest_ago_is_forgotten_first() {
    let mut heard = Heard::default();
    for number in (1..=1_024).rev() {
        heard.add(id(number), 3, KNOWN_FOR);
    }
    // This was the first, and is told anew.
    heard.add(id(1_024), 5, KNOWN_FOR);
    let knows = |heard: &Heard| [1, 1_022, 1_023, 1_024, 1_025].map(|one| heard.of(id(one)));
    assert_eq!(knows(&heard), [3, 3, 3, 5, 0]);
    heard.add(id(1_025), 3, KNOWN_FOR);
    assert_eq!(knows(&heard), [3, 3, 0, 5, 3]);
}

/// A look at an agent.
struct Look {
    /// When that is.
    second: u64,
    /// The how manieth time its pages are read now, or were read last when it is listed.
    read: u64,
    listed: bool,
}

/// What a look sees.
struct Is {
    state: AgentState,
    /// The number of its question.
    asks: Option<u64>,
    /// The number of the entry that says what it wants, and the second from which it is.
    wants: Option<(u64, u64)>,
    /// What comes when that entry is asked for, if not that one.
    instead: Option<Result<u64, MeshError>>,
}

const fn is(state: AgentState) -> Is {
    Is { state, asks: None, wants: None, instead: None }
}

/// It has waited since this second for what its entry `number` says.
fn open(number: u64, since: u64) -> Is {
    Is { wants: Some((number, since)), ..is(AgentState::Waiting) }
}

/// It waits, and this comes when what for is asked.
fn hides(instead: Result<u64, MeshError>) -> Is {
    Is { instead: Some(instead), ..open(7, 0) }
}

fn waits(_: &Look) -> Is {
    open(7, 0)
}

const fn rests(_: &Look) -> Is {
    is(AgentState::Idle)
}

const fn works(_: &Look) -> Is {
    is(AgentState::Working)
}

/// Is at rest whenever it is read, and has more to do by the time it is listed.
const fn restless(look: &Look) -> Is {
    is(if look.listed { AgentState::Working } else { AgentState::Idle })
}

/// Waits from the third second on.
fn waits_later(look: &Look) -> Is {
    if look.second < 3 { works(look) } else { open(7, 3) }
}

/// Gets its answer after it was read once.
fn is_answered(look: &Look) -> Is {
    if look.read < 2 { open(7, 0) } else { works(look) }
}

/// Runs with the time of the test, and is so many seconds ahead.
struct Runs {
    began: Instant,
    ahead: i64,
}

impl Runs {
    /// What it shows this long after it began.
    fn at(&self, since: Duration) -> WallTime {
        let ahead = self.ahead * 1_000_000;
        WallTime(1_000_000_000_000 + ahead + i64::try_from(since.as_micros()).unwrap())
    }
}

impl Clock for Runs {
    fn mono(&self) -> MonoTime {
        MonoTime(u64::try_from(self.began.elapsed().as_nanos()).unwrap())
    }

    fn wall(&self) -> WallTime {
        self.at(self.began.elapsed())
    }
}

/// An agent as it is when it is looked at.
type Plays = fn(&Look) -> Is;

/// A computer with agents.
struct Desk {
    clock: Runs,
    agents: Vec<(Plays, AtomicU64)>,
    /// What they are called and say.
    says: String,
    /// From when on it lists them no more.
    silent_from: u64,
    /// How long it takes to give an entry.
    takes: Duration,
    events: Sender<MeshEvent>,
}

impl Desk {
    fn of(agents: &[Plays]) -> Self {
        Self {
            clock: Runs { began: Instant::now(), ahead: 0 },
            agents: agents.iter().map(|plays| (*plays, AtomicU64::new(0))).collect(),
            says: "make all".to_owned(),
            silent_from: u64::MAX,
            takes: Duration::ZERO,
            events: broadcast::channel(1).0,
        }
    }

    fn look(&self, at: usize, listed: bool) -> (Agent, Is) {
        let (plays, reads) = &self.agents[at];
        let read = reads.fetch_add(u64::from(!listed), Ordering::Relaxed) + u64::from(!listed);
        let is = plays(&Look { second: self.clock.began.elapsed().as_secs(), read, listed });
        let agent = Agent {
            id: id(at as u128 + 1),
            route: Route::CLAUDE,
            label: words(&self.says),
            folder: words(&self.says),
            state: is.state,
            since: None,
            question: is.asks,
            wants: is.wants.map(|(number, _)| number),
            home: None,
            last: 9,
        };
        (agent, is)
    }

    fn read(&self, read: &ReadAgent) -> Result<Value, MeshError> {
        let at = (0..self.agents.len()).find(|&at| id(at as u128 + 1) == read.agent).unwrap();
        let (agent, is) = self.look(at, false);
        let summary = words(&self.says);
        let mut entries = vec![AgentEntry {
            seq: 9,
            at: self.clock.wall(),
            event: AgentEvent::TurnEnded { failed: false, summary },
        }];
        if let Some((number, since)) = is.wants.filter(|(number, _)| read.after == number - 1) {
            let at = self.clock.at(Duration::from_secs(since));
            let seq = is.instead.unwrap_or(Ok(number))?;
            entries.insert(0, AgentEntry { seq, at, ..wants(&self.says, "It builds.") });
        }
        entries.retain(|entry| entry.seq > read.after);
        entries.truncate(read.limit.into());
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
        Box::pin(async move {
            let answer = if name == name::LIST {
                if self.clock.began.elapsed().as_secs() >= self.silent_from {
                    return Err(MeshError::NoAnswer);
                }
                let agents = (0..self.agents.len()).map(|at| self.look(at, true).0).collect();
                json!(AgentList { routes: Vec::new(), agents })
            } else {
                let read: ReadAgent = serde_json::from_value(Value::Object(with)).unwrap();
                if read.after < 9 {
                    sleep(self.takes).await;
                }
                self.read(&read)?
            };
            Ok(answer.as_object().unwrap().clone())
        })
    }

    fn events(&self) -> Receiver<MeshEvent> {
        self.events.subscribe()
    }
}

/// The tools of a computer that is linked to a [`Desk`].
struct Home {
    tools: MeshTools,
    began: Instant,
    events: Sender<MeshEvent>,
}

impl Home {
    fn new(agents: &[Plays]) -> Self {
        Self::beside(Desk::of(agents))
    }

    fn beside(desk: Desk) -> Self {
        let (began, events) = (desk.clock.began, desk.events.clone());
        let clock = Arc::new(Runs { began, ahead: 0 });
        let tools = MeshTools::new(Arc::new(Carried(desk)), clock, Arc::new(SeqIds::new(1)));
        Self { tools, began, events }
    }

    async fn until(&self, second: u64) {
        sleep_until(self.began + Duration::from_secs(second)).await;
    }

    /// Hears in this second that something happened there.
    async fn hears(&self, second: u64) {
        self.until(second).await;
        let machine = MachineId::from_random([1; 16]);
        self.events.send(MeshEvent { machine, what: Happened::Up }).unwrap();
    }

    async fn waited(&self, agents: &[u128], within: u32) -> MeshWaitOutput {
        let agents: Vec<_> = agents.iter().map(|&one| id(one)).collect();
        let args = Untrusted::new(json!({"agents": agents, "within_s": within}));
        let result = self.tools.call("mesh_wait", &args).await;
        let [Content::Text(told)] = result.content.as_slice() else { panic!("{result:?}") };
        serde_json::from_str(told.get()).unwrap()
    }

    /// Waits for these agents, for `within` seconds at most. Says in which second that was over,
    /// and what was told of each.
    async fn wait(&self, agents: &[u128], within: u32) -> String {
        let told = self.waited(agents, within).await;
        let name = |agent: AgentId| (1..=16).find(|&one| id(one) == agent).unwrap();
        let wants = |want: &Option<MeshWant>| {
            want.as_ref().map_or_else(|| "?".to_owned(), |want| want.entry.to_string())
        };
        let mut says = Vec::new();
        for need in &told.needs_permission {
            assert_eq!(need.agent.state, MeshState::NeedsPermission);
            says.push(format!("{} wants {}", name(need.agent.agent), wants(&need.wants)));
        }
        for recap in &told.ready {
            let also = recap.wants.as_ref().map(|_| format!(" and wants {}", wants(&recap.wants)));
            says.push(format!("{} is ready{}", name(recap.agent.agent), also.unwrap_or_default()));
        }
        for one in &told.working {
            let does = if one.state == MeshState::NeedsPermission { "waits" } else { "works" };
            says.push(format!("{} {does}", name(one.agent)));
        }
        says.extend(told.away.iter().map(|one| format!("{} is away", name(one.agent))));
        says.extend(told.lost.iter().map(|one| format!("{} is lost", name(*one))));
        format!("{}: {}", self.began.elapsed().as_secs(), says.join(", "))
    }
}

#[tokio::test(start_paused = true)]
async fn what_another_caller_was_told_meanwhile_is_still_news_to_one_that_waits() {
    let home = Home::new(&[waits_later, restless]);
    let later = async {
        home.until(3).await;
        home.wait(&[1], 45).await
    };
    // The first one looks again after ten seconds, as its other agent was given more to do.
    let (both, one) = tokio::join!(home.wait(&[1, 2], 45), later);
    assert_eq!([one, both], ["5: 1 wants 7", "10: 1 wants 7, 2 works"]);
}

#[tokio::test(start_paused = true)]
async fn what_an_agent_still_wants_is_told_again_every_ten_minutes() {
    let home = Home::new(&[waits]);
    assert_eq!(home.wait(&[1], 45).await, "2: 1 wants 7");
    assert_eq!(home.wait(&[1], 45).await, "47: 1 waits");
    assert_eq!(home.wait(&[1], 1_500).await, "604: 1 wants 7");
    home.until(1_190).await;
    assert_eq!(home.wait(&[1], 5).await, "1195: 1 waits");
    // Its time is nearly over when that is news again, and it is told all the same.
    assert_eq!(home.wait(&[1], 10).await, "1205: 1 wants 7");
}

#[tokio::test(start_paused = true)]
async fn of_two_things_an_agent_wants_the_second_is_told_once_the_first_is_answered() {
    let home = Home::new(&[|look| open(if look.second < 20 { 7 } else { 8 }, 0)]);
    assert_eq!(home.wait(&[1], 45).await, "2: 1 wants 7");
    let (told, ()) = tokio::join!(home.wait(&[1], 45), home.hears(20));
    assert_eq!(told, "22: 1 wants 8");
}

#[tokio::test(start_paused = true)]
async fn a_rule_has_two_seconds_to_answer_each_thing_an_agent_wants() {
    // The next one came while the first had its time.
    let next = |look: &Look| if look.second < 1 { open(7, 0) } else { open(8, 1) };
    assert_eq!(Home::new(&[next]).wait(&[1], 45).await, "4: 1 wants 8");
    // Until the time is over nobody knows whether one will, and whoever waits on hears of it then.
    let home = Home::new(&[waits]);
    assert_eq!(home.wait(&[1], 1).await, "1: 1 waits");
    assert_eq!(home.wait(&[1], 2).await, "3: 1 wants 7");
    // Another agent is ready, so nobody waits for that.
    let home = Home::new(&[waits, rests]);
    assert_eq!(home.wait(&[1, 2], 45).await, "0: 2 is ready, 1 waits");
    assert_eq!(home.wait(&[1], 45).await, "2: 1 wants 7");
    let home = Home::new(&[waits, rests]);
    home.until(2).await;
    assert_eq!(home.wait(&[1, 2], 45).await, "2: 1 wants 7, 2 is ready");
}

#[tokio::test(start_paused = true)]
async fn a_clock_that_is_wrong_there_makes_what_an_agent_wants_no_secret() {
    for (ahead, told) in [(-3_600, "5: 1 wants 7, 2 is ready"), (3_600, "5: 2 is ready, 1 waits")] {
        let mut desk = Desk::of(&[waits, rests]);
        desk.clock.ahead = ahead;
        let home = Home::beside(desk);
        home.until(5).await;
        assert_eq!(home.wait(&[1, 2], 45).await, told);
        let alone = if ahead < 0 { "50: 1 waits" } else { "7: 1 wants 7" };
        assert_eq!(home.wait(&[1], 45).await, alone);
    }
}

#[tokio::test(start_paused = true)]
async fn what_is_answered_while_it_is_looked_up_ends_no_wait() {
    assert_eq!(Home::new(&[is_answered]).wait(&[1], 45).await, "45: 1 works");
    // It goes on at once, so what the other one wants a second later is told as soon as ever.
    let home = Home::new(&[is_answered, waits_later]);
    let (told, ()) = tokio::join!(home.wait(&[1, 2], 45), home.hears(3));
    assert_eq!(told, "5: 2 wants 7, 1 works");
    let home = Home::new(&[is_answered, rests]);
    assert_eq!(home.wait(&[1, 2], 45).await, "0: 2 is ready, 1 works");
}

#[tokio::test(start_paused = true)]
async fn what_an_agent_wants_is_told_though_its_computer_says_nothing_more_of_it() {
    let desk = Desk { silent_from: 1, ..Desk::of(&[waits_later, works]) };
    assert_eq!(Home::beside(desk).wait(&[1, 2], 45).await, "12: 1 wants 7, 2 is away");
}

#[tokio::test(start_paused = true)]
async fn that_an_agent_waits_is_told_though_nobody_can_ever_read_what_for() {
    // Its entry is there and cannot be read, or another one is there in its place.
    for hidden in [|_: &Look| hides(Err(MeshError::Unreadable)), |_: &Look| hides(Ok(8))] {
        let home = Home::new(&[hidden]);
        assert_eq!(home.wait(&[1], 45).await, "2: 1 wants ?");
        assert_eq!(home.wait(&[1], 45).await, "47: 1 waits");
        assert_eq!(home.wait(&[1], 1_500).await, "604: 1 wants ?");
    }
}

#[tokio::test(start_paused = true)]
async fn what_cannot_be_read_yet_is_told_as_soon_as_it_can_be() {
    let slow = |look: &Look| {
        if look.second < 25 { hides(Err(MeshError::NoAnswer)) } else { open(7, 0) }
    };
    assert_eq!(Home::new(&[slow]).wait(&[1], 45).await, "26: 1 wants 7");
    // That it waits is better than nothing once the time is over, or beside something else. The
    // next wait still says what for.
    let home = Home::new(&[slow, rests]);
    assert_eq!(home.wait(&[1], 20).await, "20: 1 wants ?");
    assert_eq!(home.wait(&[1, 2], 45).await, "20: 1 wants ?, 2 is ready");
    assert_eq!(home.wait(&[1], 45).await, "34: 1 wants 7");
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_is_gone_when_it_is_asked_what_it_wants_is_lost() {
    let gone = |_: &Look| hides(Err(MeshError::Refused(Refusal::new(NO_AGENT, ""))));
    assert_eq!(Home::new(&[gone]).wait(&[1], 45).await, "2: 1 is lost");
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_asks_something_too_is_ready_and_its_recap_tells_what_it_wants() {
    let asks = |look: &Look| Is { asks: (look.second < 10).then_some(8), ..open(7, 0) };
    let home = Home::new(&[asks]);
    assert_eq!(home.wait(&[1], 45).await, "0: 1 is ready and wants 7");
    home.until(10).await;
    assert_eq!(home.wait(&[1], 45).await, "55: 1 waits");
}

#[tokio::test(start_paused = true)]
async fn a_recap_reads_what_the_agent_wants_and_says_the_rest_where_it_cannot() {
    let hidden = |_: &Look| Is { asks: Some(8), ..hides(Err(MeshError::NoAnswer)) };
    let home = Home::new(&[hidden, waits]);
    let recap = async |agent| -> MeshRecap {
        let args = Untrusted::new(json!({"agent": id(agent)}));
        let result = home.tools.call("mesh_recap", &args).await;
        let [Content::Text(recap)] = result.content.as_slice() else { panic!("{result:?}") };
        serde_json::from_str(recap.get()).unwrap()
    };
    for recap in [home.waited(&[1], 45).await.ready.remove(0), recap(1).await] {
        assert_eq!((recap.wants, recap.failed), (None, Some(false)));
    }
    assert_eq!(recap(2).await.wants.unwrap().entry, 7);
}

#[tokio::test(start_paused = true)]
async fn what_agents_want_and_what_others_did_is_read_side_by_side() {
    let desk = Desk { takes: Duration::from_secs(4), ..Desk::of(&[waits, rests]) };
    let home = Home::beside(desk);
    home.until(5).await;
    // The one that is ready gets all the time there is.
    assert_eq!(home.wait(&[1, 2], 45).await, "10: 1 wants 7, 2 is ready");
}

#[tokio::test(start_paused = true)]
async fn whatever_sixteen_agents_want_or_did_fits_one_answer() {
    const ALL: [u128; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
    for says in ["\"", "\u{1b}", "\u{1f642}", "word "] {
        for wanting in [0, 1, 8, 15, 16] {
            let mut agents: Vec<Plays> = vec![waits; wanting];
            agents.resize(16, rests);
            let desk = Desk { says: says.repeat(4_000 / says.len()), ..Desk::of(&agents) };
            let home = Home::beside(desk);
            home.until(5).await;
            let told = home.waited(&ALL, 45).await;
            let room = written(&told);
            assert!(room <= halves(spec::WAIT), "{wanting} want {says:?}: {room}");
            let named = told.needs_permission.iter().filter(|need| need.wants.is_some()).count();
            assert_eq!((named, told.ready.len()), (wanting, 16 - wanting));
        }
    }
}
