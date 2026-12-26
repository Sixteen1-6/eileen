//! Agents that want one thing after another, and often several at once. The person answers at once,
//! later or never, and their Claude waits for the agents again and again, over good lines and bad
//! ones. A failure names its seed.

use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::mesh::PermitEnd;
use eileen_mesh::conn::SILENT_AFTER;
use tokio::time::timeout_at;

use super::*;

/// How long a caller counts as knowing what it was told.
const KNOWN_FOR: Duration = Duration::from_mins(10);

/// From when on something was so, and until when.
#[derive(Debug, Clone, Copy)]
struct Was {
    from: Instant,
    until: Instant,
}

impl Was {
    /// It is so now, and stays so as far as anybody knows.
    fn now() -> Self {
        let from = Instant::now();
        Self { from, until: from + SECOND * 1_000_000 }
    }

    /// For how long it was so while `other` was.
    fn beside(self, other: Self) -> Duration {
        let (from, until) = (self.from.max(other.from), self.until.min(other.until));
        until.saturating_duration_since(from)
    }
}

/// What the agents wanted, each with the number of its entry.
type Wants = Arc<Mutex<BTreeMap<(AgentId, u64), Was>>>;

/// Plays the agents.
struct Wanter {
    wants: Wants,
    seed: u64,
}

impl SessionStarter for Wanter {
    fn offers(&self) -> Vec<RouteOffer> {
        vec![RouteOffer { route: Route::CLAUDE, version: None }]
    }

    fn run(&self, start: StartAgent, mut session: Session) -> Running {
        let (all, agent) = (Arc::clone(&self.wants), start.agent);
        let mut draw = Draw(self.seed * 1000 + u64::try_from(start.task.len()).unwrap());
        Box::pin(async move {
            session.report(AgentEvent::Started { model: None, folder: None });
            for _ in 0..2 + draw.below(3) {
                sleep(Duration::from_millis(draw.below(30_000))).await;
                // Until when it waits for each.
                let mut open = BTreeMap::new();
                for _ in 0..=draw.below(3) {
                    let longest = if draw.below(2) == 0 { 60 } else { 1_800 };
                    let waits_s = u32::try_from(1 + draw.below(longest)).unwrap();
                    let number = session.want(wants("make all", waits_s)).unwrap();
                    all.lock().unwrap().insert((agent, number), Was::now());
                    open.insert(number, Instant::now() + SECOND * waits_s);
                    sleep(Duration::from_millis(draw.below(3_000))).await;
                }
                while let Some((&first, &until)) = open.iter().min_by_key(|(_, until)| **until) {
                    let over = match timeout_at(until, session.next()).await {
                        Ok(told) => permitted(told.as_ref()),
                        Err(_) if session.give_up(first, PermitEnd::Expired) => first,
                        // Its answer came first.
                        Err(_) => permitted(session.next().await.as_ref()),
                    };
                    open.remove(&over).unwrap();
                    all.lock().unwrap().get_mut(&(agent, over)).unwrap().until = Instant::now();
                }
            }
            let summary = Untrusted::new("done".to_owned());
            session.report(AgentEvent::TurnEnded { failed: false, summary });
            while session.next().await.is_some() {}
            AgentEnd::Exited
        })
    }
}

/// The number of the want that this answers.
fn permitted(told: Option<&Told>) -> u64 {
    let Some(Told::Permit { request, .. }) = told else { panic!("{told:?}") };
    *request
}

/// What the person's Claude did, and heard.
#[derive(Default)]
struct Story {
    /// When it waited, and for whom.
    waits: Vec<(Was, BTreeSet<AgentId>)>,
    /// What it was told that an agent wants, and when.
    told: Vec<((AgentId, u64), Instant)>,
    /// How often it was told only that an agent wants something.
    unread: usize,
}

impl Story {
    /// Starts three agents and waits for them until each is done.
    async fn play(home: &Home, mut draw: Draw) -> Self {
        let mut story = Self::default();
        let mut agents = BTreeSet::new();
        for number in 1..=3 {
            let args = json!({"machine": "two", "name": "a", "task": "x".repeat(number)});
            let started = loop {
                if let Ok(started) = call(&home.tools, "mesh_start", args.clone()).await {
                    break started;
                }
                sleep(SECOND).await;
            };
            agents.insert(id(&started["agent"]));
        }
        while !agents.is_empty() {
            let within_s = [0, 5, 45, 300][usize::try_from(draw.below(4)).unwrap()];
            let mut was = Was::now();
            let args = json!({"agents": agents, "within_s": within_s});
            if let Ok(waited) = call(&home.tools, "mesh_wait", args).await {
                was.until = Instant::now();
                story.waits.push((was, agents.clone()));
                for need in waited["needs_permission"].as_array().unwrap() {
                    match need["wants"]["entry"].as_u64() {
                        Some(entry) => {
                            story.told.push(((id(&need["agent"]["agent"]), entry), was.until));
                        }
                        None => story.unread += 1,
                    }
                }
                assert_eq!(waited["lost"], json!([]));
                let ready: Vec<_> = ids(&waited, "ready").iter().map(id).collect();
                agents.retain(|agent| !ready.contains(agent));
            }
            sleep(Duration::from_millis(draw.below(4_000))).await;
        }
        story
    }

