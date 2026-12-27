//! What the CLI says about its own session: that it shortened the context
//! (`system/compact_boundary`), and which parts of the session `system/init` says it left out
//! (`plugin_errors` and `mcp_server_errors`). The shapes are the Agent SDK's documentation (read
//! 2026-12-23) until a recorded run confirms them. Neither gives a contract event: the driver
//! logs them, so a job that forgets its start or lacks its skills can be explained.

use serde_json::Value;

use super::{Line, MAX_KIND_BYTES};

/// The most load errors kept from each list of one init.
pub const MAX_LOAD_ERRORS: usize = 16;

/// The CLI replaced the conversation so far with a summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Compaction {
    /// What started it.
    pub trigger: CompactionTrigger,
    /// The context's size before it, in tokens.
    pub pre_tokens: Option<u64>,
    /// The size after it, when the CLI measured one.
    pub post_tokens: Option<u64>,
}

/// What started a compaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactionTrigger {
    /// `auto`: the context was nearly full.
    Auto,
    /// `manual`: a `/compact`.
    Manual,
    /// A trigger the documentation does not list, or none.
    Unknown,
}

impl CompactionTrigger {
    /// The name for the log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Manual => "manual",
            Self::Unknown => "unknown",
        }
    }
}

/// A part of the session the CLI did not load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadError {
    /// `plugin` or `mcp_server`.
    pub part: &'static str,
    /// Its name, or `unreadable`.
    pub name: String,
    /// The CLI's category, or `unreadable`. Its message is left out, because it can quote a path.
    pub kind: String,
}

/// A `system/compact_boundary` line. Missing numbers do not make it malformed: that it happened
/// is what counts.
pub(super) fn compact_boundary(value: &Value) -> Line {
    let meta = value.get("compact_metadata");
    let tokens = |key: &str| meta?.get(key)?.as_u64();
    let trigger = match meta.and_then(|meta| meta.get("trigger")).and_then(Value::as_str) {
        Some("auto") => CompactionTrigger::Auto,
        Some("manual") => CompactionTrigger::Manual,
        _ => CompactionTrigger::Unknown,
    };
    Line::Compacted(Compaction {
        trigger,
        pre_tokens: tokens("pre_tokens"),
        post_tokens: tokens("post_tokens"),
    })
}

/// The parts `init` says did not load, at most [`MAX_LOAD_ERRORS`] of each kind.
pub(super) fn load_errors(init: &Value) -> Vec<LoadError> {
    [("plugin", "plugin_errors", "plugin"), ("mcp_server", "mcp_server_errors", "name")]
        .into_iter()
        .flat_map(|(part, list, name)| {
            let errors = init.get(list).and_then(Value::as_array);
            errors.into_iter().flatten().take(MAX_LOAD_ERRORS).map(move |error| LoadError {
                part,
                name: identifier(error.get(name)),
                kind: identifier(error.get("type")),
            })
        })
        .collect()
}

/// A name that is safe to log whole. Anything that could be a path or a sentence is
/// `unreadable`.
fn identifier(value: Option<&Value>) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@');
    value
        .and_then(Value::as_str)
        .filter(|text| (1..=MAX_KIND_BYTES).contains(&text.len()) && text.chars().all(plain))
        .unwrap_or("unreadable")
        .to_owned()
}

#[cfg(test)]
mod tests;
