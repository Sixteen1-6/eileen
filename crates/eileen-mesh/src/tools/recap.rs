//! What an agent did, in short. No model writes it: it is made of the agent's own entries, so it is
//! there at once, costs nothing, and says how much it leaves out.
//!
//! # Prior art
//!
//! Read on 2026-12-24:
//!
//! - Paseo's `activity-curator.ts` (bc15df2) gives a line for each thing an agent did, a tool's
//!   name and its input among them. Only the number of lines is bounded, so a long report makes a
//!   long answer. Taken: a tool is shown by its name and what it was used on.
//! - Codex's `wait_agent` (1c48bf8, `multi_agents/wait.rs`) gives an agent's last message whole,
//!   and nothing of how it got there. Taken: the last message is the agent's report.
//! - Better here: a recap keeps to the room it is given however much there is to tell, says how
//!   much it cut, counts the same use of a tool, and shows which uses failed.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::once;

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::mesh::{Agent, AgentEnd, AgentEntry, AgentEvent, AgentState, QuestionPart};
use eileen_contracts::tools::mesh::{MeshAgent, MeshQuestion, MeshRecap, MeshToolUse};
use serde_json::Value;

use super::fit::{name, room, shares, text, written};
use super::needs::{WANT_ROOM, want};

/// The most room for a tool's name.
pub(super) const TOOL_ROOM: usize = 80;
/// The most room for what a tool was used on.
const SUBJECT_ROOM: usize = 160;
/// How much longer the number of uses left out can get than the 0 it starts as.
const COUNT_ROOM: usize = 9;
/// The most parts of a question that are shown, and the most choices of a part. A node keeps no
/// more, but another computer may send anything.
const MOST_PARTS: usize = 16;

/// The arguments that say what a tool was used on, as Claude Code and Codex name them, the most
/// telling first.
const SUBJECTS: [&str; 9] = [
    "file_path",
    "notebook_path",
    "command",
    "cmd",
    "url",
    "query",
    "pattern",
    "path",
    "description",
];

/// What a recap is made of.
#[derive(Debug)]
pub(super) struct Story {
    /// The agent as it is now.
    pub(super) agent: Agent,
    /// The last number before what was asked for.
    pub(super) after: u64,
    /// Its first task, when that was asked for and the entries do not reach back to it.
    pub(super) task: Option<Untrusted<String>>,
    /// The entry that asks its open question.
    pub(super) asked: Option<AgentEntry>,
    /// The entry that says what it waits for the person's permission for.
    pub(super) wanted: Option<AgentEntry>,
    /// What it did, oldest first.
    pub(super) entries: Vec<AgentEntry>,
    /// What it did before that, as far as it was read. A recap does not cover it, but it says which
    /// tool it was that failed only now, and how the last turn went when none began since.
    pub(super) before: Vec<AgentEntry>,
}

impl Story {
    /// What is left to say of an agent that could be seen but not read: that all it did is not
    /// covered.
    pub(super) const fn unread(agent: Agent) -> Self {
        let entries = Vec::new();
        let (task, asked, wanted) = (None, None, None);
        Self { agent, after: 0, task, asked, wanted, entries, before: Vec::new() }
    }

    /// The same from the last message on that the agent was given. When that is not among the
    /// entries, all before them counts as not covered.
    pub(super) fn since_it_was_told(mut self) -> Self {
        let told = last_told(&self.entries);
        if let Some(at) = told {
            self.before = self.entries.drain(..at).collect();
        }
        let first = self.entries.first().filter(|_| told.is_some());
        self.after = first.map_or(0, |entry| entry.seq.saturating_sub(1));
        self.task = None;
        self
    }

    /// The same with what was read before its entries among them, as far as it was asked for.
    pub(super) fn with_all_that_was_read(mut self) -> Self {
        let not_asked_for = self.before.partition_point(|entry| entry.seq <= self.after);
        let mut entries = self.before.split_off(not_asked_for);
        entries.append(&mut self.entries);
        self.entries = entries;
        self
    }

