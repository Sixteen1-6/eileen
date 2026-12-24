//! What the core answers a tool call of the brain's with: the one sentence of most results, and what
//! it did, in the words Eileen says if the brain says nothing itself.

use eileen_contracts::core_io::{Content, ToolResult};
use eileen_contracts::ids::Untrusted;

/// A request of the brain's that was done.
pub(crate) struct Done {
    pub(crate) result: ToolResult,
    /// What Eileen says about it if the brain says nothing; `None` for what the user is not told.
    pub(crate) said: Option<String>,
}

impl Done {
    /// Its result is the sentence itself.
    pub(crate) fn saying(said: String) -> Self {
        Self { result: text_result(said.clone(), false, None), said: Some(said) }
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
