//! Reading what an agent did, for a recap or whole.

use eileen_contracts::ids::{AgentId, Untrusted, WallTime};
use eileen_contracts::mesh::{
    Agent, AgentEntry, AgentEvent, AgentPage, MAX_ENTRIES, MAX_WANT_ITEMS, ReadAgent, Want,
};
use eileen_contracts::tools::mesh::{MeshAgent, MeshEntry, MeshReadOutput};
use serde_json::Value;
use tokio::time::{Instant, timeout_at};

use super::fit::{halves, name, room, shares, text, written};
use super::list::seconds_since;
use super::recap::{Story, TOOL_ROOM, is_explained, question, was_told};
use super::wait::is_lost;
use super::{ask, spec};
use crate::backend::{MeshBackend, MeshError};
use crate::node::MachineId;

/// How far back a recap looks, in entries.
const WINDOW: u64 = 1024;
/// How many of the newest entries are read at first.
const USUAL: u64 = 64;
/// The most pages read in a row.
const MOST_PAGES: usize = 12;

/// What became of something an agent wanted.
pub(super) enum Wanted {
    /// It waits for it still, and says so in this entry.
    Open(AgentEntry),
    /// It does not any more. This is the agent as it is now.
    Over(Agent),
}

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

    /// At most `limit` entries: the first after `after`, or its newest. Without a limit that is as
    /// many as an answer holds, or as there is time to read until `by`.
    pub(super) async fn entries(
        self,
        after: Option<u64>,
        limit: Option<u16>,
        by: Instant,
    ) -> Result<AgentPage, MeshError> {
        let limit = limit.map(|limit| limit.clamp(1, MAX_ENTRIES));
        if let Some(after) = after {
            let page = self.page(after, limit.unwrap_or(MAX_ENTRIES));
            return ask(by, Box::pin(page)).await;
        }
        let newest = self.newest(limit.map_or(USUAL, u64::from));
        let mut page = ask(by, Box::pin(newest)).await?;
        let most = limit.map_or(usize::MAX, usize::from);
        let enough = |entries: &[AgentEntry]| entries.len() >= most || fill_an_answer(entries);
        let end = page.entries.first().map_or(0, |entry| entry.seq.saturating_sub(1));
        unless_lost(by, self.back(end, 0, &mut page.entries, enough)).await?;
        // It may have gone on while it was read.
        let over = page.entries.len().saturating_sub(most);
        page.entries.drain(..over);
        Ok(page)
    }

    /// Its newest entries, about `many`, or as many as a page brings.
    async fn newest(self, many: u64) -> Result<AgentPage, MeshError> {
        let look = self.page(u64::MAX, 1).await?;
        self.to_the_end(look, 0, many).await
    }

    /// What a recap of all since it was last told something is made of, as far back as there is
    /// time to read until `by`. `last` is its newest entry as far as is known.
    pub(super) async fn latest(self, last: u64, by: Instant) -> Result<Story, MeshError> {
        // One page shows most turns whole.
        let near = ask(by, Box::pin(self.since(Some(last.saturating_sub(USUAL))))).await?;
        let mut story = Story { after: 0, ..near };
        // What the person is asked for comes first.
        drop(timeout_at(by, self.what_it_wants(&mut story)).await);
        // It was ready, which is what ended the wait. So this is told even if it is lost meanwhile.
        drop(timeout_at(by, self.and_before(&mut story, was_told)).await);
        let mut story = story.since_it_was_told();
        drop(timeout_at(by, self.explain(&mut story)).await);
        Ok(story)
    }

    /// What a recap of all after `after` is made of, or of all it did, as far back as there is time
    /// to read until `by`.
    pub(super) async fn story(self, after: Option<u64>, by: Instant) -> Result<Story, MeshError> {
        let mut story = ask(by, Box::pin(self.since(after))).await?;
        // What the person is asked for comes first.
        unless_lost(by, self.what_it_wants(&mut story)).await?;
        // How the last turn went matters more than what is older.
        unless_lost(by, self.explain(&mut story)).await?;
        let mut story = story.with_all_that_was_read();
        unless_lost(by, self.and_before(&mut story, |_| false)).await?;
        // More may have failed among those.
        unless_lost(by, self.explain(&mut story)).await?;
        Ok(story)
    }

    /// Reads what the agent needs a permission for, unless that is among the story's entries. If it
    /// cannot be read, a recap says all the rest.
    async fn what_it_wants(self, story: &mut Story) -> Result<(), MeshError> {
        if let Some(number) = story.agent.wants.filter(|_| story.wanted.is_none()) {
            story.wanted = self.entry(number).await?;
        }
        Ok(())
    }

    /// Reads what came before the story's entries until that explains them.
    async fn explain(self, story: &mut Story) -> Result<(), MeshError> {
        let end = story.starts_after();
        let Story { entries, before, .. } = story;
        let end = before.first().map_or(end, |entry| entry.seq.saturating_sub(1));
        self.back(end, 0, before, |before| is_explained(entries, before)).await
    }

    /// The end of what a recap of all after `after` is made of: all of it, unless that is long.
    async fn since(self, after: Option<u64>) -> Result<Story, MeshError> {
        let from = after.unwrap_or(0);
        let page = self.page(from, MAX_ENTRIES).await?;
        let task = if after.is_some() { None } else { first_task(&page.entries) };
        let brings = many(&page.entries);
        let page = self.to_the_end(page, from, brings).await?;
        let asked = self.open(page.agent.question, &page).await?;
        let wants = page.agent.wants;
        let wanted = page.entries.iter().find(|entry| Some(entry.seq) == wants).cloned();
        let AgentPage { agent, entries, .. } = page;
        Ok(Story { agent, after: from, task, asked, wanted, entries, before: Vec::new() })
    }

    /// The entry with this number, which is still open: from the page, or else read by itself.
    async fn open(
        self,
        number: Option<u64>,
        page: &AgentPage,
    ) -> Result<Option<AgentEntry>, MeshError> {
        let Some(number) = number else { return Ok(None) };
        match page.entries.iter().find(|entry| entry.seq == number) {
            Some(open) => Ok(Some(open.clone())),
            None => self.entry(number).await,
        }
    }

    /// Reads what the story's entries leave out before them, until they are `enough`. A recap says
    /// how much is still left out.
    async fn and_before(
        self,
        story: &mut Story,
        enough: impl Fn(&[AgentEntry]) -> bool,
    ) -> Result<(), MeshError> {
        self.back(story.starts_after(), story.after, &mut story.entries, enough).await
    }

    /// Reads back from entry `end` until number `after`, or until that is `enough`, and puts it in
    /// front of `entries` page by page, [`WINDOW`] of them at most. A page that ends before those
    /// that are there already stays out, so that none is missing between two of them.
    async fn back(
        self,
        mut end: u64,
        after: u64,
        entries: &mut Vec<AgentEntry>,
        enough: impl Fn(&[AgentEntry]) -> bool,
    ) -> Result<(), MeshError> {
        let newest = entries.last().map_or(end, |entry| entry.seq);
        let oldest = after.max(newest.saturating_sub(WINDOW));
        // What is looked for is near in most cases, so the first page is a small one.
        let (mut wanted, mut brings) = (USUAL, u64::from(MAX_ENTRIES));
        for _ in 0..MOST_PAGES {
            if end <= oldest || enough(entries) {
                break;
            }
            let from = end.saturating_sub(wanted).max(oldest);
            let limit = u16::try_from(end - from).unwrap_or(MAX_ENTRIES);
            let mut page = self.page(from, limit).await?.entries;
            if page.last().is_some_and(|last| last.seq < end) {
                // No page brings more now: these entries are long, or the connection is slow.
                brings = many(&page);
                wanted = brings;
                continue;
            }
            page.retain(|entry| entry.seq <= end);
            // If not, its computer has none before these any more.
            let more = page.first().is_some_and(|first| first.seq == from + 1);
            page.append(entries);
            *entries = page;
            if !more {
                break;
            }
            (end, wanted) = (from, brings);
        }
        Ok(())
    }

    async fn entry(self, number: u64) -> Result<Option<AgentEntry>, MeshError> {
        let page = self.page(number.saturating_sub(1), 1).await?;
        Ok(page.entries.into_iter().find(|entry| entry.seq == number))
    }

    /// The entry with this number, in which the agent says what it wants.
    pub(super) async fn wanted(self, number: u64) -> Result<Wanted, MeshError> {
        let page = self.page(number.saturating_sub(1), 1).await?;
        if page.agent.wants != Some(number) {
            return Ok(Wanted::Over(page.agent));
        }
        let entry = page.entries.into_iter().find(|entry| entry.seq == number);
        entry.map(Wanted::Open).ok_or(MeshError::Unreadable)
    }

    /// `page`, which begins after `from`, and all that comes after it. Of more than `window`
    /// entries, or than a page brings now, it gives only the newest: without them an agent's old
    /// words would pass for its last ones.
    async fn to_the_end(
        self,
        mut page: AgentPage,
        from: u64,
        mut window: u64,
    ) -> Result<AgentPage, MeshError> {
        for _ in 1..MOST_PAGES {
            let end = page.entries.last().map_or(from, |entry| entry.seq);
            let last = page.agent.last;
            if end >= last {
                break;
            }
            let start = last.saturating_sub(window);
            if start > end {
                page.entries.clear();
            }
            let mut next = self.page(start.max(end), MAX_ENTRIES).await?;
            if next.entries.is_empty() {
                break;
            }
            window = window.min(many(&next.entries));
            page.entries.append(&mut next.entries);
            page = AgentPage { entries: page.entries, ..next };
        }
        Ok(page)
    }
}

