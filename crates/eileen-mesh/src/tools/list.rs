//! Computers and agents as the tools show them.

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::mesh::{Agent, AgentList, AgentState, RouteOffer};
use eileen_contracts::tools::mesh::{MeshAgent, MeshListOutput, MeshMachine, MeshState};

use super::find::{Known, Machines};
use super::fit::{name, shares, written};
use super::trouble::in_short;
use crate::backend::{Machine, MeshError, Reach};
use crate::node::MachineId;

/// The most room for why a computer cannot be reached.
pub(super) const WHY_ROOM: usize = 200;
/// The most room for the version of a program.
const VERSION_ROOM: usize = 40;
/// The most routes that are listed of a computer.
const MOST_ROUTES: usize = 16;
/// How much longer the number of agents left out can get than the 0 it starts as.
const COUNT_ROOM: usize = 9;

/// The most room for an agent's name and folder.
#[derive(Debug, Clone, Copy)]
pub(super) struct Rooms {
    name: usize,
    folder: usize,
}

impl Rooms {
    /// For an agent that is the whole answer. The longest folder fits whole, a Windows one too,
    /// where JSON writes the character between two folders as two.
    pub(super) const ONE: Self = Self { name: 200, folder: 2_100 };
    /// For a few agents.
    pub(super) const FEW: Self = Self { name: 200, folder: 800 };
    /// For a list, which holds as many as have room.
    const LISTED: Self = Self { name: 200, folder: 300 };
    /// For the most agents a wait takes, which all have to fit.
    pub(super) const MANY: Self = Self { name: 60, folder: 120 };
}

/// An agent as the tools show it.
pub(super) fn shown(
    machines: &Machines,
    machine: &MachineId,
    agent: &Agent,
    now: WallTime,
    rooms: Rooms,
) -> MeshAgent {
    let folder = agent.folder.get();
    MeshAgent {
        agent: agent.id,
        name: Untrusted::new(name(agent.label.get(), rooms.name)),
        machine: machines.name_of(machine),
        route: agent.route,
        folder: (!folder.is_empty()).then(|| Untrusted::new(name(folder, rooms.folder))),
        state: state(agent),
        for_s: agent.since.map(|since| seconds_since(since, now)),
        asks: agent.question,
        last: agent.last,
    }
}

/// The same as a list shows it, which leaves room beside it.
pub(super) fn brief(
    machines: &Machines,
    machine: &MachineId,
    agent: &Agent,
    now: WallTime,
) -> MeshAgent {
    shown(machines, machine, agent, now, Rooms::LISTED)
}

const fn state(agent: &Agent) -> MeshState {
    match agent.state {
        AgentState::Starting => MeshState::Starting,
        AgentState::Working => MeshState::Working,
        AgentState::Waiting if agent.question.is_some() => MeshState::AsksYou,
        AgentState::Waiting => MeshState::NeedsPermission,
        AgentState::Idle => MeshState::Idle,
        AgentState::Ended => MeshState::Ended,
        AgentState::Other => MeshState::Unknown,
    }
}

/// How long ago something was, in seconds; 0 when the other computer's clock is ahead.
pub(super) fn seconds_since(at: WallTime, now: WallTime) -> u64 {
    u64::try_from(now.0.saturating_sub(at.0) / 1_000_000).unwrap_or(0)
}

/// What a computer said that it has; `None` when it was not asked.
pub(super) type Listed = Option<Result<AgentList, MeshError>>;

/// Some of the computers with what each has, within `most`.
pub(super) fn list(
    machines: &Machines,
    known: &Known,
    lists: Vec<(&Machine, Listed)>,
    now: WallTime,
    most: usize,
) -> MeshListOutput {
    let (mut bare, mut wanted): (Vec<_>, Vec<_>) =
        lists.into_iter().map(|(one, list)| described(machines, known, one, list, now)).unzip();
    let form = written(&MeshListOutput { machines: bare.clone() }) + bare.len() * COUNT_ROOM;
    let wants: Vec<_> = wanted.iter().map(Offered::room).collect();
    let rooms = shares(&wants, most.saturating_sub(form));
    for ((machine, offered), room) in bare.iter_mut().zip(&mut wanted).zip(rooms) {
        offered.fill(machine, room);
    }
    MeshListOutput { machines: bare }
}

