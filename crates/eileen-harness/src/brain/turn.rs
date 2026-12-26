//! The turn that a brain's process works on, and how long it may say nothing (section 2.3).

use std::collections::BTreeMap;
use std::time::Duration;

use eileen_contracts::ids::TurnId;
use eileen_contracts::jobs::Toolset;
use eileen_contracts::tools::toolset_members;
use tokio::time::Instant;

use crate::stream::{Block, Line, Streamed};

/// Silence during a brain turn (section 2.3). An idle session has no turn deadline.
const SILENCE: Duration = Duration::from_secs(30);

/// Bound the call ids kept from untrusted stdout, including calls that never get a result.
const MAX_CALLS: usize = 32;
const MAX_CALL_ID_BYTES: usize = 128;

/// The turn whose output we are reading, until its `result`. No other prompt is written meanwhile:
/// the CLI can fold one into the running turn, which then answers both with one `result`.
#[derive(Debug)]
pub(super) struct Turn {
    pub(super) id: TurnId,
    pub(super) until: Instant,
    calls: BTreeMap<String, Instant>,
    pub(super) awaiting_init: bool,
    /// The newest attempt of the CLI's to repeat the last call, until a call gets through.
    last_retry: u32,
    /// Whether the core was told that this turn's calls fail, so it ends the question in time.
    pub(super) failing: bool,
    /// Its text as far as it came word by word, to end it and to add what did not.
    pub(super) streamed: Streamed,
    /// Whether it was told to stop, so that nobody waits for its calls any more.
    pub(super) interrupted: bool,
}

impl Turn {
    pub(super) fn new(id: TurnId) -> Self {
        Self {
            id,
            until: Instant::now() + SILENCE,
            calls: BTreeMap::new(),
            awaiting_init: true,
            last_retry: 0,
            failing: false,
            streamed: Streamed::default(),
            interrupted: false,
        }
    }

    /// A stream event starts a fresh silence interval. While Eileen tools run in parallel,
    /// count silence only after the last result or denial. Even a lost result can pause
    /// the clock only until the tool's own `MCP_TOOL_TIMEOUT`.
    pub(super) fn progress(&mut self, line: &Line, tool_timeout: Duration) {
        let now = Instant::now();
        self.calls.retain(|_, end| *end > now);
        match line {
            Line::Control(_)
            | Line::Compacted(_)
            | Line::CallFailed(_)
            | Line::Unknown { .. }
            | Line::Malformed { .. } => return,
            Line::Init(_) => self.awaiting_init = false,
            // A retry counts as work only while its attempt rises within the CLI's own limit,
            // so the CLI's retries, not a repeated or replayed line, bound how long it lasts. It
            // counts as none in an interrupted turn, whose end the next question waits for, or when
            // the core knows of no failed call: nothing else would end that question for minutes.
            Line::ApiRetry(retry) => {
                let rises = retry.attempt > self.last_retry && retry.attempt <= retry.max_retries;
                if self.interrupted || !self.failing || !rises {
                    return;
                }
                self.last_retry = retry.attempt;
            }
            Line::Assistant(blocks) => {
                self.last_retry = 0;
                for block in blocks {
                    if let Block::ToolUse(call) = block
                        && self.calls.len() < MAX_CALLS
                        && (1..=MAX_CALL_ID_BYTES).contains(&call.id.len())
                        && dispatcher_tool(&call.name)
                    {
                        self.calls.entry(call.id.clone()).or_insert(now + tool_timeout);
                    }
                }
            }
            Line::ToolResults(results) => {
                for result in results {
                    self.calls.remove(&result.tool_use_id);
                }
            }
            Line::PermissionDenied(denial) => {
                if let Some(id) = &denial.tool_use_id {
                    self.calls.remove(id);
                }
            }
            Line::TextDelta(_) | Line::MessageStart | Line::Partial => self.last_retry = 0,
            // The end of a message that was cut off can come after the retry line for it.
            Line::PartialEnd
            | Line::RateLimit(_)
            | Line::HookStarted(_)
            | Line::HookResponse(..)
            | Line::Result(_) => {}
        }
        self.until = self.calls.values().copied().max().unwrap_or(now) + SILENCE;
    }
}

