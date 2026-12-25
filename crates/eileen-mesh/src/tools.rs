//! The nine `mesh_*` tools (BUILD.md sections 3.3.9 and 6.13), with which the person's own Claude
//! runs agents on their other computers. [`MeshTools::call`] answers one call over any
//! [`MeshBackend`], and [`specs`] says what a model reads of each.
//!
//! - **An answer fits its tool's budget**, whatever another computer sent (`fit`). A text that was
//!   cut shows where, and a list says how many agents it left out.
//! - **A call whose answer was lost is made again by the same words** (`again`). Its caller sees no
//!   id it could repeat, so for five minutes, and while this Eileen runs, the tools keep what a
//!   start, a message or an interrupt asked for. A computer does nothing twice for one id, and what
//!   was asked before its Eileen started again is not asked of the next one.
//! - **What the agent alone would not show stands beside it** (`ends`): that an end was not seen,
//!   and the same interrupt then asks about the same turn, or that a start or a message counted as
//!   one with a call before it.
//! - **A computer is named, an agent is not** (`find`). The person's word for a computer is enough
//!   when it means one. An agent is its id alone, and stays on the computer it was started on, or
//!   was found on when all of them could be asked.
//! - **An error is Eileen's own words** (`trouble`). It says what was done, or may have been, and
//!   what to do next. What another computer says stands in it in quotes, and advises nothing.
//! - An argument that a tool does not take is refused by its name (`args`), not passed over.
//! - Every call ends within the time its spec declares, whatever another computer does.
//! - No tool answers a permission request. Those go to the owner's core.
//!
//! Known limit: `eileen_mcp` cannot tell a tool that its caller gave up, so a cancelled call runs
//! on. The same call made meanwhile is taken for it, and one made after its answer is a new one,
//! though nobody heard that answer.
//!
//! # Prior art
//!
//! Read on 2026-12-24: Codex's tools for its own sub-agents (1c48bf8, `multi_agents_v2`) and
//! Paseo's MCP tools (bc15df2, `paseo-tools.ts`).
//!
//! - Taken: starting returns at once, and an agent is not started with an empty task or with an
//!   argument the tool does not take (both); waiting is a call of its own, and an interrupt keeps
//!   the agent (Codex).
//! - Better here: an answer keeps to its budget however much there is to tell and says what it left
//!   out, and a call whose answer was lost is made again without a second agent, message or end. A
//!   wait gives the recap of whoever is ready, where Codex's says only that something happened, and
//!   tells apart an agent that still works, one whose computer is away and one that is lost. Paseo
//!   has no tool that waits: it sends a message later, and only to a caller that it runs itself.

mod again;
mod args;
mod ends;
mod find;
mod fit;
mod list;
mod needs;
mod read;
mod recap;
mod spec;
#[cfg(test)]
mod tests;
mod together;
mod trouble;
mod wait;

use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::core_io::{Content, Rung, ToolResult};
use eileen_contracts::ids::{AgentId, AgentInputId, Untrusted};
use eileen_contracts::mesh::{
    Agent, AgentList, AgentState, AnswerAgent, InterruptAgent, StartAgent, TellAgent,
};
use eileen_contracts::tools::mesh::{
    MeshAgent, MeshAnswer, MeshList, MeshListOutput, MeshOne, MeshRead, MeshReadOutput, MeshRecap,
    MeshRecapArgs, MeshStart, MeshTell,
};
use eileen_stdx::clock::Clock;
use eileen_stdx::ids::Ids;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::time::{Instant, timeout_at};

use self::again::Unanswered;
use self::ends::{End, Interrupt, as_one, beside};
use self::find::{Known, Machines};
use self::fit::halves;
use self::list::{Listed, Rooms, brief, shown};
use self::needs::Heard;
use self::read::Reader;
pub use self::spec::{CONNECTOR, SpecError, specs};
use self::together::{Asked, all};
use self::trouble::{Of, Trouble};
use crate::backend::{Machine, MeshBackend, MeshError, Pending, Reach, turn_over};
use crate::node::MachineId;