/// What a computer offers and runs, as far as it is to be listed.
pub(super) struct Offered {
    pub(super) routes: Vec<RouteOffer>,
    pub(super) agents: Vec<MeshAgent>,
}

impl Offered {
    /// The room for all of it, with a comma after each.
    fn room(&self) -> usize {
        let routes: usize = self.routes.iter().map(|route| written(route) + 1).sum();
        routes + self.agents.iter().map(|agent| written(agent) + 1).sum::<usize>()
    }

    /// Shows as much of it as `room` holds.
    pub(super) fn fill(&mut self, machine: &mut MeshMachine, mut room: usize) {
        let mut fits = |wanted: usize| {
            let fits = wanted < room;
            room = if fits { room - wanted - 1 } else { 0 };
            fits
        };
        machine.routes = std::mem::take(&mut self.routes);
        machine.routes.retain(|route| fits(written(route)));
        let count = self.agents.len();
        machine.agents = std::mem::take(&mut self.agents);
        machine.agents.retain(|agent| fits(written(agent)));
        let left_out = count.saturating_sub(machine.agents.len());
        machine.left_out = u32::try_from(left_out).unwrap_or(u32::MAX);
    }
}

/// A computer without what it offers, and that.
fn described(
    machines: &Machines,
    known: &Known,
    one: &Machine,
    list: Listed,
    now: WallTime,
) -> (MeshMachine, Offered) {
    let short = |why: &String| name(why, WHY_ROOM);
    let (up, since, why) = match (&one.reach, &list) {
        (Reach::Up { .. }, Some(Err(MeshError::Away(why)))) => (false, None, Some(short(why))),
        (Reach::Up { since, .. }, Some(Err(error))) => {
            (true, Some(*since), Some(in_short(error, WHY_ROOM)))
        }
        (Reach::Up { since, .. }, Some(Ok(_)) | None) => (true, Some(*since), None),
        (Reach::Away { since, why }, _) => (false, *since, why.as_ref().map(short)),
    };
    let mut machine = MeshMachine {
        machine: one.label.clone(),
        id: one.id.as_ref().map(|id| id.as_str().to_owned()),
        up,
        for_s: since.map(|since| seconds_since(since, now)),
        why: why.map(Untrusted::new),
        routes: Vec::new(),
        agents: Vec::new(),
        left_out: 0,
    };
    let (Some(Ok(AgentList { routes, agents })), Some(id)) = (list, &one.id) else {
        return (machine, Offered { routes: Vec::new(), agents: Vec::new() });
    };
    let version = |version: Untrusted<String>| Untrusted::new(name(version.get(), VERSION_ROOM));
    let routes = routes.into_iter().take(MOST_ROUTES);
    let routes =
        routes.map(|offer| RouteOffer { version: offer.version.map(version), ..offer }).collect();
    let count = agents.len();
    let own = agents.iter().filter(|agent| !known.elsewhere(agent.id, id));
    let mut agents: Vec<_> = own.map(|agent| brief(machines, id, agent, now)).collect();
    let claimed = count.saturating_sub(agents.len());
    if claimed > 0 {
        let claims = "it also says that it has agents of another computer, left out here";
        machine.why = Some(Untrusted::new(format!("{claims}: {claimed}")));
    }
    // Those that need somebody first, and of two alike the one that got there last.
    agents.sort_by_key(|agent| (rank(agent.state), agent.for_s));
    (machine, Offered { routes, agents })
}

const fn rank(state: MeshState) -> u8 {
    match state {
        MeshState::AsksYou | MeshState::NeedsPermission | MeshState::Idle => 0,
        MeshState::Starting | MeshState::Working | MeshState::Unknown => 1,
        MeshState::Ended => 2,
    }
}
