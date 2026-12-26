//! One agent's numbered entries, bounded.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::mesh::{
    AgentEntry, AgentEvent, MAX_TEXT_BYTES, MAX_WANT_BYTES, MAX_WANT_ITEMS, QuestionPart, Want,
};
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
/// How long each text in a tool's input may still be when the whole is too long, and how many items
/// each list may have: the most that makes it fit.
const MOST_IN_INPUT: [(usize, usize); 5] =
    [(4096, usize::MAX), (1024, usize::MAX), (128, usize::MAX), (128, 32), (128, 4)];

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

/// The event within the limits of the contract. What an agent says is kept whole, in several
/// entries; the rest is cut, and says so.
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
                let text = cut_to(text.get(), MAX_TEXT_BYTES.min(left));
                left = left.saturating_sub(text.len());
                Untrusted::new(text)
            };
            let part = |part: &QuestionPart| QuestionPart {
                text: cut(&part.text),
                choices: part.choices.iter().take(MAX_PARTS).map(&mut cut).collect(),
            };
            AgentEvent::Asked { parts: parts.iter().take(MAX_PARTS).map(part).collect() }
        }
        // A part of it is nothing that anybody can say yes to.
        AgentEvent::Wants(want) if !is_within(&want) => AgentEvent::Other,
        event @ (AgentEvent::Settled { .. }
        | AgentEvent::Wants(_)
        | AgentEvent::Permitted { .. }
        | AgentEvent::Ended { .. }
        | AgentEvent::Other) => event,
    }
}

/// Whether a want is within the limits of the contract.
pub(crate) fn is_within(want: &Want) -> bool {
    let Want { tool, folder, shows, needs, covers: _, why, waits_s: _ } = want;
    let shown = shows.iter().flat_map(|part| [&part.what, &part.text]);
    let reasons = why.iter().flat_map(|why| [&why.rule, &why.text].into_iter().chain(&why.about));
    let texts = [tool, folder].into_iter().chain(shown).chain(reasons);
    let bytes = texts.map(|text| text.get().len()).fold(0_usize, usize::saturating_add);
    let items = [shows.len(), needs.len(), why.len()];
    bytes <= MAX_WANT_BYTES && items.iter().all(|items| *items <= MAX_WANT_ITEMS)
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
    Untrusted::new(cut_to(text.get(), MAX_TEXT_BYTES))
}

/// `text` within `limit` bytes. Of a longer one its start and its end, which says what a report
/// came to, and between them how much is left out, so that nobody takes that for all of it.
fn cut_to(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mark = |left_out| format!(" [... {left_out} characters left out ...] ");
    let all = text.chars().count();
    // No mark is longer than the one that says that all is left out.
    let Some(rest) = limit.checked_sub(mark(all).len()) else { return "…".to_owned() };
    let start = head(text, rest.div_ceil(2));
    let end = text.ceil_char_boundary(text.len().saturating_sub(rest / 2));
    let end = text.get(end..).unwrap_or_default();
    let kept = start.chars().count() + end.chars().count();
    format!("{start}{}{end}", mark(all.saturating_sub(kept)))
}

fn cut_id(id: &Untrusted<String>) -> Untrusted<String> {
    Untrusted::new(head(id.get(), MAX_ID_BYTES).to_owned())
}

/// A tool's input as it is. When it is too long, its long texts are cut, and then its long lists,
/// so that the short ones still say what the tool was used on. When that is not enough, or it is
/// nested too deeply, it is its JSON text, cut like any other. So is an input that is one text.
fn cut_value(input: Untrusted<Value>) -> Untrusted<Value> {
    // It counts without its quotes and escapes, so that one that was cut is not cut again.
    if let Value::String(text) = input.get() {
        return Untrusted::new(Value::String(cut_to(text, MAX_TEXT_BYTES)));
    }
    let text = input.get().to_string();
    if fits_in(input.get(), MAX_NESTING) {
        if text.len() <= MAX_TEXT_BYTES {
            return input;
        }
        for most in MOST_IN_INPUT {
            let shorter = shortened(input.get(), most);
            if shorter.to_string().len() <= MAX_TEXT_BYTES {
                return Untrusted::new(shorter);
            }
        }
    }
    Untrusted::new(Value::String(cut_to(&text, MAX_TEXT_BYTES)))
}

/// `value` with the start of each text of more than `bytes` and of each list of more than `items`,
/// and a mark where it is cut.
fn shortened(value: &Value, (bytes, items): (usize, usize)) -> Value {
    let inside = |value: &Value| shortened(value, (bytes, items));
    match value {
        Value::String(text) if text.len() > bytes => {
            Value::String(format!("{}…", head(text, bytes)))
        }
        Value::Array(list) => {
            let mark = (list.len() > items).then(|| Value::String("…".to_owned()));
            Value::Array(list.iter().take(items).map(inside).chain(mark).collect())
        }
        Value::Object(fields) => {
            let field = |(name, field): (&String, &Value)| (name.clone(), inside(field));
            Value::Object(fields.iter().map(field).collect())
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => value.clone(),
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
