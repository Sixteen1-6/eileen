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
use super::fit::{halves, quoted, several, shares, written};
use super::list::{Rooms, WHY_ROOM, seconds_since, shown};
use super::needs::{Heard, KNOWN_FOR, WANT_ROOM, WANT_ROOM_AMONG_MANY, want};
use super::read::Wanted;
use super::recap::Story;
use super::together::{Asked, all, first};
use super::trouble::{Trouble, in_short};
use super::{Found, MeshTools, ask, spec};
use crate::agents::NO_AGENT;
use crate::backend::{MeshError, needs_or_wants, needs_somebody, new_want};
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

/// The agents that ended a wait.
#[derive(Default)]
struct Seen {
    /// Each as it was then, or none when it was lost.
    agents: BTreeMap<AgentId, Option<Agent>>,
    /// Whether that was [`AT_ONCE`] ago.
    stood: bool,
}

/// What a look at every agent gave.
#[derive(Default)]
struct Sorted {
    out: MeshWaitOutput,
    /// What agents want that its caller knows of then, each with the number of its entry.
    told: Vec<(AgentId, u64)>,
    /// The same of those that could not be read for now.
    unread: Vec<(AgentId, u64)>,
}

impl MeshTools {
    /// Ends with the first agent that is ready or lost, or that newly waits for a permission, and
    /// else when its time is over.
    pub(super) async fn wait(&self, args: MeshWait) -> Result<MeshWaitOutput, Trouble> {
        let agents = named_once(args.agents)?;
        let within = args.within_s.unwrap_or(WAIT_USUAL_S).min(WAIT_MOST_S);
        let ends = Instant::now() + Duration::from_secs(within.into());
        // As it is now: of two waits side by side, each tells its own caller.
        let heard = self.heard().clone();
        // The same, with what ends no wait for a while because it could not be read.
        let mut passed = heard.clone();
        loop {
            let by = Instant::now() + FIND;
            let machines = self.machines(by).await?;
            let found = self.find(&machines, &agents, by).await?;
            let Some(mut seen) = self.wait_for(&found, &passed, ends).await else { continue };
            let permissions = seen.only_want();
            if permissions {
                let stood = Instant::now() + AT_ONCE;
                sleep_until(ends.min(stood)).await;
                seen.stood = stood <= ends;
            }
            let sorted = self.sorted(&machines, &agents, &heard, found, &seen).await;
            if sorted.tells() || Instant::now() >= ends {
                for (agent, want) in sorted.told {
                    self.heard().add(agent, want, KNOWN_FOR);
                }
                return Ok(sorted.out);
            }
            for (agent, want) in sorted.unread {
                passed.add(agent, want, AGAIN);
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
    /// `ends`, and nothing when it is time to look again: for the others, or because what is `heard`
    /// of an agent is news again.
    async fn wait_for(&self, found: &Found, heard: &Heard, ends: Instant) -> Option<Seen> {
        if !found.nowhere.is_empty() && found.unasked.is_empty() {
            // Every computer was asked, so these are lost.
            return Some(Seen::default());
        }
        let away = (!found.nowhere.is_empty()).then(|| Instant::now() + AGAIN);
        let again = found.on.iter().filter_map(|(agent, _)| heard.until(*agent)).chain(away);
        // The next look takes a while too, and is to be over before the wait is.
        let until = again.filter(|again| *again + FIND < ends).fold(ends, Ord::min);
        let mut waits: Vec<Asked<'_, _>> = Vec::new();
        for (agent, on) in &found.on {
            waits.push(Box::pin(self.wait_for_one(on, *agent, heard.of(*agent), until)));
        }
        match timeout_at(until, first(waits)).await {
            Ok(seen) => Some(Seen { agents: seen.into_iter().collect(), stood: false }),
            Err(_) => (until == ends).then(Seen::default),
        }
    }

    /// Waits until an agent is ready, or wants something newer than what is `known` by its number,
    /// or is lost, since its caller waits for nothing then. Whatever else goes wrong may pass, so it
    /// looks again until it is given up at `until`.
    async fn wait_for_one(
        &self,
        on: &MachineId,
        agent: AgentId,
        known: u64,
        until: Instant,
    ) -> (AgentId, Option<Agent>) {
        let tells = |one: &Agent| needs_somebody(one) || new_want(one, known).is_some();
        loop {
            let within = until.saturating_duration_since(Instant::now());
            match needs_or_wants(&*self.backend, on, agent, known, within).await {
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
    ) -> Sorted {
        let (rooms, room) = if agents.len() > FEW {
            (Rooms::MANY, WANT_ROOM_AMONG_MANY)
        } else {
            (Rooms::FEW, WANT_ROOM)
        };
        let on: BTreeMap<_, _> = found.on.iter().map(|(agent, on)| (*agent, on)).collect();
        let lists = self.lists_of(on.values().copied().collect(), Instant::now() + LOOK).await;
        let now = self.clock.wall();
        let mut sorted = Sorted::default();
        let out = &mut sorted.out;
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
            match seen.latest(agent, lists.get(machine)) {
                Err(error) => out.away.push(away(machines, machine, agent, error)),
                Ok(None) => out.lost.push(agent),
                Ok(Some(one)) if needs_somebody(one) => ready.push((machine, one)),
                Ok(Some(one)) => match new_want(one, heard.of(agent)) {
                    Some(want) => needs.push((machine, one, want)),
                    None => out.working.push(shown(machines, machine, one, now, rooms)),
                },
            }
        }
        let by = Instant::now() + RECAPS;
        // A computer reads out a few things at a time, and what the person is asked for comes first.
        let (wants, stories) = tokio::join!(self.wants(&needs, by), self.stories(&ready, by));
        for ((machine, one, number), wanted) in needs.into_iter().zip(wants) {
            let shown = |one| shown(machines, machine, one, now, rooms);
            let (wants, known) = match wanted {
                Ok(Wanted::Open(entry)) if seen.stands(one.id, &entry, now) => {
                    (want(&entry, now, room), &mut sorted.told)
                }
                // A rule may answer it yet. If none does, the next look tells it.
                Ok(Wanted::Open(_)) => {
                    out.working.push(shown(one));
                    continue;
                }
                Ok(Wanted::Over(one)) => {
                    out.working.push(shown(&one));
                    continue;
                }
                Err(error) if is_lost(&error) => {
                    out.lost.push(one.id);
                    continue;
                }
                Err(error) if error.may_pass() => (None, &mut sorted.unread),
                // Nobody can ever read it, so this is all there is to tell.
                Err(_) => (None, &mut sorted.told),
            };
            known.push((one.id, number));
            out.needs_permission.push(MeshNeed { agent: shown(one), wants });
        }
        let told = ready.into_iter().zip(stories).map(|((machine, _), story)| {
            (shown(machines, machine, &story.agent, now, rooms), story)
        });
        let left = halves(spec::WAIT).saturating_sub(written(out));
        out.ready = recaps(told.collect(), now, left);
        let wants = |recap: &MeshRecap| Some((recap.agent.agent, recap.wants.as_ref()?.entry));
        sorted.told.extend(out.ready.iter().filter_map(wants));
        sorted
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

    /// What each of `agents` did since it was last told something. One that cannot be read is ready
    /// all the same, so its caller hears of it.
    async fn stories(&self, agents: &[(&MachineId, &Agent)], by: Instant) -> Vec<Story> {
        let mut asked: Vec<Asked<'_, _>> = Vec::new();
        for (machine, agent) in agents {
            asked.push(Box::pin(self.reader(machine, agent.id).latest(agent.last, by)));
        }
        let stories = all(asked).await.into_iter().zip(agents);
        stories.map(|(it, (_, one))| it.unwrap_or_else(|_| Story::unread((*one).clone()))).collect()
    }

    /// What each of `agents` wants, by the number that stands beside it.
    async fn wants(
        &self,
        agents: &[(&MachineId, &Agent, u64)],
        by: Instant,
    ) -> Vec<Result<Wanted, MeshError>> {
        let mut asked: Vec<Asked<'_, _>> = Vec::new();
        for (machine, agent, number) in agents {
            let wanted = self.reader(machine, agent.id).wanted(*number);
            asked.push(Box::pin(ask(by, Box::pin(wanted))));
        }
        all(asked).await
    }
}

impl Seen {
    /// Whether they do nothing but wait for a permission.
    fn only_want(&self) -> bool {
        let wants = |one: &Option<Agent>| one.as_ref().is_some_and(|one| !needs_somebody(one));
        !self.agents.is_empty() && self.agents.values().all(wants)
    }

    /// The agent as its computer lists it now, or none when it is lost. If its computer did not
    /// answer, what ended the wait still holds, as far as is known.
    fn latest<'a>(
        &'a self,
        agent: AgentId,
        list: Option<&'a Result<AgentList, MeshError>>,
    ) -> Result<Option<&'a Agent>, &'a MeshError> {
        match (list, self.agents.get(&agent)) {
            (Some(Ok(list)), _) => Ok(list.agents.iter().find(|one| one.id == agent)),
            (Some(Err(error)), None) if !is_lost(error) => Err(error),
            (Some(Err(error)), Some(one)) if !is_lost(error) => Ok(one.as_ref()),
            (Some(Err(_)) | None, _) => Ok(None),
        }
    }

    /// Whether an agent has wanted for [`AT_ONCE`] what this entry says.
    fn stands(&self, agent: AgentId, entry: &AgentEntry, now: WallTime) -> bool {
        match self.agents.get(&agent) {
            // Another one is newer than that.
            Some(Some(one)) if self.stood => one.wants == Some(entry.seq),
            // As far as the two computers' clocks agree.
            Some(_) | None => seconds_since(entry.at, now) >= AT_ONCE.as_secs(),
        }
    }
}

impl Sorted {
    /// Whether its caller has to hear any of it at once.
    const fn tells(&self) -> bool {
        !(self.out.ready.is_empty() && self.out.lost.is_empty() && self.told.is_empty())
    }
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
    let why = Untrusted::new(in_short(error, WHY_ROOM));
    MeshAway { agent, machine: Some(machines.name_of(machine)), why }
}

/// An agent that no computer that could be asked has.
fn maybe_away(agent: AgentId, unasked: &[String]) -> MeshAway {
    const SAYS: &str = "it may be on one that cannot be asked now: ";
    let unasked: Vec<_> = unasked.iter().map(|name| quoted(name, NAME_ROOM)).collect();
    let why = SAYS.to_owned() + &several(&unasked, WHY_ROOM - SAYS.len());
    MeshAway { agent, machine: None, why: Untrusted::new(why) }
}
