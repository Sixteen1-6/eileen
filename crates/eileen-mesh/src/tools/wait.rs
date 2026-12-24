//! `mesh_wait`: waits for several agents, on several computers, until one needs its caller.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, Untrusted};
use eileen_contracts::mesh::{Agent, AgentList};
use eileen_contracts::tools::mesh::{
    MeshAgent, MeshAway, MeshRecap, MeshWait, MeshWaitOutput, WAIT_MOST_AGENTS, WAIT_MOST_S,
    WAIT_USUAL_S,
};
use tokio::time::{Instant, sleep_until, timeout_at};

use super::find::Machines;
use super::fit::{halves, name, shares, written};
use super::list::{Rooms, WHY_ROOM, shown};
use super::recap::Story;
use super::together::{Asked, all, first};
use super::trouble::Trouble;
use super::{Found, MeshTools, ask, spec};
use crate::agents::NO_AGENT;
use crate::backend::{MeshError, needs_somebody};
use crate::node::MachineId;

/// How long finding the agents takes at most.
const FIND: Duration = Duration::from_secs(4);
/// How long the look at every agent takes at most once the wait is over, and then their recaps.
/// Each has its own time, so that a computer that keeps silent costs the others nothing.
const LOOK: Duration = Duration::from_secs(5);
const RECAPS: Duration = Duration::from_secs(5);
/// How soon to look again for an agent that may be on a computer that is away.
const AGAIN: Duration = Duration::from_secs(10);
/// How many agents are shown with all that is usual. Of more, each is shown shorter.
const FEW: usize = 4;

impl MeshTools {
    pub(super) async fn wait(&self, args: MeshWait) -> Result<MeshWaitOutput, Trouble> {
        let agents = named_once(args.agents)?;
        let within = args.within_s.unwrap_or(WAIT_USUAL_S).min(WAIT_MOST_S);
        let ends = Instant::now() + Duration::from_secs(within.into());
        loop {
            let by = Instant::now() + FIND;
            let machines = self.machines(by).await?;
            let found = self.find(&machines, &agents, by).await?;
            if self.wait_for(&found, ends).await {
                return Ok(self.sorted(&machines, &agents, found).await);
            }
        }
    }

    /// Waits for those that were found, until `ends` or until it is time to look for the others
    /// again. Says whether the wait is over. An agent that is ready ends it, and one that is lost,
    /// since its caller waits for nothing. Whatever else goes wrong may pass, or concerns only one
    /// of several, so it is told once the wait is over.
    async fn wait_for(&self, found: &Found, ends: Instant) -> bool {
        if !found.nowhere.is_empty() && found.unasked.is_empty() {
            // Every computer was asked, so these are lost.
            return true;
        }
        let now = Instant::now();
        // The next look takes a while too, and is to be over before the wait is.
        let looks_again = !found.nowhere.is_empty() && now + AGAIN + FIND < ends;
        let until = if looks_again { now + AGAIN } else { ends };
        let within = until.saturating_duration_since(now);
        let waits = found.on.iter().map(|(agent, on)| self.backend.wait(on, *agent, within));
        let one_needs_its_caller = first(waits.collect(), |answer| match answer {
            Ok(agent) => needs_somebody(agent),
            Err(error) => is_lost(error),
        });
        if timeout_at(until, one_needs_its_caller).await == Ok(true) {
            return true;
        }
        if looks_again {
            sleep_until(until).await;
        }
        !looks_again
    }

    /// Looks at every agent once, and gives each its place in the answer.
    async fn sorted(
        &self,
        machines: &Machines,
        agents: &[AgentId],
        found: Found,
    ) -> MeshWaitOutput {
        let rooms = if agents.len() > FEW { Rooms::MANY } else { Rooms::FEW };
        let on: BTreeMap<_, _> = found.on.iter().map(|(agent, on)| (*agent, on)).collect();
        let lists = self.lists_of(on.values().copied().collect(), Instant::now() + LOOK).await;
        let now = self.clock.wall();
        let mut out = MeshWaitOutput {
            ready: Vec::new(),
            working: Vec::new(),
            away: Vec::new(),
            lost: Vec::new(),
        };
        let mut ready = Vec::new();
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
                    Some(one) => out.working.push(shown(machines, machine, one, now, rooms)),
                    None => out.lost.push(agent),
                },
                Some(Err(error)) if !is_lost(error) => {
                    out.away.push(away(machines, machine, agent, error));
                }
                Some(Err(_)) | None => out.lost.push(agent),
            }
        }
        let stories = self.stories(&ready, Instant::now() + RECAPS).await;
        let shows = |(machine, one): (&MachineId, &Agent), story: Result<Story, MeshError>| {
            // It is ready all the same, so its caller hears of it.
            let story = story.unwrap_or_else(|_| Story::unread(one.clone()));
            (shown(machines, machine, &story.agent, now, rooms), story)
        };
        let told = ready.into_iter().zip(stories).map(|(agent, story)| shows(agent, story));
        let left = halves(spec::WAIT).saturating_sub(written(&out));
        out.ready = recaps(told.collect(), left);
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
            let story = self.reader(machine, agent.id).latest(agent.last);
            asked.push(Box::pin(ask(by, Box::pin(story))));
        }
        all(asked).await
    }
}

/// A recap of each, together within `most`: whole where they fit, and else those that have most to
/// tell are shorter.
fn recaps(told: Vec<(MeshAgent, Story)>, most: usize) -> Vec<MeshRecap> {
    let whole = |(agent, story): &(MeshAgent, Story)| {
        let recap = story.recap(agent.clone(), halves(spec::RECAP));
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
                if wants <= room { recap } else { story.recap(agent, room.saturating_sub(1)) }
            },
        )
        .collect()
}

/// Whether nothing brings the agent back that was asked for.
fn is_lost(error: &MeshError) -> bool {
    match error {
        MeshError::NoMachine => true,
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
    if once.is_empty() || once.len() > WAIT_MOST_AGENTS {
        let text = format!("name 1 to {WAIT_MOST_AGENTS} agents");
        return Err(Trouble::Arguments(text));
    }
    Ok(once)
}

fn away(machines: &Machines, machine: &MachineId, agent: AgentId, error: &MeshError) -> MeshAway {
    let why = Untrusted::new(name(&error.to_string(), WHY_ROOM));
    MeshAway { agent, machine: Some(machines.name_of(machine)), why }
}

/// An agent that no computer that could be asked has.
fn maybe_away(agent: AgentId, unasked: &[String]) -> MeshAway {
    let why = format!("it may be on one that cannot be asked now: {}", unasked.join(", "));
    MeshAway { agent, machine: None, why: Untrusted::new(name(&why, WHY_ROOM)) }
}
