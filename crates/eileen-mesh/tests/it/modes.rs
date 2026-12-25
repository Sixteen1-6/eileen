//! The bypass mode between two whole nodes over the bad network of [`super::jobs`]. The user turns
//! it on and off at home, somebody at the other computer ends it, whose screen takes its time, and
//! the agents there want one thing after the other that only the mode allows, until some of them
//! end. They listen only now and then. No agent hears a yes that nothing on the screen covers, and
//! whatever gets lost on the way, once all is quiet both computers say the same, and so do the
//! agents. A failure names its seed.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::future::pending;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId, Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEnd, AgentEvent, Bypass, BypassCovers, BypassEnds, PermitAnswer, PermitBy, PermitEnd,
    RouteOffer, StartAgent, Want, WantCovers, WantNeed,
};
use eileen_mesh::agents::{NO_MODE, NOT_OPEN};
use eileen_mesh::backend::{Carried, MeshBackend as _, MeshError};
use eileen_mesh::host::{Covered, Host, Running, Session, SessionStarter, Told};
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::{Modes, Permits, Shown, Shows};
use eileen_stdx::clock::ManualClock;
use tokio::time::{Instant, sleep, sleep_until, timeout_at};

use super::jobs::{Dials, SECOND, insist, node, two};
use super::sim::Draw;

const AGENTS: u128 = 3;
/// How long people do something in one run.
const BUSY: Duration = Duration::from_mins(15);
/// How long nobody does, after which only what has no end is on.
const QUIET: Duration = Duration::from_secs(LONGEST_S + 100);
/// The most seconds that the mode is on, where it has an end.
const LONGEST_S: u64 = 200;
/// The longest that an agent does not listen, and that a line takes to the screen.
const LISTENS_MS: u64 = 25_000;
const READS_MS: u64 = 8_000;

fn agent(number: u128) -> AgentId {
    AgentId::from_parts(1, number)
}

/// How often each thing happened, over all runs.
#[derive(Debug, Default)]
struct Seen {
    /// Yeses that were taken there, and those that were not.
    allowed: Cell<u32>,
    refused: Cell<u32>,
    /// Yeses that an agent heard, and those of them that were a no by then.
    heard: Cell<u32>,
    late: Cell<u32>,
    turned_off: Cell<u32>,
    ended: Cell<u32>,
    ran_out: Cell<u32>,
    left: Cell<u32>,
}

impl Seen {
    fn is_enough(&self) {
        let Self { allowed, refused, heard, late, turned_off, ended, ran_out, left } = self;
        let [allowed, refused, heard, late, turned_off, ended, ran_out, left] =
            [allowed, refused, heard, late, turned_off, ended, ran_out, left].map(Cell::get);
        let people = turned_off > 80 && ended > 30 && ran_out > 30;
        let yeses = allowed > 400 && refused > 50 && heard > 400 && late > 5;
        assert!(people && yeses && left > 5, "{self:?}");
    }
}

fn count(times: &Cell<u32>) {
    times.set(times.get() + 1);
}

/// What happens at the other computer.
#[derive(Default)]
struct There {
    /// Whether each agent that has not ended was told last that the mode covers it.
    heard: BTreeMap<AgentId, bool>,
    /// What can be read on the screen, and for which agent alone.
    read: BTreeMap<BypassId, Option<AgentId>>,
    /// The lines that are not there yet, and when each will be.
    lines: BTreeMap<BypassId, (Instant, Option<AgentId>)>,
    gone: BTreeSet<BypassId>,
    /// How many yeses the agents heard, and how many of them were a no by then.
    yeses: u32,
    late: u32,
}

impl There {
    /// These are on now. Each that is new `comes` to the screen some time later.
    fn shows(&mut self, now: Vec<Shown>, mut comes: impl FnMut() -> Instant) {
        let now = now.into_iter().map(|one| (one.id, one.agent.map(|(agent, _)| agent)));
        let now: BTreeMap<_, _> = now.collect();
        self.gone.extend(self.read.extract_if(.., |id, _| !now.contains_key(id)).map(|one| one.0));
        self.gone.extend(self.lines.extract_if(.., |id, _| !now.contains_key(id)).map(|one| one.0));
        for (id, only) in now {
            assert!(!self.gone.contains(&id), "one came back");
            let line = self.lines.get(&id).map(|(_, only)| only);
            if let Some(shown) = self.read.get(&id).or(line) {
                assert_eq!(*shown, only, "it is for others than before");
            } else {
                self.lines.insert(id, (comes(), only));
            }
        }
    }