/// Only the brain's own MCP calls can take time in Eileen's dispatcher.
fn dispatcher_tool(name: &str) -> bool {
    name.strip_prefix("mcp__eileen__").is_some_and(|tool| {
        toolset_members(Toolset::Brain).contains(&tool)
            || toolset_members(Toolset::Act).contains(&tool)
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eileen_contracts::ids::TurnId;
    use eileen_trace::Redactor;
    use tokio::time::{Instant, advance};

    use super::Turn;
    use crate::stream::{Line, parse};

    #[tokio::test(start_paused = true)]
    async fn the_deadline_runs_from_the_prompt_then_the_last_stream_event() {
        let mut turn = Turn::new(TurnId::from_parts(1, 1));
        let interval = Duration::from_secs(30);
        let tool_timeout = Duration::from_secs(150);
        assert_eq!(turn.until, Instant::now() + interval, "even before the init");
        let init = parse(
            br#"{"type":"system","subtype":"init","session_id":"s","model":"m"}"#,
            &Redactor::new(),
        );
        for line in [init, Line::Partial] {
            advance(Duration::from_secs(20)).await;
            turn.progress(&line, tool_timeout);
            assert_eq!(turn.until, Instant::now() + interval, "progress without speech");
        }
        let until = turn.until;
        advance(Duration::from_secs(20)).await;
        turn.progress(&Line::Unknown { kind: "keep_alive".to_owned() }, tool_timeout);
        let compacted =
            parse(br#"{"type":"system","subtype":"compact_boundary"}"#, &Redactor::new());
        turn.progress(&compacted, tool_timeout);
        assert_eq!(turn.until, until, "unrelated output cannot keep the turn alive");
    }

    #[tokio::test(start_paused = true)]
    async fn a_retry_line_restarts_the_silence_interval() {
        let mut turn = Turn { failing: true, ..Turn::new(TurnId::from_parts(1, 1)) };
        let line = parse(
            br#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":2000,"error_status":429,"error":"rate_limit"}"#,
            &Redactor::new(),
        );
        advance(Duration::from_secs(20)).await;
        turn.progress(&line, Duration::from_secs(150));
        assert_eq!(
            turn.until,
            Instant::now() + Duration::from_secs(30),
            "the CLI is still at work"
        );
        let until = turn.until;
        advance(Duration::from_secs(20)).await;
        turn.progress(&line, Duration::from_secs(150));
        assert_eq!(turn.until, until, "the same attempt again is no progress");
        let over = parse(
            br#"{"type":"system","subtype":"api_retry","attempt":11,"max_retries":10,"retry_delay_ms":2000,"error":"rate_limit"}"#,
            &Redactor::new(),
        );
        turn.progress(&over, Duration::from_secs(150));
        assert_eq!(turn.until, until, "nor an attempt past the CLI's own limit");
        turn.progress(&Line::Partial, Duration::from_secs(150));
        advance(Duration::from_secs(20)).await;
        turn.progress(&line, Duration::from_secs(150));
        let next_call = Instant::now() + Duration::from_secs(30);
        assert_eq!(turn.until, next_call, "a call after one that got through has its own tries");
    }

    /// The core ends a question whose calls fail in seconds, but only when it was told so.
    #[tokio::test(start_paused = true)]
    async fn a_retry_line_the_core_was_not_told_of_is_no_progress() {
        let mut turn = Turn::new(TurnId::from_parts(1, 1));
        let until = turn.until;
        let retry = parse(
            br#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":500,"error_status":400,"error":"invalid_request"}"#,
            &Redactor::new(),
        );
        advance(Duration::from_secs(20)).await;
        turn.progress(&retry, Duration::from_secs(150));
        assert_eq!(turn.until, until);
    }
}
