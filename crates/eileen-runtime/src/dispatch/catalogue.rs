//! The tools the core answers itself (BUILD.md section 3.3.9), which the dispatcher serves. A tool
//! joins this list in the pull request that makes the core answer it:
//! `driver::tests::real_core::the_core_answers_exactly_the_tools_the_catalogue_lists` fails until
//! it does, so no session is offered a tool that only says it is not available yet.
//!
//! Beside them stands [`guard_tool`], the one tool that the dispatcher answers itself. Whoever
//! starts a Codex serves it.

use std::time::Duration;

use eileen_contracts::core_io::Rung;
use eileen_contracts::ids::{ConnectorId, ParseError};
use eileen_contracts::jobs::Tier;
use eileen_contracts::tools::{GUARD, ObservesRule, ResultBudget, TierRule, ToolSpec};
use eileen_mcp::catalogue::{CatalogueError, Op, Tool, specs};
use eileen_stdx::num::millis_u32;

/// The connector the core's own tools belong to.
pub const CONNECTOR: &str = "pc.core";

/// The text a result of the brain's tools may hold, in tokens: the plan's starting value, to be
/// tuned from traces. It speaks what it reads, so it needs little.
const BRAIN: u16 = 1_500;

/// The core answers within one step of its loop.
const AT_ONCE_MS: u32 = 5_000;

/// How long a call that `guard` asks about may wait for a person's yes: as long as an agent on
/// another computer waits for its home.
pub const APPROVE_WITHIN: Duration = Duration::from_hours(12);

/// Why the core's own tools cannot be served.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CoreToolsError {
    /// [`CONNECTOR`] is not a connector's id.
    #[error(transparent)]
    Connector(#[from] ParseError),
    /// A tool does not match its contract.
    #[error(transparent)]
    Tool(#[from] CatalogueError),
}

/// The specs of the tools the core answers.
///
/// # Errors
///
/// [`CoreToolsError`] when a declaration here is wrong, which this module's test rules out.
pub fn core_tools() -> Result<Vec<ToolSpec>, CoreToolsError> {
    Ok(specs(&ConnectorId::new(CONNECTOR)?, vec![jobs_dispatch(), jobs_control()])?)
}

/// The spec of `guard`, with which a Codex's own hook asks before each of its calls.
///
/// # Errors
///
/// [`CoreToolsError`] when the declaration here is wrong, which the dispatcher's tests rule out.
pub fn guard_tool() -> Result<Vec<ToolSpec>, CoreToolsError> {
    let guard = Tool {
        name: GUARD,
        description: "Codex's own hook asks here before each call. No model may call it.",
        ops: vec![Op::new("", TierRule::Fixed(Tier::Observe), ObservesRule::None)],
        timeout_ms: millis_u32(APPROVE_WITHIN),
        // A denial carries the person's own words.
        budget: ResultBudget::MAX.tokens(),
        rung: Rung::AppApi,
    };
    Ok(specs(&ConnectorId::new(CONNECTOR)?, vec![guard])?)
}

fn jobs_dispatch() -> Tool {
    Tool {
        name: "jobs_dispatch",
        // What a worker can do today is `eileen_core::worker_policy`: whoever widens it says so
        // here.
        description: "Starts work in the background and answers at once with the job's name and \
            id; what it finds comes later. The worker hears nothing of this conversation, so \
            task says everything. Kinds that work today: deep_answer, a question worth more \
            thought than you can give it, for one worker; coding and general, on files in the \
            job's own new folder. No worker reaches the web, the screen or the user's files \
            yet, and repo, skill, slots and subquestions do nothing. Set route or model only \
            when the user named one. For several workers set fanout, 2 to 8; with mode split, \
            each hears only its subtask.",
        // Tier 2 for a link nobody vouched for, and asks first for a large fan-out late in the
        // plan's window (section 2.12).
        ops: vec![Op::new("", TierRule::ByArgs, ObservesRule::None)],
        timeout_ms: AT_ONCE_MS,
        budget: BRAIN,
        rung: Rung::AppApi,
    }
}

fn jobs_control() -> Tool {
    let easy = TierRule::Fixed(Tier::Reversible);
    let ops = [
        ("cancel", easy),
        ("interrupt", easy),
        ("steer", easy),
        ("reroute", easy),
        ("focus", easy),
        ("show_changes", easy),
        // Tier 2 when it cleans up after itself.
        ("keep", TierRule::ByArgs),
        ("undo", easy),
    ];
    Tool {
        name: "jobs_control",
        description: "Changes a job that has not ended. Name the job as the user did: by name, \
            by ordinal for one of several workers, or by the id jobs_dispatch gave. cancel \
            stops it. steer interrupts it and gives it new words. reroute starts it again on \
            another route, model or depth. focus makes it the one the user means by \"it\". \
            interrupt, show_changes, keep and undo do not work yet. When several jobs fit, the \
            answer is a question to ask the user.",
        ops: ops.map(|(op, tier)| Op::new(op, tier, ObservesRule::None)).into(),
        timeout_ms: AT_ONCE_MS,
        budget: BRAIN,
        rung: Rung::AppApi,
    }
}
