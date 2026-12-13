//! The event shapes `cargo xtask contract-claude` compares (BUILD.md section 6.5): the fields
//! each kind of stream-json line carries and the JSON types of their values, gathered from the
//! recorded scripts in `tests/harness-scripts/` on one side and from a run of the real CLI on
//! the other, and the differences between the two. A drift here is how a CLI release that
//! renames, drops or retypes a field the parser reads shows up before a session misreads it.
//!
//! - A line's kind is its `type`, with the `subtype` of a `system` or `result` line, the
//!   `event.type` of a `stream_event`, and the `request.subtype` or `response.subtype` of a
//!   control line, each cut at [`stream::MAX_KIND_BYTES`] with anything but printable ASCII
//!   shown as `?`. A line that is not a JSON object with a string `type` is counted, not shaped.
//! - A path names a field from the line's top: object keys, `[]` for the elements of an array,
//!   and `{}` for the values of an object whose keys are data (the tool use ids of
//!   `wire_tool_inputs`, the model ids of `modelUsage`). Values the model or a tool writes
//!   (tool inputs, `tool_use_result`) are recorded by their type only, never entered, so two
//!   runs of one script that called a tool with other arguments have one shape.
//! - What a live run sends is untrusted: lines are capped at [`stream::MAX_LINE_BYTES`] before
//!   they are parsed, keys at [`MAX_KEY_BYTES`], nesting at [`MAX_DEPTH`], and each side keeps
//!   at most [`MAX_KINDS`] kinds and [`MAX_PATHS`] paths per kind. A side that reached a cap is
//!   marked, and the comparison reports it, since what was left out was not compared.
//! - [`compare`] reports a recorded field that the live run no longer sends, or sends with a
//!   type the recordings never had, as breaking, and new fields and kinds of line as additions
//!   to look at. A field under an array that was empty in every live line, or under a value
//!   whose type already changed, is not reported again.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;

use eileen_contracts::record::StubScriptLine;
use serde_json::Value;

use crate::stream;

/// The most bytes of an object key a path keeps.
pub const MAX_KEY_BYTES: usize = 64;

/// How deep a value is entered. A value deeper than this is recorded by its type only, and the
/// side is marked capped.
pub const MAX_DEPTH: usize = 24;

/// The most kinds of line one side keeps.
pub const MAX_KINDS: usize = 256;

/// The most paths one kind of line keeps.
pub const MAX_PATHS: usize = 1024;

/// Objects whose keys are data, not field names: each value is shaped under `{}`.
const DATA_KEYED: &[&[Seg<'static>]] =
    &[&[Seg::Key("wire_tool_inputs")], &[Seg::Key("modelUsage")]];

/// Values the model or a tool writes, recorded by their type only.
const OPAQUE: &[&[Seg<'static>]] = &[
    &[Seg::Key("message"), Seg::Key("content"), Seg::Elem, Seg::Key("input")],
    &[Seg::Key("wire_tool_inputs"), Seg::Value],
    &[Seg::Key("permission_denials"), Seg::Elem, Seg::Key("tool_input")],
    &[Seg::Key("tool_use_result")],
    &[Seg::Key("event"), Seg::Key("content_block"), Seg::Key("input")],
    &[Seg::Key("request"), Seg::Key("input")],
];

/// One step of a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Seg<'a> {
    /// An object's field.
    Key(&'a str),
    /// The elements of an array.
    Elem,
    /// The values of an object whose keys are data.
    Value,
}

/// One step of a stored path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Key(String),
    Elem,
    Value,
}

impl Step {
    fn as_seg(&self) -> Seg<'_> {
        match self {
            Self::Key(key) => Seg::Key(key),
            Self::Elem => Seg::Elem,
            Self::Value => Seg::Value,
        }
    }
}

/// A field's place in a line, from the top.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Path(Vec<Step>);

impl Path {
    fn matches(&self, pattern: &[Seg<'_>]) -> bool {
        self.0.len() == pattern.len() && self.0.iter().zip(pattern).all(|(s, p)| s.as_seg() == *p)
    }

    fn parent(&self) -> Option<Self> {
        let (_, rest) = self.0.split_last()?;
        Some(Self(rest.to_vec()))
    }

    fn last(&self) -> Option<&Step> {
        self.0.last()
    }

    fn child(&self, step: Step) -> Self {
        let mut steps = self.0.clone();
        steps.push(step);
        Self(steps)
    }
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("(the line)");
        }
        for (i, step) in self.0.iter().enumerate() {
            match step {
                Step::Key(key) => {
                    if i > 0 {
                        f.write_str(".")?;
                    }
                    if is_plain(key) {
                        f.write_str(key)?;
                    } else {
                        write!(f, "{key:?}")?;
                    }
                }
                Step::Elem => f.write_str("[]")?,
                Step::Value => f.write_str("{}")?,
            }
        }
        Ok(())
    }
}

