//! The event shapes `cargo xtask contract-claude` compares (BUILD.md section 6.5): the fields
//! each kind of stream-json line carries and the JSON types of their values, gathered from a
//! recorded script in `tests/harness-scripts/` on one side and from a replay of that script
//! through the real CLI on the other, and the differences between the two. A drift here is how
//! a CLI release that renames, drops or retypes a field shows up before a session misreads it.
//!
//! - A line's kind is its `type`, with its `subtype` when it has a string one, or the
//!   `event.type` of a `stream_event`, or the `request.subtype` or `response.subtype` of a
//!   control line. A line that is not a JSON object with a string `type` is counted, not shaped.
//! - A path names a field from the line's top: object keys, `[]` for the elements of an array,
//!   `{}` for the values of an object whose keys are data (the tool use ids of
//!   `wire_tool_inputs`, the model ids of `modelUsage`), and `<t>` after an object whose own
//!   `type` is the string `t`, so the variants of a union (a content block's `text`, `tool_use`
//!   and `tool_result`, a delta's `text_delta` and `input_json_delta`) keep their fields apart.
//!   That `type` itself is recorded at the object's own path, so a union whose `type` is
//!   dropped, renamed or retyped shows as that field's drift.
//!   Values the model or a tool writes (tool inputs, `tool_use_result`) are recorded by their
//!   type only, never entered, so two runs that called tools with other arguments have one
//!   shape. Numbers are told apart as integers, negative integers and floats.
//! - What a live run sends is untrusted. Lines are capped at [`stream::MAX_LINE_BYTES`] before
//!   they are parsed, keys and variants at [`MAX_KEY_BYTES`], kinds at
//!   [`stream::MAX_KIND_BYTES`], nesting at [`MAX_DEPTH`], and each side keeps at most
//!   [`MAX_KINDS`] kinds, [`MAX_PATHS`] paths per kind and [`MAX_TOTAL_PATHS`] in all. A kind or
//!   variant with anything but printable ASCII is shown with `?` in its place. A line, name or
//!   value that met a cap or was changed marks its side, and the comparison reports it, since
//!   what was cut or merged was not compared.
//! - [`compare`] does not know which fields the parser reads. It calls breaking what can be: a
//!   field the live run no longer sends though every recorded object that could hold it had it,
//!   a field sent with a type the recordings never had, a recorded kind of line the replay never
//!   sent, a line that is not an event, and a cap. Presence is counted per object, so a field
//!   some recorded objects left out (the `wire_tool_inputs` of an assistant line with no tool
//!   call, the `is_error` of one tool result among several) may be missing. A whole number in a
//!   field recorded as a float is not drift, since JSON writers print whole floats that way. A
//!   field recorded only as `null` that now carries a value, a new field, a new variant and a
//!   new kind of line are for review. A breaking drift is a field to check against
//!   [`stream`], not proof that it misreads one. Nothing is reported under an array that was
//!   empty in every line, a variant one side never sent, a value whose type changed, or an
//!   object that gained a `type`, since the drift of the value above it says it.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;

use eileen_contracts::record::StubScriptLine;
use serde_json::Value;

use crate::stream;

/// The most bytes of an object key or a variant's `type` a path keeps.
pub const MAX_KEY_BYTES: usize = 64;

/// How deep a value is entered. A value deeper than this is recorded by its type only, and its
/// side is marked capped.
pub const MAX_DEPTH: usize = 16;

/// The most kinds of line one side keeps.
pub const MAX_KINDS: usize = 256;

/// The most paths one kind of line keeps.
pub const MAX_PATHS: usize = 1024;

/// The most paths one side keeps over all its kinds.
pub const MAX_TOTAL_PATHS: usize = 8192;

