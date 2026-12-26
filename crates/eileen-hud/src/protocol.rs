//! The HUD's line protocol (BUILD.md section 3.3.6): the core sends a full [`HudState`] as one
//! `{"v":1,"seq":1234,"state":{...}}` line, at most ten times a second, and the HUD answers with
//! one `{"v":1,"took":1234}` line once it shows that state, and with one
//! `{"v":1,"input":{...},"physical":true}` line per click or typed answer.
//!
//! Both directions are read the same way. A line is refused before any parsing when its body,
//! without its line ending, is blank, longer than [`MAX_LINE_BYTES`] or holds another `\n`; then
//! when it is not valid JSON, unknown fields included; then when its `v` is not
//! [`PROTOCOL_VERSION`]; then when it is not the line's shape; and a state line last when it
//! carries more jobs or suggestions than the HUD draws. A refused line is dropped whole, so the
//! HUD process can stay on the last state it accepted.
//!
//! An error names where the line broke and never quotes it: lines carry transcripts, job lines
//! and typed setting values, and serde's messages would copy a field or variant name out of the
//! input into a log.

use eileen_contracts::hud::{HudInput, HudInputLine, HudState, HudStateLine, HudTookLine};
pub use eileen_contracts::hud::{MAX_LINE_BYTES, PROTOCOL_VERSION};
use serde::Serialize;
use serde_json::Value;

/// The most jobs one state may carry; the HUD draws up to 8, each with its ordinal.
pub const MAX_JOBS: usize = 8;

/// The most suggestions one state may carry.
pub const MAX_SUGGESTIONS: usize = 3;

/// Why a line was refused, or could not be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LineError {
    /// The body, without its line ending, is longer than [`MAX_LINE_BYTES`].
    #[error("the line is {len} bytes, over the {MAX_LINE_BYTES} byte limit")]
    TooLong {
        /// The body's length in bytes.
        len: usize,
    },
    /// The body is empty or only whitespace.
    #[error("the line is blank")]
    Blank,
    /// The body holds a `\n`, so it is more than one line.
    #[error("the line holds a line break at byte {at}")]
    NotOneLine {
        /// The offset of the first `\n` in the body.
        at: usize,
    },
    /// The line's `v` is another protocol version.
    #[error("the line is protocol version {found}, not {PROTOCOL_VERSION}")]
    Version {
        /// The version the line carries.
        found: u64,
    },
    /// The line is not JSON of the line's shape.
    #[error("the line is not a valid {fault} at column {column}")]
    Json {
        /// What kind of fault it was.
        fault: JsonFault,
        /// The column, counted from 1, where the reader stopped.
        column: usize,
    },
    /// The state carries more jobs than [`MAX_JOBS`].
    #[error("the state carries {count} jobs, over the {MAX_JOBS} the HUD draws")]
    TooManyJobs {
        /// How many it carries.
        count: usize,
    },
    /// The state carries more suggestions than [`MAX_SUGGESTIONS`].
    #[error("the state carries {count} suggestions, over the {MAX_SUGGESTIONS} the HUD draws")]
    TooManySuggestions {
        /// How many it carries.
        count: usize,
    },
}

/// What kind of JSON fault refused a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JsonFault {
    /// Not valid JSON anywhere in the line, unknown fields included: not UTF-8, a lone
    /// surrogate escape, a number out of range, or nesting deeper than the JSON reader's limit.
    Syntax,
    /// Valid JSON, but not of the line's shape: a missing field, a wrong type or variant, or an
    /// unknown field inside an input. Unknown fields elsewhere are ignored.
    Shape,
    /// The line ends inside a value.
    Truncated,
}

impl std::fmt::Display for JsonFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Syntax => "JSON text",
            Self::Shape => "protocol line",
            Self::Truncated => "whole JSON value",
        })
    }
}

impl LineError {
    /// The error for a serde failure, without its message, which can quote the input.
    fn json(error: &serde_json::Error) -> Self {
        let fault = match error.classify() {
            serde_json::error::Category::Data => JsonFault::Shape,
            serde_json::error::Category::Eof => JsonFault::Truncated,
            serde_json::error::Category::Syntax | serde_json::error::Category::Io => {
                JsonFault::Syntax
            }
        };
        Self::Json { fault, column: error.column() }
    }
}

/// A borrowed state in the shape of `HudStateLine`, so writing one clones nothing.
#[derive(Serialize)]
struct StateLineRef<'a> {
    v: u16,
    state: &'a HudState,
}

/// A borrowed input in the shape of `HudInputLine`.
#[derive(Serialize)]
struct InputLineRef<'a> {
    v: u16,
    input: &'a HudInput,
    physical: bool,
}