    /// The number its entries start after.
    pub(super) fn starts_after(&self) -> u64 {
        let first = self.entries.first().map(|entry| entry.seq.saturating_sub(1));
        first.unwrap_or_else(|| self.after.min(self.agent.last))
    }

    /// The recap, within `most`. `agent` is this agent as the tools show it `now`.
    pub(super) fn recap(&self, agent: MeshAgent, now: WallTime, most: usize) -> MeshRecap {
        let (gist, past) = (Gist::of(&self.entries), Gist::of(&self.before));
        // When it is gone and cannot be read, at least that is known.
        let gone = (self.agent.state == AgentState::Ended).then_some(AgentEnd::Other);
        // With nothing new, what is covered ends where the caller already was.
        let until = match self.entries.last() {
            Some(entry) => entry.seq,
            None => self.after.min(self.agent.last),
        };
        // While no turn began or ended, the last one is still the one before. But nobody knows that
        // while anything after `until` is unread.
        let turn = gist.turn.or(past.turn).filter(|_| until >= self.agent.last);
        let error = turn.and_then(Result::err).filter(|words| !is_blank(words));
        let said = error.or(gist.said);
        let newest = self.entries.last().map_or(self.agent.last, |entry| entry.seq);
        let covered = u64::try_from(self.entries.len()).unwrap_or(u64::MAX);
        let mut recap = MeshRecap {
            agent,
            task: None,
            told: None,
            question: None,
            wants: None,
            said: None,
            failed: turn.map(|turn| turn.is_err()),
            ended: gist.ended.or(past.ended).or(gone),
            tools: Vec::new(),
            more_tools: 0,
            until,
            older: newest.saturating_sub(self.after).saturating_sub(covered),
        };
        let (task, uses) = (self.task.as_ref().or(gist.task), self.uses());
        let whole = most.saturating_sub(written(&recap) + COUNT_ROOM);
        let mut left = Room(whole);
        // Its caller wrote these, so that a part of them is enough.
        let few = whole / 8;
        let wants = |words: Option<&Untrusted<String>>| words.map_or(0, |words| room(words.get()));
        let report = wants(said);
        let tools = uses.iter().map(|used| written(used) + 1).sum::<usize>();
        let others = wants(task).min(few) + wants(gist.told).min(few) + tools + report;
        // An open question comes first, since the agent does nothing before it is answered, and the
        // agent's report last. Both the question and the tools have a share, and beside it what
        // those after them do not want.
        let share = (whole / 2).max(whole.saturating_sub(others));
        recap.question = self.asked.as_ref().and_then(|asked| question(asked, share));
        left.spend(written(&recap.question));
        let share = WANT_ROOM.min(left.0 / 4);
        recap.wants = self.wanted.as_ref().and_then(|wanted| want(wanted, now, share));
        left.spend(written(&recap.wants));
        recap.task = left.text(task, few);
        recap.told = left.text(gist.told, few);
        let share = (left.0 / 3).max(left.0.saturating_sub(report));
        (recap.tools, recap.more_tools) = left.tools(uses, share);
        recap.said = left.text(said, left.0);
        recap
    }

    /// The tools it used, the latest first, each way of using one counted. One that failed only now
    /// is among them, though it began before.
    fn uses(&self) -> Vec<MeshToolUse> {
        let (failed, late) = (failures(&self.entries), late_failures(&self.entries));
        let is_late = |entry: &&AgentEntry| begun(entry).is_some_and(|id| late.contains(id));
        let before = self.before.iter().filter(is_late);
        let mut uses: Vec<MeshToolUse> = Vec::new();
        let mut places = BTreeMap::new();
        for entry in before.chain(&self.entries).rev() {
            let AgentEvent::ToolUsed { id, tool, input } = &entry.event else { continue };
            let on = subject(input.get());
            let place = *places.entry((tool, on.clone())).or_insert(uses.len());
            let broke = u32::from(failed.contains(id));
            if let Some(used) = uses.get_mut(place) {
                used.times = used.times.saturating_add(1);
                used.failed = used.failed.saturating_add(broke);
            } else {
                let tool = Untrusted::new(name(tool.get(), TOOL_ROOM));
                let on = on.map(|on| Untrusted::new(name(&on, SUBJECT_ROOM)));
                uses.push(MeshToolUse { tool, on, times: 1, failed: broke });
            }
        }
        uses
    }
}

