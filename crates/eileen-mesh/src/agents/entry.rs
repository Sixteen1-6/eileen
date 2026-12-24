//! One agent's numbered entries, bounded.

use std::collections::{BTreeMap, VecDeque};

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::mesh::{AgentEntry, AgentEvent, MAX_TEXT_BYTES, QuestionPart};
use serde_json::Value;

use super::{KEPT_BYTES, KEPT_ENTRIES};

/// The most bytes of entries in one page, and of all texts of a question. With their JSON escapes,
/// up to six bytes for one, both stay within a message.
const PAGE_BYTES: usize = 128 * 1024;
/// The most parts of a question, and choices of a part.
const MAX_PARTS: usize = 16;
/// The longest id or name a vendor gives.
const MAX_ID_BYTES: usize = 256;
/// The deepest nesting of a tool's input. A reader takes 128 levels, those of the message around it
/// among them, and a message past that ends the connection.
const MAX_NESTING: usize = 32;

#[derive(Debug, Default)]
pub(super) struct Journal {
    /// With what each weighs.
    entries: VecDeque<(AgentEntry, usize)>,
    bytes: usize,
    last: u64,
}

impl Journal {
    /// The newest entry's number, 0 for none.
    pub(super) const fn last(&self) -> u64 {
        self.last
    }

    /// The oldest kept entry's number, or the next one's when none is kept.
    pub(super) fn first_kept(&self) -> u64 {
        self.entries.front().map_or_else(|| self.last.saturating_add(1), |(entry, _)| entry.seq)
    }

    /// Numbers an event, in as many entries as its text needs.
    pub(super) fn add(&mut self, event: AgentEvent, at: WallTime) -> Vec<AgentEntry> {
        let events = bounded(event);
        events.into_iter().map(|event| self.push(event, at)).collect()
    }

    fn push(&mut self, event: AgentEvent, at: WallTime) -> AgentEntry {
        self.last = self.last.saturating_add(1);
        let entry = AgentEntry { seq: self.last, at, event };
        let bytes = weight(&entry.event);
        self.bytes = self.bytes.saturating_add(bytes);
        self.entries.push_back((entry.clone(), bytes));
        while self.entries.len() > KEPT_ENTRIES || self.bytes > KEPT_BYTES {
            let Some((_, bytes)) = self.entries.pop_front() else { break };
            self.bytes = self.bytes.saturating_sub(bytes);
        }
        entry
    }

    /// Up to `limit` entries after number `after`, at least one if there is one: of the dropped
    /// ones those in `open`, and then the kept ones.
    pub(super) fn after(
        &self,
        after: u64,
        limit: usize,
        open: &BTreeMap<u64, AgentEntry>,
    ) -> Vec<AgentEntry> {
        let mut bytes = 0_usize;
        let from = self.entries.partition_point(|(entry, _)| entry.seq <= after);
        let kept = self.entries.range(from..).map(|(entry, bytes)| (entry, *bytes));
        let first_kept = self.first_kept();
        open.values()
            .filter(|asked| asked.seq > after && asked.seq < first_kept)
            .map(|asked| (asked, weight(&asked.event)))
            .chain(kept)
            .take(limit)
            .take_while(|(_, more)| {
                let first = bytes == 0;
                bytes = bytes.saturating_add(*more);
                first || bytes <= PAGE_BYTES
            })
            .map(|(entry, _)| entry.clone())
            .collect()
    }
}

/// What an event weighs, near enough: its JSON's length.
fn weight(event: &AgentEvent) -> usize {
    serde_json::to_vec(event).map_or(MAX_TEXT_BYTES, |json| json.len())
}

/// The event within the limits of the contract. Words are kept whole, in several entries; the
/// rest is cut.
fn bounded(event: AgentEvent) -> Vec<AgentEvent> {
    if let AgentEvent::Said { text } = &event {
        let said = |text: &str| AgentEvent::Said { text: Untrusted::new(text.to_owned()) };
        return parts(text.get()).map(said).collect();
    }
    vec![within(event)]
}

/// The event with all that is past the limits of the contract cut off. One that is within them
/// stays as it is, so whoever reads what another computer says can apply it again.
pub(crate) fn within(event: AgentEvent) -> AgentEvent {
    match event {
        AgentEvent::Said { text } => AgentEvent::Said { text: cut(&text) },
        AgentEvent::Told { input, text } => AgentEvent::Told { input, text: cut(&text) },
        AgentEvent::Started { model, folder } => {
            let [model, folder] = [model, folder].map(|text| text.as_ref().map(cut));
            AgentEvent::Started { model, folder }
        }
        AgentEvent::TurnEnded { failed, summary } => {
            AgentEvent::TurnEnded { failed, summary: cut(&summary) }
        }
        AgentEvent::ToolUsed { id, tool, input } => {
            AgentEvent::ToolUsed { id: cut_id(&id), tool: cut_id(&tool), input: cut_value(input) }
        }
        AgentEvent::ToolDone { id, ok } => AgentEvent::ToolDone { id: cut_id(&id), ok },
        AgentEvent::Asked { parts } => {
            let mut left = PAGE_BYTES;
            let mut cut = |text: &Untrusted<String>| {
                let text = head(text.get(), MAX_TEXT_BYTES.min(left));
                left = left.saturating_sub(text.len());
                Untrusted::new(text.to_owned())
            };
            let part = |part: &QuestionPart| QuestionPart {
                text: cut(&part.text),
                choices: part.choices.iter().take(MAX_PARTS).map(&mut cut).collect(),
            };
            AgentEvent::Asked { parts: parts.iter().take(MAX_PARTS).map(part).collect() }
        }
        event @ (AgentEvent::Settled { .. } | AgentEvent::Ended { .. } | AgentEvent::Other) => {
            event
        }
    }
}

/// `text` in pieces that fit an entry; none for an empty one.
fn parts(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        let piece = head(text, MAX_TEXT_BYTES);
        text = text.get(piece.len()..)?;
        (!piece.is_empty()).then_some(piece)
    })
}

fn head(text: &str, limit: usize) -> &str {
    text.get(..text.floor_char_boundary(limit)).unwrap_or_default()
}

fn cut(text: &Untrusted<String>) -> Untrusted<String> {
    Untrusted::new(head(text.get(), MAX_TEXT_BYTES).to_owned())
}

fn cut_id(id: &Untrusted<String>) -> Untrusted<String> {
    Untrusted::new(head(id.get(), MAX_ID_BYTES).to_owned())
}

/// A tool's input as it is, or the start of its text when it is too long or nested too deeply.
fn cut_value(input: Untrusted<Value>) -> Untrusted<Value> {
    // A text counts without its quotes and escapes, so that one that was cut is not cut again.
    let text = input.get().as_str().map_or_else(|| input.get().to_string(), str::to_owned);
    if text.len() <= MAX_TEXT_BYTES && fits_in(input.get(), MAX_NESTING) {
        input
    } else {
        Untrusted::new(Value::String(head(&text, MAX_TEXT_BYTES).to_owned()))
    }
}

/// Whether `value` is nested at most `levels` deep.
fn fits_in(value: &Value, levels: usize) -> bool {
    let inside = |value: &Value| levels.checked_sub(1).is_some_and(|levels| fits_in(value, levels));
    match value {
        Value::Array(items) => items.iter().all(inside),
        Value::Object(fields) => fields.values().all(inside),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => true,
    }
}
