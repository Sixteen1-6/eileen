//! What the bypass mode let through (BUILD.md section 2.20): while it is on, each thing that it is on
//! for with its own time, then the calls that would have asked or been refused, the newest first.
//! The list stays when the mode ends, so the user can look at what was done while they were away.

use eileen_contracts::hud::{HudBypass, HudBypassedCall};
use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::Tier;

use super::super::Standing;
use super::super::bypass::{longest_first, time};
use super::{
    Block, Ctx, FINE, ON_PAGES, Panel, READ_ON_PAGES, START_LINES, Tone, Words, indent, shown,
};

/// The list's title and blocks. While the display is out of date it does not say what is allowed
/// now, because nobody knows: the bar says that much.
pub(super) fn panel(
    calls: &[HudBypassedCall],
    older: u32,
    mode: Option<&HudBypass>,
    ctx: Ctx<'_>,
) -> Panel {
    let mut blocks = Vec::new();
    let known = mode.filter(|_| ctx.standing == Standing::Latest);
    let covers = known.map(|mode| longest_first(&mode.covers)).unwrap_or_default();
    if !covers.is_empty() {
        blocks.push(Block::heading("Allowed now", ctx));
        blocks.extend(covers.into_iter().map(|cover| {
            let left = cover.seconds_left.map(|seconds| format!("{} left", time(seconds)));
            let left = left.unwrap_or_else(|| "no time limit".to_owned());
            let line = format!("{}: {left}", shown(&cover.what, READ_ON_PAGES));
            Block::line(&line, Tone::Plain, ctx)
        }));
        blocks.push(Block::heading("Let through", ctx));
    }
    if calls.is_empty() && older == 0 {
        blocks.push(Block::line("Nothing was let through.", Tone::Dim, ctx));
    }
    blocks.extend(calls.iter().map(|call| self::call(call, ctx)));
    if older > 0 {
        let calls = if older == 1 { "call is" } else { "calls are" };
        let line = format!("{older} older {calls} not listed.");
        blocks.push(Block::line(&line, Tone::Dim, ctx));
    }
    Panel::new("What I let through", blocks)
}

/// One call: what it did, whose it was, when, and what Eileen would have done without the mode.
fn call(call: &HudBypassedCall, ctx: Ctx<'_>) -> Block {
    let otherwise = match call.tier {
        Tier::Blocked => "refused",
        Tier::Observe | Tier::Reversible | Tier::Consequential => "asked",
    };
    let whose = format!("{}, {}. I would have {otherwise}.", call.by, ago(call.at, ctx.now));
    let beside = ctx.inner().saturating_sub(indent(ctx));
    let words = |said: &str, most| Words::new(&shown(said, READ_ON_PAGES), beside, FINE, most, ctx);
    let (said, whose) = (words(&call.summary, ON_PAGES), words(&whose, START_LINES));
    Block::Call { tier: call.tier, said, whose: Some(whose) }
}

/// How long ago `at` was, in whole minutes, hours or days, whichever is the first that has two
/// digits or fewer.
fn ago(at: WallTime, now: WallTime) -> String {
    let minutes = now.0.saturating_sub(at.0).max(0) / 60_000_000;
    match (minutes, minutes / 60) {
        (0, _) => "just now".to_owned(),
        (minutes, _) if minutes < 100 => format!("{minutes} min ago"),
        (_, hours) if hours < 100 => format!("{hours} h ago"),
        (_, hours) => format!("{} d ago", hours / 24),
    }
}