/// Whether `entries` say, with those `before` them, which tools failed and how the last turn went.
pub(super) fn is_explained(entries: &[AgentEntry], before: &[AgentEntry]) -> bool {
    let begun: BTreeSet<_> = before.iter().filter_map(begun).collect();
    let last_turn = Gist::of(entries).turn.or_else(|| Gist::of(before).turn);
    last_turn.is_some() && late_failures(entries).is_subset(&begun)
}

/// Whether the agent was given a message among these.
pub(super) fn was_told(entries: &[AgentEntry]) -> bool {
    last_told(entries).is_some()
}

fn last_told(entries: &[AgentEntry]) -> Option<usize> {
    entries.iter().rposition(|entry| matches!(entry.event, AgentEvent::Told { .. }))
}

/// The use of a tool that begins with an entry.
const fn begun(entry: &AgentEntry) -> Option<&Untrusted<String>> {
    if let AgentEvent::ToolUsed { id, .. } = &entry.event { Some(id) } else { None }
}

/// The uses of tools that failed among these.
fn failures(entries: &[AgentEntry]) -> BTreeSet<&Untrusted<String>> {
    let failed = entries.iter().filter_map(|entry| {
        if let AgentEvent::ToolDone { id, ok: false } = &entry.event { Some(id) } else { None }
    });
    failed.collect()
}

/// The uses of tools that failed among these and began before them.
fn late_failures(entries: &[AgentEntry]) -> BTreeSet<&Untrusted<String>> {
    let mut late = failures(entries);
    for id in entries.iter().filter_map(begun) {
        late.remove(id);
    }
    late
}

/// The room that is left.
struct Room(usize);

impl Room {
    const fn spend(&mut self, room: usize) {
        self.0 = self.0.saturating_sub(room);
    }

    fn text(
        &mut self,
        words: Option<&Untrusted<String>>,
        most: usize,
    ) -> Option<Untrusted<String>> {
        let words = text(words?.get(), most.min(self.0));
        self.spend(room(&words));
        Some(Untrusted::new(words))
    }

    /// As many uses as have room, and how many there are beside them.
    fn tools(&mut self, uses: Vec<MeshToolUse>, most: usize) -> (Vec<MeshToolUse>, u32) {
        let mut left = Self(most);
        let (mut shown, mut more) = (Vec::new(), 0_u32);
        for used in uses {
            // With the comma after it.
            let room = written(&used) + 1;
            // Once one has no room, the ones before it are only counted.
            if more == 0 && room <= left.0 {
                left.spend(room);
                self.spend(room);
                shown.push(used);
            } else {
                more = more.saturating_add(used.times);
            }
        }
        (shown, more)
    }
}

/// What the entries come to.
#[derive(Default)]
struct Gist<'a> {
    task: Option<&'a Untrusted<String>>,
    told: Option<&'a Untrusted<String>>,
    /// What it wrote last itself.
    said: Option<&'a Untrusted<String>>,
    /// The last turn, when one began or ended among them: the error it ended in, if it did. So an
    /// error is forgotten once another turn begins.
    turn: Option<Result<(), &'a Untrusted<String>>>,
    ended: Option<AgentEnd>,
}