/// Whether a key prints as itself in a path, without quotes.
fn is_plain(key: &str) -> bool {
    !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The JSON types a field was seen with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kinds(u8);

impl Kinds {
    const NULL: u8 = 1;
    const BOOL: u8 = 2;
    const NUMBER: u8 = 4;
    const STRING: u8 = 8;
    const ARRAY: u8 = 16;
    const OBJECT: u8 = 32;
    const NAMES: [(u8, &'static str); 6] = [
        (Self::NULL, "null"),
        (Self::BOOL, "bool"),
        (Self::NUMBER, "number"),
        (Self::STRING, "string"),
        (Self::ARRAY, "array"),
        (Self::OBJECT, "object"),
    ];

    const fn of(value: &Value) -> Self {
        Self(match value {
            Value::Null => Self::NULL,
            Value::Bool(_) => Self::BOOL,
            Value::Number(_) => Self::NUMBER,
            Value::String(_) => Self::STRING,
            Value::Array(_) => Self::ARRAY,
            Value::Object(_) => Self::OBJECT,
        })
    }

    const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// The types in `self` that `other` lacks.
    const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    const fn is_empty(self) -> bool {
        self.0 == 0
    }

    const fn has_object(self) -> bool {
        self.0 & Self::OBJECT != 0
    }
}

impl fmt::Display for Kinds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for (bit, name) in Self::NAMES {
            if self.0 & bit != 0 {
                if !first {
                    f.write_str("|")?;
                }
                f.write_str(name)?;
                first = false;
            }
        }
        Ok(())
    }
}

/// The shapes of the lines one side sent: for each kind of line, every path seen and its types.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shapes {
    kinds: BTreeMap<String, BTreeMap<Path, Kinds>>,
    not_events: u32,
    capped: bool,
}

impl Shapes {
    /// No lines yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The `event` lines of a harness script, one [`StubScriptLine`] per line.
    ///
    /// # Errors
    ///
    /// [`ContractError::Script`] names the first line that is not a [`StubScriptLine`].
    pub fn from_script(text: &str) -> Result<Self, ContractError> {
        let mut shapes = Self::new();
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<StubScriptLine>(line) {
                Ok(StubScriptLine::Event { json }) => shapes.add_value(&json),
                Ok(_) => {}
                Err(_) => return Err(ContractError::Script { line: index.saturating_add(1) }),
            }
        }
        Ok(shapes)
    }

    /// One line as the CLI wrote it, with or without its line ending.
    pub fn add_line(&mut self, line: &[u8]) {
        if line.len() > stream::MAX_LINE_BYTES {
            self.not_events = self.not_events.saturating_add(1);
            return;
        }
        match serde_json::from_slice::<Value>(line) {
            Ok(value) => self.add_value(&value),
            Err(_) => self.not_events = self.not_events.saturating_add(1),
        }
    }

    /// One parsed line.
    pub fn add_value(&mut self, value: &Value) {
        let Some(kind) = kind_of(value) else {
            self.not_events = self.not_events.saturating_add(1);
            return;
        };
        if !self.kinds.contains_key(&kind) && self.kinds.len() >= MAX_KINDS {
            self.capped = true;
            return;
        }
        let paths = self.kinds.entry(kind).or_default();
        let mut capped = false;
        walk(value, &Path::default(), 0, paths, &mut capped);
        self.capped |= capped;
    }

    /// The lines that were not a JSON object with a string `type`.
    #[must_use]
    pub const fn not_events(&self) -> u32 {
        self.not_events
    }

    /// Whether a cap left part of what was sent out.
    #[must_use]
    pub const fn capped(&self) -> bool {
        self.capped
    }

    /// The kinds of line seen, in order.
    pub fn kinds(&self) -> impl Iterator<Item = &str> {
        self.kinds.keys().map(String::as_str)
    }

    /// Adds every line `other` saw, as if this side had seen them too.
    pub fn merge(&mut self, other: &Self) {
        for (kind, paths) in &other.kinds {
            if !self.kinds.contains_key(kind) && self.kinds.len() >= MAX_KINDS {
                self.capped = true;
                continue;
            }
            let mine = self.kinds.entry(kind.clone()).or_default();
            for (path, kinds) in paths {
                self.capped |= !add_path(mine, path, *kinds);
            }
        }
        self.not_events = self.not_events.saturating_add(other.not_events);
        self.capped |= other.capped;
    }
}