    /// For how long it waited for `agent` meanwhile with the line up.
    fn waited(&self, agent: AgentId, up: &[Was], meanwhile: Was) -> Duration {
        let waits = self.waits.iter().filter(|(_, agents)| agents.contains(&agent));
        let both = waits.flat_map(|(wait, _)| up.iter().map(move |up| (wait, up)));
        both.map(|(wait, up)| {
            let (from, until) = (wait.from.max(up.from), wait.until.min(up.until));
            Was { from, until }.beside(meanwhile)
        })
        .sum()
    }

    /// Whether each thing that an agent wanted was told in time, and again only after a while.
    fn check(&self, wants: &BTreeMap<(AgentId, u64), Was>, up: &[Was], at_most: Duration) {
        for (told, _) in &self.told {
            assert!(wants.contains_key(told), "nobody wants {told:?}");
        }
        for (key @ (agent, number), was) in wants {
            let older = wants.iter().filter(|((of, other), _)| of == agent && other < number);
            // It is news once it is the oldest thing that its agent wants.
            let mut news = older.map(|(_, other)| other.until).fold(was.from, Instant::max);
            let told = self.told.iter().filter(|(told, _)| told == key).map(|(_, at)| *at);
            for (count, at) in told.enumerate() {
                assert!(at <= was.until + SECOND, "{key:?} was told once it was over");
                assert!(count == 0 || at >= news, "{key:?} was told again too soon");
                let waited = self.waited(*agent, up, Was { from: news, until: at });
                assert!(waited <= at_most, "{key:?} was told after {waited:?}");
                news = at + KNOWN_FOR;
            }
            let waited = self.waited(*agent, up, Was { from: news, until: was.until });
            assert!(waited <= at_most, "{key:?} was not told in {waited:?}");
        }
    }
}

fn id(value: &Value) -> AgentId {
    serde_json::from_value(value.clone()).unwrap()
}

/// Answers some requests at once, others after a while, and some never.
async fn person(home: &Home, mut draw: Draw) -> ! {
    let mut when = BTreeMap::new();
    loop {
        sleep(SECOND / 2).await;
        for request in home.permits.open() {
            let at = *when.entry((request.agent, request.number)).or_insert_with(|| {
                let after = [draw.below(300), draw.below(200_000), 100_000_000];
                let after = after[usize::try_from(draw.below(3)).unwrap()];
                Instant::now() + Duration::from_millis(after)
            });
            if Instant::now() >= at {
                // Over a bad line it may not get there. The request stays then, and so does this.
                let answer = PermitAnswer::AllowOnce;
                drop(home.permits.settle(&request, answer, PermitBy::Person, None).await);
            }
        }
    }
}

/// Writes down when the line was up.
async fn listens(home: &Home, up: &Mutex<Vec<Was>>) -> ! {
    let mut events = home.node.events();
    up.lock().unwrap().push(Was::now());
    loop {
        let what = events.recv().await.unwrap().what;
        if !matches!(what, Happened::Up | Happened::Away) {
            continue;
        }
        let mut up = up.lock().unwrap();
        // One that fell silent is given up only after a while, or once the next one is there.
        let last = up.last_mut().unwrap();
        last.until = last.until.min(Instant::now() - SILENT_AFTER);
        if what == Happened::Up {
            up.push(Was::now());
        }
    }
}

async fn run(seed: u64, fails: bool, at_most: Duration) {
    let mut draw = Draw(seed);
    let wants = Wants::default();
    let plays = Wanter { wants: Arc::clone(&wants), seed };
    let (people, claude) = (Draw(draw.next()), Draw(draw.next()));
    let up = Mutex::default();
    let story = beside(&mut draw, plays, fails, async |home| {
        tokio::select! {
            story = Story::play(home, claude) => story,
            never = person(home, people) => match never {},
            never = listens(home, &up) => match never {},
        }
    });
    let story = Box::pin(story).await;
    println!("seed {seed}");
    assert!(fails || story.unread == 0, "all of it can be read");
    story.check(&wants.lock().unwrap(), &up.lock().unwrap(), at_most);
}

#[tokio::test(start_paused = true)]
async fn whatever_an_agent_wants_is_told_in_time_and_again_only_after_a_while() {
    for seed in 0..4 {
        run(seed, false, SECOND * 10).await;
    }
}

#[tokio::test(start_paused = true)]
async fn over_a_bad_line_whatever_an_agent_wants_is_told_while_it_is_up() {
    for seed in 0..4 {
        run(seed, true, SECOND * 30).await;
    }
}
