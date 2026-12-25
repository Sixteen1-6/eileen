//! `mesh_wait`: waits for several agents, on several computers, until one needs its caller, or the
//! person.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, Untrusted, WallTime};
use eileen_contracts::mesh::{Agent, AgentEntry, AgentList};
use eileen_contracts::tools::mesh::{
    MeshAgent, MeshAway, MeshNeed, MeshRecap, MeshWait, MeshWaitOutput, WAIT_MOST_AGENTS,
    WAIT_MOST_S, WAIT_USUAL_S,
};
use tokio::time::{Instant, sleep, sleep_until, timeout_at};

use super::find::Machines;
use super::fit::{halves, name, quoted, several, shares, written};
use super::list::{Rooms, WHY_ROOM, shown};
use super::needs::{Heard, WANT_ROOM, WANT_ROOM_AMONG_MANY, want};
use super::recap::Story;
use super::together::{Asked, all, first};
use super::trouble::Trouble;
use super::{Found, MeshTools, ask, spec};
use crate::agents::NO_AGENT;
use crate::backend::{MeshError, needs_or_wants, needs_somebody, wants_since};
use crate::node::MachineId;

/// How long finding the agents takes at most.
const FIND: Duration = Duration::from_secs(4);
/// How long the look at every agent takes at most once the wait is over, and then their recaps and
/// what they want. Each has its own time, so that a computer that keeps silent costs the others
/// nothing.
const LOOK: Duration = Duration::from_secs(5);
const RECAPS: Duration = Duration::from_secs(5);
/// How soon to look again for an agent that may be on a computer that is away, or at one that could
/// not be read.
const AGAIN: Duration = Duration::from_secs(10);
/// How long an agent waits for a permission at least before its caller hears of it. A rule or a mode
/// of the person's own answers some requests at once, and those are nothing to tell them.
const AT_ONCE: Duration = Duration::from_secs(2);
/// The most room for each computer that an agent may be on.
const NAME_ROOM: usize = 60;
/// How many agents are shown with all that is usual. Of more, each is shown shorter.
const FEW: usize = 4;

/// The agents that end a wait, each as it was then, or none when it was lost.
type Seen = BTreeMap<AgentId, Option<Agent>>;

impl MeshTools {
    /// Ends with the first agent that is ready or lost, or that newly waits for a permission, and
    /// else when its time is over.
    pub(super) async fn wait(&self, args: MeshWait) -> Result<MeshWaitOutput, Trouble> {
        let agents = named_once(args.agents)?;
        let within = args.within_s.unwrap_or(WAIT_USUAL_S).min(WAIT_MOST_S);
        let ends = Instant::now() + Duration::from_secs(within.into());
        // As it is now: of two waits side by side, each tells its own caller.
        let heard = self.heard().clone();
        loop {
            let by = Instant::now() + FIND;
            let machines = self.machines(by).await?;
            let found = self.find(&machines, &agents, by).await?;
            let Some(seen) = self.wait_for(&found, &heard, ends).await else { continue };
            let permissions = only_permissions(&seen);
            if permissions {
                sleep_until(ends.min(Instant::now() + AT_ONCE)).await;
            }
            let told = self.sorted(&machines, &agents, &heard, found, &seen).await;
            if tells(&told) || Instant::now() >= ends {
                self.heard().add(&told);
                return Ok(told);
            }
            if !permissions {
                // Whoever was ready was given more to do since.
                sleep_until(ends.min(Instant::now() + AGAIN)).await;
            }
        }
    }

    fn heard(&self) -> MutexGuard<'_, Heard> {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for those that were found. Gives those that end the wait, or none once it is over at
    /// `ends`, and nothing when it is time to look for the others again.
    async fn wait_for(&self, found: &Found, heard: &Heard, ends: Instant) -> Option<Seen> {
        if !found.nowhere.is_empty() && found.unasked.is_empty() {
            // Every computer was asked, so these are lost.
            return Some(Seen::new());
        }
        let now = Instant::now();
        // The next look takes a while too, and is to be over before the wait is.
        let looks_again = !found.nowhere.is_empty() && now + AGAIN + FIND < ends;
        let until = if looks_again { now + AGAIN } else { ends };
        let mut waits: Vec<Asked<'_, _>> = Vec::new();
        for (agent, on) in &found.on {
            waits.push(Box::pin(self.wait_for_one(on, *agent, heard.of(*agent), until)));
        }
        match timeout_at(until, first(waits)).await {
            Ok(seen) => Some(seen.into_iter().collect()),
            Err(_) => (!looks_again).then(Seen::new),
        }
    }