/// Records `path` with `kinds`. False when the kind already holds [`MAX_PATHS`] other paths.
fn add_path(paths: &mut BTreeMap<Path, Kinds>, path: &Path, kinds: Kinds) -> bool {
    if let Some(seen) = paths.get_mut(path) {
        *seen = seen.with(kinds);
        return true;
    }
    if paths.len() >= MAX_PATHS {
        return false;
    }
    paths.insert(path.clone(), kinds);
    true
}

/// Records `value` at `path` and, unless it is opaque or too deep, everything under it.
fn walk(
    value: &Value,
    path: &Path,
    depth: usize,
    paths: &mut BTreeMap<Path, Kinds>,
    capped: &mut bool,
) {
    if !add_path(paths, path, Kinds::of(value)) {
        *capped = true;
        return;
    }
    if OPAQUE.iter().any(|pattern| path.matches(pattern)) {
        return;
    }
    let children: Vec<(Step, &Value)> = match value {
        Value::Array(items) => items.iter().map(|item| (Step::Elem, item)).collect(),
        Value::Object(map) if DATA_KEYED.iter().any(|pattern| path.matches(pattern)) => {
            map.values().map(|item| (Step::Value, item)).collect()
        }
        Value::Object(map) => map
            .iter()
            .map(|(key, item)| (Step::Key(cut(key, MAX_KEY_BYTES).to_owned()), item))
            .collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Vec::new(),
    };
    if children.is_empty() {
        return;
    }
    if depth >= MAX_DEPTH {
        *capped = true;
        return;
    }
    for (step, item) in children {
        walk(item, &path.child(step), depth.saturating_add(1), paths, capped);
    }
}

/// The kind of a line, or None when it is not an object with a string `type`.
fn kind_of(value: &Value) -> Option<String> {
    let kind = value.get("type")?.as_str()?;
    let sub = match kind {
        "stream_event" => value.pointer("/event/type"),
        "control_request" => value.pointer("/request/subtype"),
        "control_response" => value.pointer("/response/subtype"),
        _ => value.get("subtype"),
    }
    .and_then(Value::as_str);
    let kind = printable(cut(kind, stream::MAX_KIND_BYTES));
    Some(match sub {
        Some(sub) => format!("{kind}/{}", printable(cut(sub, stream::MAX_KIND_BYTES))),
        None => kind,
    })
}

/// `text` with every character that is not printable ASCII replaced by `?`, so a kind read
/// from a live run prints as one plain word.
fn printable(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_graphic() { c } else { '?' }).collect()
}

/// The longest start of `text` that fits in `max` bytes and ends on a character boundary.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    text.get(..end).unwrap_or_default()
}

/// Which side of a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The recorded scripts.
    Recorded,
    /// The live run.
    Live,
}

/// One difference between the recorded shapes and a live run's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Drift {
    /// A side reached a cap, so part of it was not compared.
    Capped {
        /// Which side.
        side: Side,
    },
    /// A recorded field the live run never sent, though it sent the value that held it.
    Gone {
        /// The kind of line.
        kind: String,
        /// The field.
        path: Path,
        /// Its types in the recordings.
        recorded: Kinds,
    },
    /// A field the live run sent with a type the recordings never had.
    Retyped {
        /// The kind of line.
        kind: String,
        /// The field.
        path: Path,
        /// Its types in the recordings.
        recorded: Kinds,
        /// The live types the recordings lack.
        new: Kinds,
    },
    /// A field the recordings never had.
    Added {
        /// The kind of line.
        kind: String,
        /// The field.
        path: Path,
        /// Its live types.
        live: Kinds,
    },
    /// A kind of line the recordings never had.
    NewKind {
        /// The kind of line.
        kind: String,
    },
    /// A recorded kind of line the live run did not send.
    Unseen {
        /// The kind of line.
        kind: String,
    },
}