/// Objects whose keys are data, not field names: each value is shaped under `{}`.
const DATA_KEYED: &[&[Seg<'static>]] =
    &[&[Seg::Key("wire_tool_inputs")], &[Seg::Key("modelUsage")]];

/// Values the model or a tool writes, recorded by their type only. Variant steps are skipped
/// when a path is matched against these.
const OPAQUE: &[&[Seg<'static>]] = &[
    &[Seg::Key("message"), Seg::Key("content"), Seg::Elem, Seg::Key("input")],
    &[Seg::Key("wire_tool_inputs"), Seg::Value],
    &[Seg::Key("permission_denials"), Seg::Elem, Seg::Key("tool_input")],
    &[Seg::Key("tool_use_result")],
    &[Seg::Key("event"), Seg::Key("content_block"), Seg::Key("input")],
    &[Seg::Key("request"), Seg::Key("input")],
];

/// One step of a pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seg<'a> {
    /// An object's field.
    Key(&'a str),
    /// The elements of an array.
    Elem,
    /// The values of an object whose keys are data.
    Value,
}

/// One step of a path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    /// An object's field.
    Key(String),
    /// The elements of an array.
    Elem,
    /// The values of an object whose keys are data.
    Value,
    /// An object whose own `type` is this.
    Variant(String),
}

/// A field's place in a line, from the top.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Path(Vec<Step>);

impl Path {
    fn matches(&self, pattern: &[Seg<'_>]) -> bool {
        let mut steps = self.0.iter().filter_map(|step| match step {
            Step::Key(key) => Some(Seg::Key(key)),
            Step::Elem => Some(Seg::Elem),
            Step::Value => Some(Seg::Value),
            Step::Variant(_) => None,
        });
        pattern.iter().all(|want| steps.next() == Some(*want)) && steps.next().is_none()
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
                Step::Variant(name) => write!(f, "<{name}>")?,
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
    const INTEGER: u8 = 4;
    const NEGATIVE: u8 = 8;
    const FLOAT: u8 = 16;
    const STRING: u8 = 32;
    const ARRAY: u8 = 64;
    const OBJECT: u8 = 128;
    const NAMES: [(u8, &'static str); 8] = [
        (Self::NULL, "null"),
        (Self::BOOL, "bool"),
        (Self::INTEGER, "integer"),
        (Self::NEGATIVE, "negative integer"),
        (Self::FLOAT, "float"),
        (Self::STRING, "string"),
        (Self::ARRAY, "array"),
        (Self::OBJECT, "object"),
    ];

    fn of(value: &Value) -> Self {
        Self(match value {
            Value::Null => Self::NULL,
            Value::Bool(_) => Self::BOOL,
            Value::Number(n) if n.is_u64() => Self::INTEGER,
            Value::Number(n) if n.is_i64() => Self::NEGATIVE,
            Value::Number(_) => Self::FLOAT,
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

    const fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }

    const fn has_object(self) -> bool {
        self.has(Self::OBJECT)
    }

    const fn only_null(self) -> bool {
        self.0 == Self::NULL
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

/// One path of one kind of line: the types it was seen with, how many values it held and how
/// many of those were objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    kinds: Kinds,
    count: u32,
    objects: u32,
}

impl Seen {
    fn of(value: &Value) -> Self {
        Self { kinds: Kinds::of(value), count: 1, objects: u32::from(value.is_object()) }
    }

    const fn add(&mut self, other: Self) {
        self.kinds = self.kinds.with(other.kinds);
        self.count = self.count.saturating_add(other.count);
        self.objects = self.objects.saturating_add(other.objects);
    }
}

/// The shapes of the lines one side sent: for each kind of line, every path seen, its types and
/// how often it was seen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shapes {
    kinds: BTreeMap<String, BTreeMap<Path, Seen>>,
    total: usize,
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

    /// One line as the CLI wrote it, with or without its line ending. A line over
    /// [`stream::MAX_LINE_BYTES`] is not read and marks this side capped.
    pub fn add_line(&mut self, line: &[u8]) {
        if line.len() > stream::MAX_LINE_BYTES {
            self.capped = true;
            return;
        }
        match serde_json::from_slice::<Value>(line) {
            Ok(value) => self.add_value(&value),
            Err(_) => self.not_events = self.not_events.saturating_add(1),
        }
    }

    /// One parsed line.
    pub fn add_value(&mut self, value: &Value) {
        let Some((kind, changed)) = kind_of(value) else {
            self.not_events = self.not_events.saturating_add(1);
            return;
        };
        self.capped |= changed;
        if !self.kinds.contains_key(&kind) && self.kinds.len() >= MAX_KINDS {
            self.capped = true;
            return;
        }
        let Self { kinds, total, capped, .. } = self;
        let mut walker = Walker { paths: kinds.entry(kind).or_default(), total, capped };
        walker.walk(value, &Path::default(), 0);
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
            let Self { kinds, total, capped, .. } = self;
            let mine = kinds.entry(kind.clone()).or_default();
            let mut walker = Walker { paths: mine, total, capped };
            for (path, seen) in paths {
                walker.record(path, *seen);
            }
        }
        self.not_events = self.not_events.saturating_add(other.not_events);
        self.capped |= other.capped;
    }

    /// The bounds every side keeps, whatever it was given, for the fuzz entry.
    pub(crate) fn bounds_hold(&self) -> Result<(), &'static str> {
        let total: usize = self.kinds.values().map(BTreeMap::len).sum();
        if total != self.total || total > MAX_TOTAL_PATHS {
            return Err("the side holds more paths than its budget, or miscounts them");
        }
        if self.kinds.len() > MAX_KINDS || self.kinds.values().any(|paths| paths.len() > MAX_PATHS)
        {
            return Err("the side holds more kinds, or more paths for one kind, than its caps");
        }
        let too_long = |step: &Step| match step {
            Step::Key(text) | Step::Variant(text) => text.len() > MAX_KEY_BYTES,
            Step::Elem | Step::Value => false,
        };
        let deepest = MAX_DEPTH.saturating_mul(2);
        if self
            .kinds
            .values()
            .flat_map(BTreeMap::keys)
            .any(|path| path.0.len() > deepest || path.0.iter().any(too_long))
        {
            return Err("a path is deeper than the depth cap allows, or keeps an uncut key");
        }
        Ok(())
    }
}

/// Records the paths of a side's lines into one kind, within the side's budget.
struct Walker<'a> {
    paths: &'a mut BTreeMap<Path, Seen>,
    total: &'a mut usize,
    capped: &'a mut bool,
}

impl Walker<'_> {
    /// Adds `seen` at `path`. False, with the side marked capped, when the path is new and the
    /// kind or the side has no room for it.
    fn record(&mut self, path: &Path, seen: Seen) -> bool {
        if let Some(have) = self.paths.get_mut(path) {
            have.add(seen);
            return true;
        }
        if self.paths.len() >= MAX_PATHS || *self.total >= MAX_TOTAL_PATHS {
            *self.capped = true;
            return false;
        }
        self.paths.insert(path.clone(), seen);
        *self.total = self.total.saturating_add(1);
        true
    }

    /// A key as a path keeps it, marking the side when it had to be cut.
    fn key(&mut self, text: &str) -> String {
        let kept = cut(text, MAX_KEY_BYTES);
        *self.capped |= kept.len() < text.len();
        kept.to_owned()
    }

    /// A variant as a path keeps it, marking the side when it had to be cut or changed.
    fn variant(&mut self, text: &str) -> String {
        let kept = printable(cut(text, MAX_KEY_BYTES));
        *self.capped |= kept != text;
        kept
    }

    /// Records `value` at `path` and, unless it is opaque or too deep, everything under it.
    fn walk(&mut self, value: &Value, path: &Path, depth: usize) {
        if !self.record(path, Seen::of(value)) || OPAQUE.iter().any(|pattern| path.matches(pattern))
        {
            return;
        }
        let deeper = depth.saturating_add(1);
        match value {
            Value::Array(items) if !items.is_empty() => {
                if self.too_deep(depth) {
                    return;
                }
                let elem = path.child(Step::Elem);
                for item in items {
                    self.walk(item, &elem, deeper);
                }
            }
            Value::Object(map) if !map.is_empty() => {
                if self.too_deep(depth) {
                    return;
                }
                if DATA_KEYED.iter().any(|pattern| path.matches(pattern)) {
                    let each = path.child(Step::Value);
                    for item in map.values() {
                        self.walk(item, &each, deeper);
                    }
                    return;
                }
                let variant = match map.get("type") {
                    Some(Value::String(name)) if !path.0.is_empty() => Some(name),
                    _ => None,
                };
                let base = match variant {
                    Some(name) => {
                        let tag = Seen { kinds: Kinds(Kinds::STRING), count: 1, objects: 0 };
                        if !self.record(&path.child(Step::Key("type".to_owned())), tag) {
                            return;
                        }
                        let tagged = path.child(Step::Variant(self.variant(name)));
                        if !self.record(&tagged, Seen::of(value)) {
                            return;
                        }
                        tagged
                    }
                    None => path.clone(),
                };
                for (key, item) in map {
                    if variant.is_some() && key == "type" {
                        continue;
                    }
                    let field = base.child(Step::Key(self.key(key)));
                    self.walk(item, &field, deeper);
                }
            }
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_)
            | Value::Object(_) => {}
        }
    }

    /// Whether a value at `depth` may not be entered, marking the side when so.
    const fn too_deep(&mut self, depth: usize) -> bool {
        let too_deep = depth >= MAX_DEPTH;
        *self.capped |= too_deep;
        too_deep
    }
}

/// The kind of a line and whether its name had to be cut or changed, or None when the line is
/// not an object with a string `type`.
fn kind_of(value: &Value) -> Option<(String, bool)> {
    let kind = value.get("type")?.as_str()?;
    let sub = match kind {
        "stream_event" => value.pointer("/event/type"),
        "control_request" => value.pointer("/request/subtype"),
        "control_response" => value.pointer("/response/subtype"),
        _ => value.get("subtype"),
    }
    .and_then(Value::as_str);
    let shown = |text: &str| {
        let kept = printable(cut(text, stream::MAX_KIND_BYTES));
        let changed = kept != text;
        (kept, changed)
    };
    let (kind, kind_changed) = shown(kind);
    Some(match sub.map(shown) {
        Some((sub, sub_changed)) => (format!("{kind}/{sub}"), kind_changed || sub_changed),
        None => (kind, kind_changed),
    })
}

/// `text` with every character that is not printable ASCII replaced by `?`, so a kind or a
/// variant read from a live run prints as one plain word.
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
    /// The recorded script.
    Recorded,
    /// The live run.
    Live,
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Recorded => "recorded",
            Self::Live => "live",
        })
    }
}