/// The longest a call but `mesh_wait` waits for other computers. Its spec declares a little more.
const CALL: Duration = Duration::from_secs(47);
/// How long a look at every computer takes at most, so that one that keeps silent leaves time for
/// what is to be asked of another.
const LISTS: Duration = Duration::from_secs(10);
/// How long `mesh_interrupt` and `mesh_stop` wait for the end once they were heard: a node ends an
/// agent that does not end by itself after 10 s.
const END: Duration = Duration::from_secs(12);

/// The tools over the person's other computers. One is shared by all sessions that call them.
pub struct MeshTools {
    backend: Arc<dyn MeshBackend>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn Ids>,
    known: Mutex<Known>,
    starts: Unanswered<(MachineId, MeshStart), StartAgent>,
    messages: Unanswered<MeshTell, TellAgent>,
    interrupts: Unanswered<(MachineId, AgentId), Interrupt>,
    heard: Mutex<Heard>,
}

impl fmt::Debug for MeshTools {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MeshTools").finish_non_exhaustive()
    }
}

impl MeshTools {
    /// The tools over `backend`. `ids` makes the ids of agents, messages and interrupts. A computer
    /// that can work out the next one can claim an agent before the computer that is to run it, so
    /// where Eileen runs they come from the OS's generator ([`OsIds`](eileen_stdx::ids::OsIds)).
    #[must_use]
    pub fn new(backend: Arc<dyn MeshBackend>, clock: Arc<dyn Clock>, ids: Arc<dyn Ids>) -> Self {
        Self {
            backend,
            clock,
            ids,
            known: Mutex::default(),
            starts: Unanswered::default(),
            messages: Unanswered::default(),
            interrupts: Unanswered::default(),
            heard: Mutex::default(),
        }
    }

    /// Answers one call. The first text is the answer as JSON, and a second one, if there is one,
    /// says what that has no place for. Dropping the call gives up the wait for the answer, not what
    /// was asked.
    pub async fn call(&self, tool: &str, args: &Untrusted<Value>) -> ToolResult {
        let (began, args) = (Instant::now(), args.get());
        let by = began + CALL;
        let mut words = None;
        let answer = match tool {
            "mesh_list" => run(args, |args| self.list(args, by)).await,
            "mesh_start" => run(args, |args| self.start(args, by, &mut words)).await,
            "mesh_tell" => run(args, |args| self.tell(args, by, &mut words)).await,
            "mesh_answer" => run(args, |args| self.answer(args, by)).await,
            "mesh_wait" => run(args, |args| self.wait(args)).await,
            "mesh_recap" => run(args, |args| self.recap(args, by)).await,
            "mesh_read" => run(args, |args| self.read(args, by)).await,
            "mesh_interrupt" => run(args, |args| self.interrupt(args, by, &mut words)).await,
            "mesh_stop" => run(args, |args| self.stop(args, by, &mut words)).await,
            _ => Err(Trouble::NoTool),
        };
        let duration_ms = u32::try_from(began.elapsed().as_millis()).unwrap_or(u32::MAX);
        let (text, output) = match answer {
            Ok((text, output)) => (text, Some(Untrusted::new(output))),
            Err(trouble) => (trouble.to_string(), None),
        };
        let texts = [Some(text), words].into_iter().flatten();
        ToolResult {
            content: texts.map(|text| Content::Text(Untrusted::new(text))).collect(),
            is_error: output.is_none(),
            verification: None,
            output,
            duration_ms,
            rung: Some(Rung::AppApi),
        }
    }

    async fn list(&self, args: MeshList, by: Instant) -> Result<MeshListOutput, Trouble> {
        let machines = self.machines(by).await?;
        let wanted = match &args.machine {
            Some(asked) => vec![machines.called(asked)?],
            None if machines.0.is_empty() => return Err(Trouble::NonePaired),
            None => machines.0.iter().collect(),
        };
        let lists = self.lists(wanted, by).await;
        let all_were_asked = lists.len() == machines.0.len();
        if all_were_asked {
            self.known().learn_from(&lists);
        }
        Ok(list::list(&machines, &self.known(), lists, self.clock.wall(), halves(spec::LIST)))
    }