    /// The next line, and when it is there.
    fn next(&self) -> Option<(Instant, BypassId)> {
        self.lines.iter().map(|(id, (comes, _))| (*comes, *id)).min()
    }

    /// Whoever sits there can read this one.
    fn stands(&mut self, id: BypassId) {
        let (_, only) = self.lines.remove(&id).unwrap();
        self.read.insert(id, only);
    }

    /// Whether it says on the screen that everything is allowed to this agent.
    fn covers(&self, agent: AgentId) -> bool {
        self.read.values().any(|only| only.is_none_or(|only| only == agent))
    }

    /// An agent hears an answer, perhaps long after somebody gave it.
    fn answers(&mut self, agent: AgentId, allowed: Option<WantCovers>) {
        self.yeses += 1;
        if let Some(calls) = allowed {
            // Never for more than one call, whatever it could be for.
            assert_eq!(calls, WantCovers::ThisCall);
            assert!(self.heard[&agent] && self.covers(agent), "a yes by a mode that is over");
        } else {
            self.late += 1;
        }
    }
}

/// Plays agents that want one thing after the other by the mode, and wait for each for a while.
/// Every other one ends at some time.
struct Asker {
    there: Arc<Mutex<There>>,
    seed: u64,
}

impl SessionStarter for Asker {
    fn offers(&self) -> Vec<RouteOffer> {
        vec![RouteOffer { route: Route::CLAUDE, version: None }]
    }

    fn run(&self, start: StartAgent, mut session: Session) -> Running {
        let there = Arc::clone(&self.there);
        // Each agent has another task, and so does something else.
        let mut draw = Draw(self.seed * 100 + u64::try_from(start.task.len()).unwrap());
        Box::pin(async move {
            session.report(AgentEvent::Started { model: None, folder: None });
            let mut covered = session.covered() != Covered::No;
            let works = Duration::from_millis(draw.below(BUSY.as_secs() * 1000));
            let ends = (draw.below(2) == 0).then(|| Instant::now() + works);
            // What it waits for, and until when it does that or something else.
            let (mut open, mut until) = (None, Instant::now());
            loop {
                there.lock().unwrap().heard.insert(start.agent, covered);
                let rests = Duration::from_millis(draw.below(40_000));
                match timeout_at(until, session.next()).await {
                    Ok(Some(Told::Mode(now))) => {
                        assert_ne!(covered, now != Covered::No, "it heard the same twice");
                        covered = !covered;
                    }
                    Ok(Some(Told::Permit { request, allowed, by, .. })) => {
                        assert_eq!((Some(request), by), (open.take(), PermitBy::Bypass));
                        there.lock().unwrap().answers(start.agent, allowed);
                        until = Instant::now() + rests;
                    }
                    Ok(None) => return AgentEnd::Exited,
                    Ok(told) => panic!("{told:?}"),
                    Err(_) if ends.is_some_and(|ends| ends <= Instant::now()) => {
                        there.lock().unwrap().heard.remove(&start.agent);
                        return AgentEnd::Exited;
                    }
                    Err(_) => {
                        if let Some(request) = open {
                            // If somebody answered it just before, it hears so next.
                            if session.give_up(request, PermitEnd::Expired) {
                                open = None;
                            }
                            until = Instant::now() + rests;
                        } else {
                            let waits_s = 5 + u32::try_from(draw.below(60)).unwrap();
                            open = Some(session.want(want(waits_s)).unwrap());
                            until = Instant::now() + waits_s * SECOND;
                            if draw.below(2) == 0 {
                                // Its program does something else first, and hears nothing.
                                sleep(Duration::from_millis(draw.below(LISTENS_MS))).await;
                            }
                        }
                    }
                }
            }
        })
    }
}

