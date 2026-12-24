//! Reading what an agent did, for a recap or whole.

use eileen_contracts::ids::{AgentId, Untrusted, WallTime};
use eileen_contracts::mesh::{Agent, AgentEntry, AgentEvent, AgentPage, MAX_ENTRIES, ReadAgent};
use eileen_contracts::tools::mesh::{MeshAgent, MeshEntry, MeshReadOutput};
use serde_json::Value;

use super::fit::{name, room, text, written};
use super::list::seconds_since;
use super::recap::{Story, TOOL_ROOM, question};
use crate::backend::{MeshBackend, MeshError};
use crate::node::MachineId;

/// How far back a recap looks, in entries.
const WINDOW: u64 = 1024;
/// How many of the newest entries are read when no number is given.
const USUAL: u64 = 64;
/// The most pages read for one answer.
const MOST_PAGES: usize = 12;
/// After so many pages without reaching the end, only the last few entries are still wanted.
const MANY_PAGES: usize = 8;
const LAST_FEW: u64 = 32;

/// One agent on one computer.
#[derive(Clone, Copy)]
pub(super) struct Reader<'a> {
    pub(super) backend: &'a dyn MeshBackend,
    pub(super) machine: &'a MachineId,
    pub(super) agent: AgentId,
}

impl Reader<'_> {
    /// The first entries after number `after`, at most `limit` whatever its computer sends.
    async fn page(self, after: u64, limit: u16) -> Result<AgentPage, MeshError> {
        let read = ReadAgent { agent: self.agent, after, limit };
        let mut page = self.backend.read(self.machine, read).await?;
        page.entries.truncate(limit.into());
        Ok(page)
    }

    /// At most `limit` entries: the first after `after`, or its newest.
    pub(super) async fn entries(
        self,
        after: Option<u64>,
        limit: Option<u16>,
    ) -> Result<AgentPage, MeshError> {
        let limit = limit.map(|limit| limit.clamp(1, MAX_ENTRIES));
        if let Some(after) = after {
            return self.page(after, limit.unwrap_or(MAX_ENTRIES)).await;
        }
        let look = self.page(u64::MAX, 1).await?;
        let mut page = self.to_the_end(look, 0, limit.map_or(USUAL, u64::from)).await?;
        if let Some(limit) = limit {
            // It may have gone on while it was read.
            let over = page.entries.len().saturating_sub(limit.into());
            page.entries.drain(..over);
        }
        Ok(page)
    }

    /// What a recap of all since it was last told something is made of. `last` is its newest entry
    /// as far as is known.
    pub(super) async fn latest(self, last: u64) -> Result<Story, MeshError> {
        // One page shows most turns whole.
        let near = self.story(Some(last.saturating_sub(USUAL))).await?;
        if last <= USUAL || near.was_told() {
            return Ok(near.since_it_was_told());
        }
        let far = self.story(Some(last.saturating_sub(WINDOW))).await?;
        Ok(far.since_it_was_told())
    }

    /// What a recap of all after `after` is made of, or of all it did.
    pub(super) async fn story(self, after: Option<u64>) -> Result<Story, MeshError> {
        let from = after.unwrap_or(0);
        let page = self.page(from, MAX_ENTRIES).await?;
        let task = if after.is_some() { None } else { first_task(&page.entries) };
        let page = self.to_the_end(page, from, WINDOW).await?;
        let asked = match page.agent.question {
            None => None,
            Some(number) => match page.entries.iter().find(|entry| entry.seq == number) {
                Some(asked) => Some(asked.clone()),
                None => self.entry(number).await?,
            },
        };
        Ok(Story { agent: page.agent, after: from, task, asked, entries: page.entries })
    }

    async fn entry(self, number: u64) -> Result<Option<AgentEntry>, MeshError> {
        let page = self.page(number.saturating_sub(1), 1).await?;
        Ok(page.entries.into_iter().find(|entry| entry.seq == number))
    }

    /// `page`, which begins after `from`, and all that comes after it. Of more than `window`
    /// entries it gives only the newest, and fewer still of an agent that wrote very much.
    async fn to_the_end(
        self,
        mut page: AgentPage,
        from: u64,
        window: u64,
    ) -> Result<AgentPage, MeshError> {
        for turn in 1..MOST_PAGES {
            let end = page.entries.last().map_or(from, |entry| entry.seq);
            let last = page.agent.last;
            if end >= last {
                break;
            }
            let window = if turn < MANY_PAGES { window } else { LAST_FEW.min(window) };
            let start = last.saturating_sub(window);
            if start > end {
                page.entries.clear();
            }
            let mut next = self.page(start.max(end), MAX_ENTRIES).await?;
            if next.entries.is_empty() {
                break;
            }
            page.entries.append(&mut next.entries);
            page = AgentPage { entries: page.entries, ..next };
        }
        Ok(page)
    }
}