    /// Waits until an agent is ready, or wants a permission it did not by its entry `heard`, or is
    /// lost, since its caller waits for nothing then. Whatever else goes wrong may pass, so it looks
    /// again until it is given up at `until`.
    async fn wait_for_one(
        &self,
        on: &MachineId,
        agent: AgentId,
        heard: u64,
        until: Instant,
    ) -> (AgentId, Option<Agent>) {
        let tells = |one: &Agent| needs_somebody(one) || wants_since(one, heard);
        loop {
            let within = until.saturating_duration_since(Instant::now());
            match needs_or_wants(&*self.backend, on, agent, heard, within).await {
                Ok(one) if tells(&one) => return (agent, Some(one)),
                Err(error) if is_lost(&error) => return (agent, None),
                Ok(_) | Err(_) => sleep(AGAIN).await,
            }
        }
    }

    /// Looks at every agent once, and gives each its place in the answer.
    async fn sorted(
        &self,
        machines: &Machines,
        agents: &[AgentId],
        heard: &Heard,
        found: Found,
        seen: &Seen,
    ) -> MeshWaitOutput {
        let many = agents.len() > FEW;
        let rooms = if many { Rooms::MANY } else { Rooms::FEW };
        let on: BTreeMap<_, _> = found.on.iter().map(|(agent, on)| (*agent, on)).collect();
        let lists = self.lists_of(on.values().copied().collect(), Instant::now() + LOOK).await;
        let now = self.clock.wall();
        let mut out = MeshWaitOutput {
            ready: Vec::new(),
            needs_permission: Vec::new(),
            working: Vec::new(),
            away: Vec::new(),
            lost: Vec::new(),
        };
        let (mut ready, mut needs) = (Vec::new(), Vec::new());
        for &agent in agents {
            let Some(&machine) = on.get(&agent) else {
                if found.unasked.is_empty() {
                    out.lost.push(agent);
                } else {
                    out.away.push(maybe_away(agent, &found.unasked));
                }
                continue;
            };
            match lists.get(machine) {
                Some(Ok(list)) => match list.agents.iter().find(|one| one.id == agent) {
                    Some(one) if needs_somebody(one) => ready.push((machine, one)),
                    Some(one) if wants_since(one, heard.of(agent)) => needs.push((machine, one)),
                    Some(one) => out.working.push(shown(machines, machine, one, now, rooms)),
                    None => out.lost.push(agent),
                },
                // What ended the wait still holds, as far as is known.
                Some(Err(error)) if !is_lost(error) => match seen.get(&agent) {
                    Some(Some(one)) if needs_somebody(one) => ready.push((machine, one)),
                    Some(Some(one)) => needs.push((machine, one)),
                    Some(None) => out.lost.push(agent),
                    None => out.away.push(away(machines, machine, agent, error)),
                },
                Some(Err(_)) | None => out.lost.push(agent),
            }
        }
        let by = Instant::now() + RECAPS;
        // A computer reads out a few things at a time, and what the person is asked for comes first.
        let (wants, stories) = tokio::join!(self.wants(&needs, by), self.stories(&ready, by));
        let most = if many { WANT_ROOM_AMONG_MANY } else { WANT_ROOM };
        for ((machine, one), wanted) in needs.into_iter().zip(wants) {
            let agent = shown(machines, machine, one, now, rooms);
            match wanted {
                Ok(Some(entry)) => {
                    let wants = want(&entry, now, most);
                    out.needs_permission.push(MeshNeed { agent, wants });
                }
                // It was answered since.
                Ok(None) => out.working.push(agent),
                Err(_) => out.needs_permission.push(MeshNeed { agent, wants: None }),
            }
        }
        let shows = |(machine, one): (&MachineId, &Agent), story: Result<Story, MeshError>| {
            // It is ready all the same, so its caller hears of it.
            let story = story.unwrap_or_else(|_| Story::unread(one.clone()));
            (shown(machines, machine, &story.agent, now, rooms), story)
        };
        let told = ready.into_iter().zip(stories).map(|(agent, story)| shows(agent, story));
        let left = halves(spec::WAIT).saturating_sub(written(&out));
        out.ready = recaps(told.collect(), now, left);
        out
    }