impl<'a> Gist<'a> {
    fn of(entries: &'a [AgentEntry]) -> Self {
        let mut gist = Self::default();
        for entry in entries {
            match &entry.event {
                AgentEvent::Told { input, text } => {
                    let place = if input.is_none() { &mut gist.task } else { &mut gist.told };
                    *place = Some(text);
                }
                AgentEvent::Said { text } => gist.said = Some(text),
                AgentEvent::TurnEnded { failed: false, summary } if !is_blank(summary) => {
                    gist.said = Some(summary);
                }
                AgentEvent::Ended { reason } => gist.ended = Some(*reason),
                AgentEvent::Started { .. }
                | AgentEvent::ToolUsed { .. }
                | AgentEvent::ToolDone { .. }
                | AgentEvent::Asked { .. }
                | AgentEvent::Settled { .. }
                | AgentEvent::Wants(_)
                | AgentEvent::Permitted { .. }
                | AgentEvent::TurnEnded { .. }
                | AgentEvent::Other => {}
            }
            match &entry.event {
                AgentEvent::TurnEnded { failed: true, summary } => gist.turn = Some(Err(summary)),
                // Another turn has begun, or has ended well.
                AgentEvent::TurnEnded { failed: false, .. }
                | AgentEvent::Told { .. }
                | AgentEvent::Said { .. }
                | AgentEvent::ToolUsed { .. }
                | AgentEvent::Asked { .. }
                | AgentEvent::Wants(_) => gist.turn = Some(Ok(())),
                // A tool may outlast the turn that used it.
                AgentEvent::ToolDone { .. }
                | AgentEvent::Started { .. }
                | AgentEvent::Settled { .. }
                | AgentEvent::Permitted { .. }
                | AgentEvent::Ended { .. }
                | AgentEvent::Other => {}
            }
        }
        gist
    }
}

fn is_blank(words: &Untrusted<String>) -> bool {
    words.get().trim().is_empty()
}

/// What a tool was used on, in one line: the argument that tells most, or else its first text.
fn subject(input: &Value) -> Option<String> {
    let words = match input {
        Value::Object(fields) => SUBJECTS
            .iter()
            .find_map(|&name| words(fields.get(name)?))
            .or_else(|| fields.values().find_map(words))?,
        // The start of an input that was too long for its node to keep.
        Value::String(start) => start.clone(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => return None,
    };
    let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then_some(line)
}

/// An argument that is words, or a command given as a list of them.
fn words(argument: &Value) -> Option<String> {
    match argument {
        Value::String(words) => Some(words.clone()),
        Value::Array(words) => {
            words.iter().map(Value::as_str).collect::<Option<Vec<_>>>().map(|words| words.join(" "))
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Object(_) => None,
    }
}

/// A question within `most`, each of its texts cut to a fair share.
pub(super) fn question(asked: &AgentEntry, most: usize) -> Option<MeshQuestion> {
    let AgentEvent::Asked { parts } = &asked.event else { return None };
    let mut parts: Vec<_> = parts.iter().take(MOST_PARTS).cloned().collect();
    for part in &mut parts {
        part.choices.truncate(MOST_PARTS);
    }
    let mut question = MeshQuestion { question: asked.seq, parts };
    let (wants, form) = loop {
        let texts = question.parts.iter().flat_map(texts);
        let wants: Vec<_> = texts.map(|words| room(words.get())).collect();
        let form = written(&question).saturating_sub(wants.iter().sum());
        // So many parts that not even their empty form fits.
        if form <= most || question.parts.pop().is_none() {
            break (wants, form);
        }
    };
    let mut rooms = shares(&wants, most.saturating_sub(form)).into_iter();
    for part in &mut question.parts {
        for words in once(&mut part.text).chain(&mut part.choices) {
            *words = Untrusted::new(text(words.get(), rooms.next().unwrap_or(0)));
        }
    }
    Some(question)
}

fn texts(part: &QuestionPart) -> impl Iterator<Item = &Untrusted<String>> {
    once(&part.text).chain(&part.choices)
}
