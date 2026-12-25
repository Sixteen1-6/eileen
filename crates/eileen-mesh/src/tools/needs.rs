//! What agents wait for the person's permission for, as the tools tell it. The person gives it in
//! Eileen, on the computer in front of them. A caller can only tell them that an agent waits, so it
//! hears of that at once, and once.

use std::collections::BTreeMap;

use eileen_contracts::ids::{AgentId, Untrusted, WallTime};
use eileen_contracts::mesh::{AgentEntry, AgentEvent};
use eileen_contracts::tools::mesh::{MeshAgent, MeshWaitOutput, MeshWant};

use super::fit::{name, written};
use super::list::seconds_since;
use super::recap::TOOL_ROOM;

/// The most room for what an agent wants. The entry has all of it.
pub(super) const WANT_ROOM: usize = 1_200;
/// The same among the most agents a wait takes, which all have to fit.
pub(super) const WANT_ROOM_AMONG_MANY: usize = 240;
/// Of how many agents it is remembered what their callers know.
const REMEMBERED: usize = 1024;

/// What an agent wants, within `most`. `None` when the entry says something else, or when not even
/// its form has room.
pub(super) fn want(entry: &AgentEntry, now: WallTime, most: usize) -> Option<MeshWant> {
    let AgentEvent::Wants(want) = &entry.event else { return None };
    let mut shown = MeshWant {
        entry: entry.seq,
        tool: Untrusted::new(name(want.tool.get(), TOOL_ROOM)),
        on: Some(Untrusted::new(String::new())),
        why: Some(Untrusted::new(String::new())),
        waits_another_s: u64::from(want.waits_s).saturating_sub(seconds_since(entry.at, now)),
    };
    let left = most.checked_sub(written(&shown))?;
    let line = |words: &Untrusted<String>, most| {
        let words: Vec<_> = words.get().split_whitespace().collect();
        Untrusted::new(name(&words.join(" "), most))
    };
    // What it is about tells the person more than why they are asked.
    let why = want.why.first().map(|why| line(&why.text, left / 4));
    let left = left.saturating_sub(why.as_ref().map_or(0, written));
    shown.on = want.shows.first().map(|part| line(&part.text, left));
    shown.why = why;
    Some(shown)
}

/// The newest entry of each agent when a caller was last told that it waits for a permission. What
/// it wanted by then ends no wait any more: its caller could do nothing but wait again, and would
/// hear the same at once.
#[derive(Debug, Clone, Default)]
pub(super) struct Heard(BTreeMap<AgentId, u64>);

impl Heard {
    /// The last entry of an agent that its caller knows of.
    pub(super) fn of(&self, agent: AgentId) -> u64 {
        self.0.get(&agent).copied().unwrap_or(0)
    }

    /// Remembers what a caller is told now.
    pub(super) fn add(&mut self, told: &MeshWaitOutput) {
        let recaps = told.ready.iter().filter(|recap| recap.wants.is_some());
        let needs = told.needs_permission.iter().map(|need| &need.agent);
        for MeshAgent { agent, last, .. } in recaps.map(|recap| &recap.agent).chain(needs) {
            let heard = self.0.entry(*agent).or_default();
            *heard = (*last).max(*heard);
            if self.0.len() > REMEMBERED {
                // The agent that was started first.
                self.0.pop_first();
            }
        }
    }
}