/// One difference between the recorded shapes and a live run's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Drift {
    /// A side met a cap, so part of it was not compared.
    Capped {
        /// Which side.
        side: Side,
    },
    /// Lines of a side that were not a JSON object with a string `type`.
    NotEvents {
        /// Which side.
        side: Side,
        /// How many.
        count: u32,
    },
    /// A recorded kind of line the live run did not send: the replay did not reproduce the
    /// recording, or the CLI renamed it.
    Unseen {
        /// The kind of line.
        kind: String,
    },
    /// A field every recorded object that could hold it had, which the live run never sent though
    /// it sent such an object.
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
    /// A field the recordings held only as `null` that the live run sent with a value.
    Valued {
        /// The kind of line.
        kind: String,
        /// The field.
        path: Path,
        /// The live types besides `null`.
        new: Kinds,
    },
    /// A field, element or variant the recordings never had, under one they had.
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
}

impl Drift {
    /// Whether the drift is one to check against the parser: a cap, a line that is not an
    /// event, a recorded kind not seen, or a recorded field gone or retyped. The rest are
    /// for review.
    #[must_use]
    pub const fn breaking(&self) -> bool {
        matches!(
            self,
            Self::Capped { .. }
                | Self::NotEvents { .. }
                | Self::Unseen { .. }
                | Self::Gone { .. }
                | Self::Retyped { .. }
        )
    }
}