fn want(waits_s: u32) -> Want {
    Want {
        tool: Untrusted::new("Bash".to_owned()),
        folder: Untrusted::new("/work".to_owned()),
        shows: Vec::new(),
        needs: vec![WantNeed::Bypass],
        covers: WantCovers::SameCall,
        why: Vec::new(),
        waits_s,
    }
}

/// The home, and what the user there does.
struct AtHome<'a> {
    permits: Permits,
    machine: MachineId,
    /// What is on: for which agents, and until when.
    on: RefCell<BTreeMap<BypassId, (BypassCovers, Option<Instant>)>>,
    /// Nobody does anything more.
    quiet: &'a Cell<bool>,
    seen: &'a Seen,
}

impl AtHome<'_> {
    /// Takes off what is over, here or there.
    fn tidy(&self) {
        self.on.borrow_mut().retain(|id, (_, until)| {
            let over = until.is_some_and(|until| until <= Instant::now());
            if over {
                count(&self.seen.ran_out);
            }
            !over && self.permits.shown(&self.machine, *id) != Shows::No
        });
    }

    /// All that is on, with the seconds that are left.
    fn is_on(&self) -> Vec<Bypass> {
        let after = |until: Instant| {
            let left = until.duration_since(Instant::now()).as_secs() + 1;
            BypassEnds::After { seconds: u32::try_from(left).unwrap() }
        };
        let on = self.on.borrow();
        let on = on.iter().map(|(&id, &(covers, until))| {
            let ends = until.map_or(BypassEnds::TurnedOff, after);
            Bypass { id, covers, ends }
        });
        on.collect()
    }

    /// Turns it on and off, until all is quiet.
    async fn turns(&self, mut draw: Draw) {
        let mut number = 0;
        while !self.quiet.get() {
            self.tidy();
            let many = self.on.borrow().len() as u64;
            if draw.below(3) < many {
                let off = usize::try_from(draw.below(many)).unwrap();
                let id = *self.on.borrow().keys().nth(off).unwrap();
                self.on.borrow_mut().remove(&id);
                count(&self.seen.turned_off);
            } else {
                let agent = agent(1 + u128::from(draw.below(3)));
                let alone = draw.below(2) == 0;
                let covers = if alone { BypassCovers::One { agent } } else { BypassCovers::All };
                let time = Duration::from_millis(1 + draw.below(LONGEST_S * 1000));
                let until = (draw.below(3) > 0).then(|| Instant::now() + time);
                number += 1;
                self.on.borrow_mut().insert(BypassId::from_parts(1, number), (covers, until));
            }
            self.permits.mode(&self.machine, self.is_on());
            sleep(Duration::from_millis(draw.below(60_000))).await;
        }
    }

    /// Whether the mode is shown there for this agent.
    fn covers(&self, agent: AgentId) -> bool {
        let shown = |id| self.permits.shown(&self.machine, id) == Shows::Yes;
        let covers = [BypassCovers::All, BypassCovers::One { agent }];
        self.on.borrow().iter().any(|(id, (of, _))| covers.contains(of) && shown(*id))
    }

    /// Answers whatever is open by the mode, where it is shown, and now and then where it is not.
    async fn answers(&self, mut draw: Draw) {
        loop {
            sleep(Duration::from_millis(draw.below(3000))).await;
            for request in self.permits.open() {
                if !self.covers(request.agent) && draw.below(60) > 0 {
                    continue;
                }
                let (yes, by) = (PermitAnswer::AllowOnce, PermitBy::Bypass);
                match self.permits.settle(&request, yes, by, None).await {
                    Ok(_) => count(&self.seen.allowed),
                    Err(MeshError::Refused(refusal)) if refusal.code == NO_MODE => {
                        count(&self.seen.refused);
                    }
                    Err(MeshError::Refused(refusal)) => assert_eq!(refusal.code, NOT_OPEN),
                    Err(error) => assert!(error.may_pass(), "{error}"),
                }
            }
        }
    }
}