impl Drift {
    /// Whether the drift can break the parser: a field gone or retyped, or a comparison left
    /// incomplete by a cap. Additions and unseen kinds are for review.
    #[must_use]
    pub const fn breaking(&self) -> bool {
        matches!(self, Self::Capped { .. } | Self::Gone { .. } | Self::Retyped { .. })
    }
}

impl fmt::Display for Drift {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Capped { side: Side::Recorded } => {
                f.write_str("capped: the recorded shapes reached a limit")
            }
            Self::Capped { side: Side::Live } => {
                f.write_str("capped: the live shapes reached a limit")
            }
            Self::Gone { kind, path, recorded } => write!(f, "gone: {kind} {path} ({recorded})"),
            Self::Retyped { kind, path, recorded, new } => {
                write!(f, "retyped: {kind} {path} is now also {new} (recorded {recorded})")
            }
            Self::Added { kind, path, live } => write!(f, "added: {kind} {path} ({live})"),
            Self::NewKind { kind } => write!(f, "new kind of line: {kind}"),
            Self::Unseen { kind } => write!(f, "not seen live: {kind}"),
        }
    }
}

/// The drifts between the recorded shapes and a live run's, breaking ones first, each group in
/// the order of its kind and path.
#[must_use]
pub fn compare(recorded: &Shapes, live: &Shapes) -> Vec<Drift> {
    let mut drifts = Vec::new();
    for (side, shapes) in [(Side::Recorded, recorded), (Side::Live, live)] {
        if shapes.capped {
            drifts.push(Drift::Capped { side });
        }
    }
    for (kind, paths) in &recorded.kinds {
        let Some(seen) = live.kinds.get(kind) else {
            drifts.push(Drift::Unseen { kind: kind.clone() });
            continue;
        };
        for (path, &kinds) in paths {
            match seen.get(path) {
                Some(&now) => {
                    let new = now.without(kinds);
                    if !new.is_empty() {
                        drifts.push(Drift::Retyped {
                            kind: kind.clone(),
                            path: path.clone(),
                            recorded: kinds,
                            new,
                        });
                    }
                }
                None if holder_was_sent(path, seen) => drifts.push(Drift::Gone {
                    kind: kind.clone(),
                    path: path.clone(),
                    recorded: kinds,
                }),
                None => {}
            }
        }
        for (path, &now) in seen {
            if !paths.contains_key(path) && paths_parent_known(path, paths) {
                drifts.push(Drift::Added { kind: kind.clone(), path: path.clone(), live: now });
            }
        }
    }
    for kind in live.kinds.keys() {
        if !recorded.kinds.contains_key(kind) {
            drifts.push(Drift::NewKind { kind: kind.clone() });
        }
    }
    drifts.sort_by_key(|drift| !drift.breaking());
    drifts
}

/// Whether the live run sent the value that would hold `path`: its parent, as an object for a
/// field. The elements of an array that was empty in every live line, and anything under a
/// parent the live run never sent, are not called gone; the parent's own drift says it.
fn holder_was_sent(path: &Path, live: &BTreeMap<Path, Kinds>) -> bool {
    let Some(parent) = path.parent() else {
        return true;
    };
    let Some(&kinds) = live.get(&parent) else {
        return false;
    };
    match path.last() {
        Some(Step::Key(_)) => kinds.has_object(),
        Some(Step::Elem | Step::Value) | None => false,
    }
}

/// Whether the recordings had the parent of a live path, so an addition is reported once, at
/// its top, and not again for every field under it.
fn paths_parent_known(path: &Path, recorded: &BTreeMap<Path, Kinds>) -> bool {
    path.parent().is_none_or(|parent| recorded.contains_key(&parent))
}

/// Why a script's shapes could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ContractError {
    /// A line of the script is not a `StubScriptLine`.
    #[error("line {line} of the script is not a harness script line")]
    Script {
        /// The line, counted from 1.
        line: usize,
    },
}
