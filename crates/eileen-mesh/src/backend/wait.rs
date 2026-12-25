//! Waiting for an agent on another computer, and finding what it asks.
//!
//! # Prior art
//!
//! Read on 2026-12-24: Paseo's `waitForAgentEvent` (bc15df2, `agent-manager.ts`). It looks at the
//! agent, then subscribes to its events, and the first one that settles it ends the wait. None of
//! Paseo's MCP tools waits with it: they send a caller that Paseo runs itself a message later.
//!
//! - Taken: a question ends a wait as the end of a turn does, and what ended it is named.
//! - Better here: an event only says when to look, and nothing rests on having heard it, since the
//!   agent is on another computer and the connection to it comes and goes. The caller says how long
//!   it can wait.

use std::future::pending;
use std::time::Duration;

use eileen_contracts::ids::AgentId;
use eileen_contracts::mesh::{Agent, AgentEvent, ReadAgent};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, timeout_at};

use super::{Happened, MeshBackend, MeshError, MeshEvent, Question, needs_somebody};
use crate::node::MachineId;

/// How long an agent goes unlooked at while nothing is heard of it.
const LOOK_EVERY: Duration = Duration::from_secs(10);
/// How long a look has at least before it counts as one that got no answer.
const LOOK: Duration = Duration::from_secs(5);
/// The longest wait there is; a caller that asks for more gets this.
const LONGEST: Duration = Duration::from_hours(24);
/// How many questions in a row are looked up, each of which was answered in that time.
const QUESTIONS: usize = 8;

pub(super) async fn wait<B: MeshBackend + ?Sized>(
    backend: &B,
    machine: &MachineId,
    agent: AgentId,
    within: Duration,
) -> Result<Agent, MeshError> {
    let ends = Instant::now() + within.min(LONGEST);
    // Before the first look, so that nothing happens unseen between the two.
    let mut events = backend.events();
    let mut seen = None;
    loop {
        let asked = Instant::now();
        // The first one has its time even when the wait has none.
        let by = if seen.is_none() { ends.max(asked + LOOK) } else { ends };
        match timeout_at(by, look(backend, machine, agent)).await {
            Ok(Ok(agent)) if needs_somebody(&agent) => return Ok(agent),
            Ok(Err(error)) if !error.may_pass() => return Err(error),
            Ok(now) => seen = Some(now),
            // What was seen before says nothing of an agent whose computer has fallen silent.
            Err(_) if asked.elapsed() >= LOOK => return Err(MeshError::NoAnswer),
            Err(_) => {}
        }
        let again = ends.min(Instant::now() + LOOK_EVERY);
        _ = timeout_at(again, hint(&mut events, machine, agent)).await;
        if Instant::now() >= ends {
            return seen.unwrap_or(Err(MeshError::NoAnswer));
        }
    }
}

pub(super) async fn question<B: MeshBackend + ?Sized>(
    backend: &B,
    machine: &MachineId,
    agent: AgentId,
) -> Result<Option<Question>, MeshError> {
    let mut asks = look(backend, machine, agent).await?.question;
    for _ in 0..QUESTIONS {
        let Some(number) = asks else { return Ok(None) };
        let read = ReadAgent { agent, after: number.saturating_sub(1), limit: 1 };
        let page = backend.read(machine, read).await?;
        if page.agent.question == Some(number) {
            let entry = page.entries.into_iter().find(|entry| entry.seq == number);
            let entry = entry.ok_or(MeshError::Unreadable)?;
            let AgentEvent::Asked { parts } = entry.event else {
                return Err(MeshError::Unreadable);
            };
            return Ok(Some(Question { number, asked: entry.at, parts }));
        }
        // Somebody answered it meanwhile. Another one may be open.
        asks = page.agent.question;
    }
    Err(MeshError::NoAnswer)
}

/// An agent as it is now.
async fn look<B: MeshBackend + ?Sized>(
    backend: &B,
    machine: &MachineId,
    agent: AgentId,
) -> Result<Agent, MeshError> {
    let nothing = ReadAgent { agent, after: u64::MAX, limit: 1 };
    Ok(backend.read(machine, nothing).await?.agent)
}

/// Ends once something was heard after which another look is worth it.
async fn hint(events: &mut Receiver<MeshEvent>, machine: &MachineId, agent: AgentId) {
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(RecvError::Lagged(_)) => return,
            // Nobody tells anything any more, so only the time says when to look.
            Err(RecvError::Closed) => return pending().await,
        };
        let look = match &event.what {
            Happened::Up => true,
            Happened::Away => false,
            Happened::Lost { agent: of, .. } => *of == agent,
            Happened::News(news) => news.agent == agent && moves(&news.entry.event),
        };
        if look && event.machine == *machine {
            return;
        }
    }
}

/// Whether an agent that is waited for may be in another state after this.
const fn moves(event: &AgentEvent) -> bool {
    match event {
        AgentEvent::Started { .. }
        | AgentEvent::Asked { .. }
        | AgentEvent::TurnEnded { .. }
        | AgentEvent::Ended { .. }
        | AgentEvent::Other => true,
        AgentEvent::Told { .. }
        | AgentEvent::Said { .. }
        | AgentEvent::ToolUsed { .. }
        | AgentEvent::ToolDone { .. }
        | AgentEvent::Settled { .. } => false,
    }
}