/// Reads `more` until `by`. An answer can do without that, whatever keeps it from being read. But
/// when the agent is lost, nothing that was read before holds any more.
async fn unless_lost(
    by: Instant,
    more: impl Future<Output = Result<(), MeshError>>,
) -> Result<(), MeshError> {
    match timeout_at(by, more).await {
        Ok(Err(error)) if is_lost(&error) => Err(error),
        Ok(_) | Err(_) => Ok(()),
    }
}

fn many(entries: &[AgentEntry]) -> u64 {
    u64::try_from(entries.len()).unwrap_or(u64::MAX)
}

/// Whether an answer has no room for more than these.
fn fill_an_answer(entries: &[AgentEntry]) -> bool {
    entries.iter().map(|entry| written(&entry.event)).sum::<usize>() > halves(spec::ENTRIES)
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
        AgentEvent::Wants(want) => AgentEvent::Wants(wanted(want, most)),
        // These are short.
        AgentEvent::Settled { .. }
        | AgentEvent::Permitted { .. }
        | AgentEvent::Ended { .. }
        | AgentEvent::Other => event,
    };
    MeshEntry { entry, ago_s, event }
}

/// What an agent wants within `most`, each text of the call cut to a fair share. Why it has to ask
/// is left out.
fn wanted(want: &Want, most: usize) -> Want {
    let mut want = Want { why: Vec::new(), ..want.clone() };
    want.shows.truncate(MAX_WANT_ITEMS);
    want.needs.truncate(MAX_WANT_ITEMS);
    let short = |words: &Untrusted<String>, most| Untrusted::new(name(words.get(), most));
    (want.tool, want.folder) = (short(&want.tool, TOOL_ROOM), short(&want.folder, most / 8));
    for part in &mut want.shows {
        part.what = short(&part.what, TOOL_ROOM);
    }
    let wants: Vec<_> = want.shows.iter().map(|part| room(part.text.get())).collect();
    let form = written(&AgentEvent::Wants(want.clone())).saturating_sub(wants.iter().sum());
    let rooms = shares(&wants, most.saturating_sub(form));
    for (part, room) in want.shows.iter_mut().zip(rooms) {
        part.text = Untrusted::new(text(part.text.get(), room));
    }
    want
}