    async fn start(
        &self,
        args: MeshStart,
        by: Instant,
        words: &mut Option<String>,
    ) -> Result<MeshAgent, Trouble> {
        args::some("task", &args.task)?;
        let machines = self.machines(by).await?;
        let machine = machines.named(&args.machine)?.clone();
        // Its computer goes by its id alone: the next time it may be named otherwise.
        let asked = (machine.clone(), MeshStart { machine: String::new(), ..args });
        let open = if let Some(open) = self.starts.again(&asked) {
            open
        } else {
            let start = self.new_start(&machines, &machine, &asked.1, by).await?;
            self.starts.open(asked, start)
        };
        let (start, again) = (open.request.clone(), open.again);
        let agent = start.agent;
        // It is there or nowhere, also when nobody hears whether it was started.
        self.known().learn(agent, &machine);
        let answer = open.answered(ask(by, self.backend.start(&machine, start)).await);
        // It may have done all of its work. Another one that starts by itself would do it twice, and
        // an ended agent for an answer reads as if none could be started.
        if again && matches!(&answer, Ok(one) if one.state == AgentState::Ended) {
            return Err(Trouble::EndedSince { agent, machine: machines.name_of(&machine) });
        }
        self.agent(&machines, &machine, Of::Start { again }, answer, words)
    }

    async fn new_start(
        &self,
        machines: &Machines,
        machine: &MachineId,
        args: &MeshStart,
        by: Instant,
    ) -> Result<StartAgent, Trouble> {
        let route = if let Some(route) = args.route {
            route
        } else {
            let list = ask(soon(by, LISTS), self.backend.agents(machine)).await;
            let list = list.map_err(|error| machines.trouble(machine, Of::Look, error))?;
            let first = list.routes.first().map(|offer| offer.route);
            first.ok_or_else(|| Trouble::NoRoutes(machines.name_of(machine)))?
        };
        let MeshStart { name, folder, model, task, .. } = args.clone();
        Ok(StartAgent {
            agent: AgentId::from_ulid(self.ids.ulid()),
            route,
            label: name,
            folder: folder.unwrap_or_default(),
            model,
            task,
        })
    }

    async fn tell(
        &self,
        args: MeshTell,
        by: Instant,
        words: &mut Option<String>,
    ) -> Result<MeshAgent, Trouble> {
        args::some("text", &args.text)?;
        let agent = args.agent;
        let (machines, machine) = self.on(agent, by).await?;
        let open = self.messages.again(&args).unwrap_or_else(|| {
            let input = AgentInputId::from_ulid(self.ids.ulid());
            let tell = TellAgent { agent, input, text: args.text.clone() };
            self.messages.open(args, tell)
        });
        let (tell, of) = (open.request.clone(), Of::Tell { again: open.again });
        let answer = open.answered(ask(by, self.backend.tell(&machine, tell)).await);
        self.agent(&machines, &machine, of, answer, words)
    }

    async fn answer(&self, args: MeshAnswer, by: Instant) -> Result<MeshAgent, Trouble> {
        let MeshAnswer { agent, question, answers } = args;
        let (machines, machine) = self.on(agent, by).await?;
        let answer = AnswerAgent { agent, question, answers };
        let answer = ask(by, self.backend.answer(&machine, answer)).await;
        self.agent(&machines, &machine, Of::Answer, answer, &mut None)
    }

    async fn recap(&self, args: MeshRecapArgs, by: Instant) -> Result<MeshRecap, Trouble> {
        let MeshRecapArgs { agent, after } = args;
        let (machines, machine) = self.on(agent, by).await?;
        let story = self.reader(&machine, agent).story(after, by).await;
        let story = story.map_err(|error| machines.trouble(&machine, Of::Look, error))?;
        let now = self.clock.wall();
        let agent = shown(&machines, &machine, &story.agent, now, Rooms::FEW);
        Ok(story.recap(agent, now, halves(spec::RECAP)))
    }

    async fn read(&self, args: MeshRead, by: Instant) -> Result<MeshReadOutput, Trouble> {
        let MeshRead { agent, after, limit } = args;
        let (machines, machine) = self.on(agent, by).await?;
        let reader = self.reader(&machine, agent);
        let page = reader.entries(after, limit, by).await;
        let page = page.map_err(|error| machines.trouble(&machine, Of::Look, error))?;
        let now = self.clock.wall();
        let agent = shown(&machines, &machine, &page.agent, now, Rooms::FEW);
        Ok(read::fit(agent, page, after, now, halves(spec::ENTRIES)))
    }