/// The body of one line: without a trailing `\n` or `\r\n`, not blank, within
/// [`MAX_LINE_BYTES`], with no other `\n`, valid JSON throughout, and not of another version.
///
/// The whole body is parsed as a [`Value`] first, though the typed read follows, because serde
/// skips an unknown field without checking its UTF-8, escapes or numbers: an accepted line is
/// then valid JSON everywhere, as any other reader of it expects. The `v` is read from that
/// value, so a line of another version is named as one even when the rest of it has a shape
/// this version does not know. A missing or mistyped `v` is left for the typed read to name.
fn body(line: &[u8]) -> Result<&[u8], LineError> {
    let body =
        line.strip_suffix(b"\n").map_or(line, |body| body.strip_suffix(b"\r").unwrap_or(body));
    if body.len() > MAX_LINE_BYTES {
        return Err(LineError::TooLong { len: body.len() });
    }
    if body.trim_ascii().is_empty() {
        return Err(LineError::Blank);
    }
    if let Some(at) = body.iter().position(|&byte| byte == b'\n') {
        return Err(LineError::NotOneLine { at });
    }
    let value: Value = serde_json::from_slice(body).map_err(|error| LineError::json(&error))?;
    match value.get("v").and_then(Value::as_u64) {
        Some(found) if found != u64::from(PROTOCOL_VERSION) => Err(LineError::Version { found }),
        _ => Ok(body),
    }
}

/// Checks the counts a state may carry.
const fn check_counts(state: &HudState) -> Result<(), LineError> {
    if state.jobs.len() > MAX_JOBS {
        return Err(LineError::TooManyJobs { count: state.jobs.len() });
    }
    if state.suggestions.len() > MAX_SUGGESTIONS {
        return Err(LineError::TooManySuggestions { count: state.suggestions.len() });
    }
    Ok(())
}

/// Reads one core-to-HUD line, with or without its line ending.
///
/// # Errors
///
/// A [`LineError`] naming the first rule the line broke, in the order of the module doc.
pub fn decode_state_line(line: &[u8]) -> Result<HudStateLine, LineError> {
    let body = body(line)?;
    let line: HudStateLine =
        serde_json::from_slice(body).map_err(|error| LineError::json(&error))?;
    check_counts(&line.state)?;
    Ok(line)
}

/// The state of one core-to-HUD line, whatever its number.
///
/// # Errors
///
/// As [`decode_state_line`].
pub fn decode_state(line: &[u8]) -> Result<HudState, LineError> {
    decode_state_line(line).map(|line| line.state)
}

/// Reads one HUD-to-core line, with or without its line ending.
///
/// # Errors
///
/// A [`LineError`] naming the first rule the line broke, in the order of the module doc.
pub fn decode_input(line: &[u8]) -> Result<HudInputLine, LineError> {
    let body = body(line)?;
    serde_json::from_slice(body).map_err(|error| LineError::json(&error))
}

/// Writes a state as one core-to-HUD line without a number, which the HUD does not answer, ending
/// in `\n`.
///
/// # Errors
///
/// [`LineError::TooManyJobs`] or [`LineError::TooManySuggestions`] for a state the HUD would
/// refuse, [`LineError::TooLong`] when the line would pass [`MAX_LINE_BYTES`], and
/// [`LineError::Json`] if serde could not write it, which the contract's types never cause.
pub fn encode_state(state: &HudState) -> Result<Vec<u8>, LineError> {
    check_counts(state)?;
    finish(serde_json::to_vec(&StateLineRef { v: PROTOCOL_VERSION, state }))
}

/// Writes the HUD's answer to the state numbered `took` as one HUD-to-core line, ending in `\n`.
///
/// # Errors
///
/// [`LineError::Json`] if serde could not write it, which two numbers never cause.
pub fn encode_took(took: u64) -> Result<Vec<u8>, LineError> {
    finish(serde_json::to_vec(&HudTookLine { v: PROTOCOL_VERSION, took }))
}

/// Writes an input as one HUD-to-core line, ending in `\n`. `physical` says whether the click
/// passed the check of BUILD.md section 2.9 for the user's own hand; the core ignores the inputs
/// that need it when it is false.
///
/// # Errors
///
/// [`LineError::TooLong`] when the line would pass [`MAX_LINE_BYTES`], as a dropped file's path
/// or a typed setting value can make it, and [`LineError::Json`] if serde could not write it,
/// which the contract's types never cause.
pub fn encode_input(input: &HudInput, physical: bool) -> Result<Vec<u8>, LineError> {
    finish(serde_json::to_vec(&InputLineRef { v: PROTOCOL_VERSION, input, physical }))
}

/// Checks a serialized body against the limit and ends it with `\n`. Compact JSON never holds a
/// raw line break, because serde escapes one inside a string.
fn finish(body: Result<Vec<u8>, serde_json::Error>) -> Result<Vec<u8>, LineError> {
    let mut line = body.map_err(|error| LineError::json(&error))?;
    if line.len() > MAX_LINE_BYTES {
        return Err(LineError::TooLong { len: line.len() });
    }
    line.push(b'\n');
    Ok(line)
}

#[cfg(test)]
pub(crate) mod samples;
#[cfg(test)]
mod tests;
