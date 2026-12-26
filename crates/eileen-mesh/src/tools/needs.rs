//! What agents wait for the person's permission for, as the tools tell it. The person gives it in
//! Eileen, on the computer in front of them. A caller can only tell them that an agent waits, so it
//! hears of that at once, and then only now and then.

use std::collections::VecDeque;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, Untrusted, WallTime};
use eileen_contracts::mesh::{AgentEntry, AgentEvent};
use eileen_contracts::tools::mesh::MeshWant;
use tokio::time::Instant;

use super::fit::{name, written};
use super::list::seconds_since;
use super::recap::TOOL_ROOM;

/// The most room for what an agent wants. The entry has all of it.
pub(super) const WANT_ROOM: usize = 1_200;
/// The same among the most agents a wait takes, which all have to fit.
pub(super) const WANT_ROOM_AMONG_MANY: usize = 240;
/// How long a caller that was told what an agent wants counts as knowing it. The person may have
/// passed it over, and of an answer nobody can say here whether anybody read it.
pub(super) const KNOWN_FOR: Duration = Duration::from_mins(10);
/// What stands where a line of what an agent wants ends, since that can change what a command does.
const BREAK: &str = " ⏎ ";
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
    let line = |text: &Untrusted<String>, between, most| {
        let words = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
        let lines: Vec<_> = text.get().lines().map(words).filter(|line| !line.is_empty()).collect();
        Untrusted::new(name(&lines.join(between), most))
    };
    // What it is about tells the person more than why they are asked.
    let why = want.why.first().map(|why| line(&why.text, " ", left / 4));
    let left = left.saturating_sub(why.as_ref().map_or(0, written));
    shown.on = want.shows.first().map(|part| line(&part.text, BREAK, left));
    shown.why = why;
    Some(shown)
}

/// What callers know of the permissions that agents wait for. The person has to give them, so a
/// caller that hears of one can only tell them and wait again. If it ended the next wait too, that
/// one would end at once, and so on until the person has answered.
#[derive(Debug, Clone, Default)]
pub(super) struct Heard(VecDeque<Known>);

/// What one agent wants, as its caller knows it.
#[derive(Debug, Clone, Copy)]
struct Known {
    agent: AgentId,
    /// The number of the entry that says it.
    want: u64,
    /// Then it is news again.
    until: Instant,
}

impl Heard {
    /// The number of the newest want of an agent that is known, or 0.
    pub(super) fn of(&self, agent: AgentId) -> u64 {
        self.known(agent).map_or(0, |known| known.want)
    }

    /// When that is news again.
    pub(super) fn until(&self, agent: AgentId) -> Option<Instant> {
        self.known(agent).map(|known| known.until)
    }

    fn known(&self, agent: AgentId) -> Option<&Known> {
        let now = Instant::now();
        self.0.iter().find(|known| known.agent == agent && known.until > now)
    }

    /// Takes an agent's want with this number for known, for so long.
    pub(super) fn add(&mut self, agent: AgentId, want: u64, lasts: Duration) {
        // Of two waits side by side, the one that ends last may have looked first.
        let want = want.max(self.of(agent));
        self.0.retain(|known| known.agent != agent);
        self.0.push_back(Known { agent, want, until: Instant::now() + lasts });
        if self.0.len() > REMEMBERED {
            // The one that was told longest ago.
            self.0.pop_front();
        }
    }
}