/// Shows what is on at the other computer, each a while after it is on, and now and then ends one.
async fn sits_there(
    mut modes: Modes,
    mut draw: Draw,
    quiet: &Cell<bool>,
    seen: &Seen,
    there: &Mutex<There>,
) {
    loop {
        let bored = sleep(Duration::from_millis(draw.below(90_000)));
        let next = there.lock().unwrap().next();
        let line = async {
            let Some((comes, id)) = next else { return pending().await };
            sleep_until(comes).await;
            id
        };
        tokio::select! {
            () = modes.changed() => {
                let comes = || Instant::now() + Duration::from_millis(draw.below(READS_MS));
                there.lock().unwrap().shows(modes.now(), comes);
            }
            id = line => {
                there.lock().unwrap().stands(id);
                modes.stands(id);
            }
            () = bored, if !quiet.get() => {
                let at = usize::try_from(draw.below(3)).unwrap();
                if let Some(one) = modes.now().get(at) {
                    modes.end(one.id);
                    count(&seen.ended);
                }
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_two_say_the_same_once_all_is_quiet_whatever_was_lost_on_the_way() {
    let seen = Seen::default();
    for seed in 0..12 {
        let mut draw = Draw(seed);
        let (one, two, bad, listener) = two(&mut draw);
        let machine = two.machine().clone();
        let dials = || Box::new(Dials(Arc::clone(&bad)));
        let there = Arc::<Mutex<There>>::default();
        let host = || {
            let asker = Asker { there: Arc::clone(&there), seed };
            Host::new(Box::new(asker), Arc::new(ManualClock::new(WallTime(5))))
        };
        let (home, serves) = node(one, host(), dials(), Draw(draw.next()));
        let (other, works) = node(two, host(), dials(), Draw(draw.next()));
        let (modes, permits) = (other.modes().unwrap(), home.permits(true).unwrap());
        let quiet = Cell::new(false);
        let on = RefCell::default();
        let user = AtHome { permits, machine: machine.clone(), on, quiet: &quiet, seen: &seen };
        let home = Carried(home);
        let same = |when: &str| {
            let there = there.lock().unwrap();
            let running = user.permits.agents().into_iter().map(|one| one.agent);
            let agents: BTreeMap<_, _> =
                running.map(|agent| (agent, there.covers(agent))).collect();
            // Those that home knows of are those that run there.
            assert_eq!(there.heard, agents, "seed {seed}, {when}: what the agents know");
            agents.len()
        };
        let runs = async {
            while home.machines().await.unwrap()[0].id.is_none() {
                sleep(SECOND).await;
            }
            for number in 1..=AGENTS {
                let start = StartAgent {
                    agent: agent(number),
                    route: Route::CLAUDE,
                    label: "fixer".to_owned(),
                    folder: "~/work".to_owned(),
                    model: None,
                    task: "x".repeat(usize::try_from(number).unwrap()),
                };
                insist(|| home.start(&machine, start.clone())).await;
            }
            let people = async {
                tokio::join!(user.turns(Draw(draw.next())), user.answers(Draw(draw.next())));
            };
            let time = async {
                sleep(BUSY).await;
                quiet.set(true);
                bad.lock().unwrap().mend();
                sleep(QUIET).await;
            };
            tokio::select! { () = people => {}, () = time => {} }

            user.tidy();
            let here: Vec<_> = user.on.borrow().keys().copied().collect();
            let shown: Vec<_> = there.lock().unwrap().read.keys().copied().collect();
            assert_eq!(here, shown, "seed {seed}: on at home, and shown there");
            let knows = |id| user.permits.shown(&machine, id);
            assert!(here.iter().all(|id| knows(*id) == Shows::Yes), "seed {seed}: home knows");
            let left = AGENTS - same("some are on") as u128;
            seen.left.set(seen.left.get() + u32::try_from(left).unwrap());
            user.permits.mode(&machine, Vec::new());
            sleep(Duration::from_millis(LISTENS_MS)).await;
            assert!(there.lock().unwrap().read.is_empty(), "seed {seed}: off is off");
            same("all are off");
        };
        tokio::select! {
            () = runs => {}
            () = sits_there(modes, Draw(seed + 1000), &quiet, &seen, &there) => {}
            ((), ()) = async {
                tokio::join!(serves.run(Some(listener), pending()), works.run(None, pending()))
            } => panic!("a node ended"),
        }
        let There { yeses, late, .. } = *there.lock().unwrap();
        seen.heard.set(seen.heard.get() + yeses);
        seen.late.set(seen.late.get() + late);
    }
    seen.is_enough();
}
