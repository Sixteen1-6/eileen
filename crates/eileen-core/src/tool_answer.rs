//! What the core answers a tool call of the brain's with: the one sentence of most results, and what
//! it did, for Eileen to tell if the brain says nothing itself.

use eileen_contracts::core_io::{Content, ToolResult};
use eileen_contracts::ids::{JobId, Untrusted};

/// A request of the brain's that was done.
pub(crate) struct Done {
    pub(crate) result: ToolResult,
    /// `None` for what the user is not told.
    pub(crate) did: Option<Did>,
}

/// What the brain did in a turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Did {
    /// It started this job, which can have ended by the time that Eileen tells of it.
    Started(JobId),
    /// It changed a job, as this sentence says.
    Changed(String),
}

impl Done {
    /// It changed a job, and its result is the sentence that says so.
    pub(crate) fn changed(said: String) -> Self {
        Self { result: text_result(said.clone(), false, None), did: Some(Did::Changed(said)) }
    }
}

/// A result holding one sentence.
pub(crate) fn text_result(
    text: String,
    is_error: bool,
    output: Option<serde_json::Value>,
) -> ToolResult {
    ToolResult {
        content: vec![Content::Text(Untrusted::new(text))],
        is_error,
        verification: None,
        output: output.map(Untrusted::new),
        duration_ms: 0,
        rung: None,
    }
}

/// A refusal holding one sentence.
pub(crate) fn refusal(text: &str) -> ToolResult {
    text_result(text.to_owned(), true, None)
}