impl fmt::Display for Drift {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Capped { side } => write!(f, "capped: the {side} shapes met a limit"),
            Self::NotEvents { side, count } => {
                write!(f, "not events: {count} {side} lines without a string type")
            }
            Self::Unseen { kind } => write!(f, "not seen live: {kind}"),
            Self::Gone { kind, path, recorded } => write!(f, "gone: {kind} {path} ({recorded})"),
            Self::Retyped { kind, path, recorded, new } => {
                write!(f, "retyped: {kind} {path} is now also {new} (recorded {recorded})")
            }
            Self::Valued { kind, path, new } => {
                write!(f, "valued: {kind} {path} is now {new} (recorded only as null)")
            }
            Self::Added { kind, path, live } => write!(f, "added: {kind} {path} ({live})"),
            Self::NewKind { kind } => write!(f, "new kind of line: {kind}"),
        }
    }
}

/// The drifts between a recorded script's shapes and those of its live replay, breaking ones
/// first.
#[must_use]
pub fn compare(recorded: &Shapes, live: &Shapes) -> Vec<Drift> {
    let mut drifts = Vec::new();
    for (side, shapes) in [(Side::Recorded, recorded), (Side::Live, live)] {
        if shapes.capped {
            drifts.push(Drift::Capped { side });
        }
        if shapes.not_events > 0 {
            drifts.push(Drift::NotEvents { side, count: shapes.not_events });
        }
    }
    for (kind, paths) in &recorded.kinds {
        let Some(seen) = live.kinds.get(kind) else {
            drifts.push(Drift::Unseen { kind: kind.clone() });
            continue;
        };
        for (path, &Seen { kinds, count, .. }) in paths {
            match seen.get(path).map(|now| now.kinds) {
                Some(now) => {
                    let mut new = now.without(kinds);
                    if kinds.has(Kinds::FLOAT) {
                        new = new.without(Kinds(Kinds::INTEGER | Kinds::NEGATIVE));
                    }
                    if new.is_empty() {
                        continue;
                    }
                    let (kind, path) = (kind.clone(), path.clone());
                    drifts.push(if kinds.only_null() {
                        Drift::Valued { kind, path, new }
                    } else {
                        Drift::Retyped { kind, path, recorded: kinds, new }
                    });
                }
                None if holder_was_sent(path, seen)
                    && always_held(path, count, paths)
                    && !gained_type(path, paths, seen) =>
                {
                    drifts.push(Drift::Gone {
                        kind: kind.clone(),
                        path: path.clone(),
                        recorded: kinds,
                    });
                }
                None => {}
            }
        }
        for (path, now) in seen {
            if !paths.contains_key(path) && holder_was_recorded(path, paths) {
                let live = now.kinds;
                drifts.push(Drift::Added { kind: kind.clone(), path: path.clone(), live });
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

/// Whether the live run sent the object that would hold the recorded `path`. An element, a
/// data-keyed value or a variant is one of many that may or may not come, so its absence is
/// not drift; a field under an object the live run never sent is covered by that object's own
/// drift.
fn holder_was_sent(path: &Path, live: &BTreeMap<Path, Seen>) -> bool {
    let Some(parent) = path.parent() else {
        return true;
    };
    match (path.last(), live.get(&parent)) {
        (Some(Step::Key(_)), Some(seen)) => seen.kinds.has_object(),
        _ => false,
    }
}

/// Whether every recorded object that could hold `path` held it, so its absence from a live run
/// is a change and not one more object that leaves an optional field out.
fn always_held(path: &Path, count: u32, recorded: &BTreeMap<Path, Seen>) -> bool {
    path.parent()
        .and_then(|parent| recorded.get(&parent))
        .is_none_or(|holder| count >= holder.objects)
}

/// Whether the object holding `path` gained a string `type` in the live run, which moved its
/// fields under a variant. The `type` field's own addition reports it.
fn gained_type(path: &Path, recorded: &BTreeMap<Path, Seen>, live: &BTreeMap<Path, Seen>) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let tag = parent.child(Step::Key("type".to_owned()));
    let string = |side: &BTreeMap<Path, Seen>| {
        side.get(&tag).is_some_and(|seen| seen.kinds.has(Kinds::STRING))
    };
    string(live) && !string(recorded)
}

/// Whether the recordings had what would hold the live `path`, so an addition is reported
/// once, at its top, and not again for each field under it or under a retyped value.
fn holder_was_recorded(path: &Path, recorded: &BTreeMap<Path, Seen>) -> bool {
    let Some(parent) = path.parent() else {
        return true;
    };
    match (path.last(), recorded.get(&parent)) {
        (Some(Step::Key(_) | Step::Value | Step::Variant(_)), Some(seen)) => {
            seen.kinds.has_object()
        }
        (Some(Step::Elem), Some(seen)) => seen.kinds.has(Kinds::ARRAY),
        _ => false,
    }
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