    async fn interrupt(
        &self,
        args: MeshOne,
        by: Instant,
        words: &mut Option<String>,
    ) -> Result<MeshAgent, Trouble> {
        let MeshOne { agent } = args;
        let (machines, machine) = self.on(agent, by).await?;
        let asked = (machine.clone(), agent);
        let open = self.interrupts.again(&asked).unwrap_or_else(|| {
            let input = AgentInputId::from_ulid(self.ids.ulid());
            self.interrupts.open(asked, Interrupt::new(InterruptAgent { agent, input }))
        });
        let again = open.again;
        let answer = ask(by, self.backend.interrupt(&machine, open.request.ask)).await;
        // Its caller hears nothing before the turn is over, and may give up until then.
        let over = self.over(&machine, answer, Some(&open.request), by).await;
        // While the end was not seen it is kept, so that the same call asks about the same turn.
        // Made again it is settled in any case, or nobody could interrupt the next turn.
        let over = if again || matches!(over, Err(_) | Ok((_, End::Seen))) {
            open.answered(over)
        } else {
            drop(open);
            over
        };
        self.ended(&machines, &machine, Of::Interrupt { again }, over, words)
    }

    async fn stop(
        &self,
        args: MeshOne,
        by: Instant,
        words: &mut Option<String>,
    ) -> Result<MeshAgent, Trouble> {
        let MeshOne { agent } = args;
        let (machines, machine) = self.on(agent, by).await?;
        let answer = ask(by, self.backend.stop(&machine, agent)).await;
        let over = self.over(&machine, answer, None, by).await;
        self.ended(&machines, &machine, Of::Stop, over, words)
    }