fn first_task(entries: &[AgentEntry]) -> Option<Untrusted<String>> {
    let AgentEvent::Told { input: None, text } = &entries.first()?.event else { return None };
    Some(text.clone())
}

/// As much of `page` as fits in `most`: from its start, which is after `after`, or from its end.
pub(super) fn fit(
    agent: MeshAgent,
    page: AgentPage,
    after: Option<u64>,
    now: WallTime,
    most: usize,
) -> MeshReadOutput {
    let AgentPage { agent: Agent { last, .. }, first_kept, entries } = page;
    // An open question is still there though the entries around it are gone.
    let still = entries.iter().filter(|entry| entry.seq < first_kept).count();
    let gone = after.map_or(0, |after| {
        let before = first_kept.saturating_sub(1).saturating_sub(after);
        before.saturating_sub(u64::try_from(still).unwrap_or(u64::MAX))
    });
    // Without anything newer it is `null`, which takes more room than a number below 1,000.
    let next = Some(last.max(1_000));
    let mut out = MeshReadOutput { agent, entries: Vec::new(), gone, cut: false, next };
    let mut left = most.saturating_sub(written(&out));
    let mut wanted: Vec<_> = entries
        .into_iter()
        .map(|AgentEntry { seq: entry, at, event }| {
            let ago_s = seconds_since(at, now);
            MeshEntry { entry, ago_s, event }
        })
        .collect();
    if after.is_none() {
        wanted.reverse();
    }
    for entry in wanted {
        // With the comma after it.
        let room = written(&entry) + 1;
        if room <= left {
            left -= room;
            out.entries.push(entry);
        } else {
            if out.entries.is_empty() {
                out.entries.push(cut(entry, left));
                out.cut = true;
            }
            break;
        }
    }
    if after.is_none() {
        out.entries.reverse();
    }
    out.next = out.entries.last().map(|entry| entry.entry).filter(|shown| *shown < last);
    out
}

/// An entry that is too long for all the room there is, its texts cut.
fn cut(entry: MeshEntry, most: usize) -> MeshEntry {
    let MeshEntry { entry, ago_s, event } = entry;
    let bare = MeshEntry { entry, ago_s, event: AgentEvent::Other };
    let most = most.saturating_sub(written(&bare));
    let words = |event: &AgentEvent, words: &Untrusted<String>| {
        let form = written(event).saturating_sub(room(words.get()));
        Untrusted::new(text(words.get(), most.saturating_sub(form)))
    };
    let short = |words: &Untrusted<String>, most| Untrusted::new(name(words.get(), most));
    let event = match &event {
        AgentEvent::Told { input, text } => {
            AgentEvent::Told { input: *input, text: words(&event, text) }
        }
        AgentEvent::Said { text } => AgentEvent::Said { text: words(&event, text) },
        AgentEvent::TurnEnded { failed, summary } => {
            AgentEvent::TurnEnded { failed: *failed, summary: words(&event, summary) }
        }
        AgentEvent::Started { model, folder } => {
            let [model, folder] =
                [model, folder].map(|words| words.as_ref().map(|words| short(words, most / 3)));
            AgentEvent::Started { model, folder }
        }
        AgentEvent::ToolUsed { id, tool, input } => {
            let used = |input| AgentEvent::ToolUsed {
                id: short(id, TOOL_ROOM),
                tool: short(tool, TOOL_ROOM),
                input: Untrusted::new(Value::String(input)),
            };
            let form = written(&used(String::new()));
            used(text(&input.get().to_string(), most.saturating_sub(form)))
        }
        AgentEvent::ToolDone { id, ok } => {
            AgentEvent::ToolDone { id: short(id, TOOL_ROOM), ok: *ok }
        }
        AgentEvent::Asked { .. } => {
            let asked = AgentEntry { seq: entry, at: WallTime(0), event };
            let parts = question(&asked, most).map(|question| question.parts).unwrap_or_default();
            AgentEvent::Asked { parts }
        }
        // These are short.
        AgentEvent::Settled { .. } | AgentEvent::Ended { .. } | AgentEvent::Other => event,
    };
    MeshEntry { entry, ago_s, event }
}