    /// The agents of each of `machines`.
    async fn lists_of<'a>(
        &self,
        machines: BTreeSet<&'a MachineId>,
        by: Instant,
    ) -> BTreeMap<&'a MachineId, Result<AgentList, MeshError>> {
        let mut asked: Vec<Asked<'_, _>> = Vec::new();
        for machine in machines {
            let list = self.backend.agents(machine);
            asked.push(Box::pin(async move { (machine, ask(by, list).await) }));
        }
        all(asked).await.into_iter().collect()
    }

    /// What each of `agents` did since it was last told something.
    async fn stories(
        &self,
        agents: &[(&MachineId, &Agent)],
        by: Instant,
    ) -> Vec<Result<Story, MeshError>> {
        let mut asked: Vec<Asked<'_, _>> = Vec::new();
        for (machine, agent) in agents {
            asked.push(Box::pin(self.reader(machine, agent.id).latest(agent.last, by)));
        }
        all(asked).await
    }

    /// The entry in which each of `agents` says what it wants, while it still waits for that.
    async fn wants(
        &self,
        agents: &[(&MachineId, &Agent)],
        by: Instant,
    ) -> Vec<Result<Option<AgentEntry>, MeshError>> {
        let mut asked: Vec<Asked<'_, _>> = Vec::new();
        for (machine, agent) in agents {
            let wanted = self.reader(machine, agent.id).wanted(agent.wants);
            asked.push(Box::pin(ask(by, Box::pin(wanted))));
        }
        all(asked).await
    }
}

/// Whether agents ended a wait that do nothing but wait for a permission.
fn only_permissions(seen: &Seen) -> bool {
    let wants = |one: &Option<Agent>| one.as_ref().is_some_and(|one| !needs_somebody(one));
    !seen.is_empty() && seen.values().all(wants)
}

/// Whether an answer says anything that its caller has to hear at once.
const fn tells(told: &MeshWaitOutput) -> bool {
    let MeshWaitOutput { ready, needs_permission, working: _, away: _, lost } = told;
    !(ready.is_empty() && needs_permission.is_empty() && lost.is_empty())
}

/// A recap of each, together within `most`: whole where they fit, and else those that have most to
/// tell are shorter.
fn recaps(told: Vec<(MeshAgent, Story)>, now: WallTime, most: usize) -> Vec<MeshRecap> {
    let whole = |(agent, story): &(MeshAgent, Story)| {
        let recap = story.recap(agent.clone(), now, halves(spec::RECAP));
        // With the comma after it.
        (written(&recap) + 1, recap)
    };
    let (wants, recaps): (Vec<_>, Vec<_>) = told.iter().map(whole).unzip();
    let rooms = shares(&wants, most);
    told.into_iter()
        .zip(recaps)
        .zip(wants.into_iter().zip(rooms))
        .map(
            |(((agent, story), recap), (wants, room))| {
                if wants <= room { recap } else { story.recap(agent, now, room.saturating_sub(1)) }
            },
        )
        .collect()
}

/// Whether nothing brings the agent back that was asked for. It ends with the Eileen that ran it.
pub(super) fn is_lost(error: &MeshError) -> bool {
    match error {
        MeshError::NoMachine | MeshError::Restarted => true,
        MeshError::Refused(refusal) => refusal.code == NO_AGENT,
        MeshError::Away(_) | MeshError::NoAnswer | MeshError::Unreadable => false,
    }
}

/// The agents to wait for, each once.
fn named_once(agents: Vec<AgentId>) -> Result<Vec<AgentId>, Trouble> {
    let mut once: Vec<AgentId> = Vec::new();
    for agent in agents {
        if !once.contains(&agent) {
            once.push(agent);
        }
        if once.len() > WAIT_MOST_AGENTS {
            break;
        }
    }
    let so_many = (1..=WAIT_MOST_AGENTS).contains(&once.len());
    if so_many { Ok(once) } else { Err(Trouble::HowMany) }
}

fn away(machines: &Machines, machine: &MachineId, agent: AgentId, error: &MeshError) -> MeshAway {
    let why = Untrusted::new(name(&error.to_string(), WHY_ROOM));
    MeshAway { agent, machine: Some(machines.name_of(machine)), why }
}

/// An agent that no computer that could be asked has.
fn maybe_away(agent: AgentId, unasked: &[String]) -> MeshAway {
    const SAYS: &str = "it may be on one that cannot be asked now: ";
    let unasked: Vec<_> = unasked.iter().map(|name| quoted(name, NAME_ROOM)).collect();
    let why = SAYS.to_owned() + &several(&unasked, WHY_ROOM - SAYS.len());
    MeshAway { agent, machine: None, why: Untrusted::new(why) }
}