    /// Waits until the turn that was interrupted is over, or without one until the agent has ended.
    /// Gives the agent, as it answered if nobody could look at it since, and what was seen of that
    /// end.
    async fn over(
        &self,
        machine: &MachineId,
        answer: Result<Agent, MeshError>,
        turn: Option<&Interrupt>,
        by: Instant,
    ) -> Result<(Agent, End), MeshError> {
        let agent = answer?;
        let (id, within) = (agent.id, by.saturating_duration_since(Instant::now()).min(END));
        let over: Pending<'_, (Agent, bool)> = if let Some(turn) = turn {
            Box::pin(turn_over(&*self.backend, machine, id, turn.since(&agent), within))
        } else {
            let rests = self.backend.wait(machine, id, within);
            Box::pin(async move {
                let agent = rests.await?;
                let ended = agent.state == AgentState::Ended;
                Ok((agent, ended))
            })
        };
        match ask(by, over).await {
            Ok((agent, true)) => Ok((agent, End::Seen)),
            Ok((agent, false)) => Ok((agent, End::NotYet)),
            Err(error) => Ok((agent, End::unseen(error)?)),
        }
    }

    /// The answer of a tool that ends something, and the words beside it.
    fn ended(
        &self,
        machines: &Machines,
        machine: &MachineId,
        of: Of,
        over: Result<(Agent, End), MeshError>,
        words: &mut Option<String>,
    ) -> Result<MeshAgent, Trouble> {
        let (agent, end) = over.map_err(|error| machines.trouble(machine, of, error))?;
        *words = beside(&machines.name_of(machine), of, agent.state, &end);
        if words.is_none() {
            return self.agent(machines, machine, of, Ok(agent), words);
        }
        Ok(brief(machines, machine, &agent, self.clock.wall()))
    }

    /// The answer of a tool that gives one agent, and the words beside it.
    fn agent(
        &self,
        machines: &Machines,
        machine: &MachineId,
        of: Of,
        answer: Result<Agent, MeshError>,
        words: &mut Option<String>,
    ) -> Result<MeshAgent, Trouble> {
        let agent = answer.map_err(|error| machines.trouble(machine, of, error))?;
        *words = as_one(of);
        let now = self.clock.wall();
        if words.is_some() {
            return Ok(brief(machines, machine, &agent, now));
        }
        Ok(shown(machines, machine, &agent, now, Rooms::ONE))
    }

    async fn machines(&self, by: Instant) -> Result<Machines, Trouble> {
        let machines = ask(by, self.backend.machines()).await;
        machines.map(Machines).map_err(|_| Trouble::NoMachines)
    }

    /// What each of `machines` that can be reached has.
    async fn lists<'a>(
        &self,
        machines: Vec<&'a Machine>,
        by: Instant,
    ) -> Vec<(&'a Machine, Listed)> {
        let by = soon(by, LISTS);
        let mut asked: Vec<Asked<'_, _>> = Vec::new();
        for one in machines {
            let up = matches!(one.reach, Reach::Up { .. });
            let list = one.id.as_ref().filter(|_| up).map(|id| self.backend.agents(id));
            asked.push(Box::pin(async move {
                let Some(list) = list else { return (one, None) };
                (one, Some(ask(by, list).await))
            }));
        }
        all(asked).await
    }

    /// The paired computers, and the one `agent` is on.
    async fn on(&self, agent: AgentId, by: Instant) -> Result<(Machines, MachineId), Trouble> {
        let machines = self.machines(by).await?;
        let found = self.find(&machines, &[agent], by).await?;
        match found.on.into_iter().next() {
            Some((_, machine)) => Ok((machines, machine)),
            None => Err(Trouble::NoAgent { agent, unasked: found.unasked }),
        }
    }

    /// Where `agents` are, as far as that can be found out now.
    async fn find(
        &self,
        machines: &Machines,
        agents: &[AgentId],
        by: Instant,
    ) -> Result<Found, Trouble> {
        let mut found = Found::default();
        for &agent in agents {
            let known = self.known().of(agent);
            match known {
                Some(machine) => found.on.push((agent, machine)),
                None => found.nowhere.push(agent),
            }
        }
        if found.nowhere.is_empty() {
            return Ok(found);
        }
        let lists = self.lists(machines.0.iter().collect(), by).await;
        let mut known = self.known();
        known.learn_from(&lists);
        for agent in std::mem::take(&mut found.nowhere) {
            let has = |list: &AgentList| list.agents.iter().any(|one| one.id == agent);
            let on = lists.iter().filter(|(_, list)| matches!(list, Some(Ok(list)) if has(list)));
            let on: Vec<_> = on.filter_map(|(one, _)| one.id.as_ref()).collect();
            // Another call may have found out meanwhile, and that it is on another computer.
            match (known.of(agent), on.as_slice()) {
                (Some(machine), _) => found.on.push((agent, machine)),
                (None, []) => found.nowhere.push(agent),
                // One that could not be asked may have it too. So this one has it for this call and
                // is not remembered: the next call asks all of them again.
                (None, [machine]) => found.on.push((agent, (*machine).clone())),
                (None, [one, other, ..]) => {
                    let on = (machines.name_of(one), machines.name_of(other));
                    return Err(Trouble::TwoHaveIt { agent, on });
                }
            }
        }
        drop(known);
        let unasked = lists.iter().filter(|(_, list)| !matches!(list, Some(Ok(_))));
        // One that was never linked was given no agent.
        let unasked = unasked.filter_map(|(one, _)| one.id.as_ref());
        found.unasked = unasked.map(|id| machines.name_of(id)).collect();
        Ok(found)
    }

    fn reader<'a>(&'a self, machine: &'a MachineId, agent: AgentId) -> Reader<'a> {
        Reader { backend: &*self.backend, machine, agent }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where some agents are.
#[derive(Debug, Default)]
struct Found {
    on: Vec<(AgentId, MachineId)>,
    /// On no computer that could be asked.
    nowhere: Vec<AgentId>,
    /// The names of the computers that could not.
    unasked: Vec<String>,
}

/// Reads the arguments, does the work, and gives the answer as the model and as a recipe read it.
async fn run<A: DeserializeOwned, T: Serialize, F: Future<Output = Result<T, Trouble>>>(
    args: &Value,
    work: impl FnOnce(A) -> F,
) -> Result<(String, Value), Trouble> {
    let answer = work(args::read(args)?).await?;
    let output = serde_json::to_value(&answer).map_err(|_| Trouble::Unwritten)?;
    let text = serde_json::to_string(&answer).map_err(|_| Trouble::Unwritten)?;
    Ok((text, output))
}

/// `by`, or `within` from now if that is sooner.
fn soon(by: Instant, within: Duration) -> Instant {
    by.min(Instant::now() + within)
}

/// What a request comes to by a time.
async fn ask<T>(by: Instant, asked: Pending<'_, T>) -> Result<T, MeshError> {
    timeout_at(by, asked).await.unwrap_or(Err(MeshError::NoAnswer))
}
