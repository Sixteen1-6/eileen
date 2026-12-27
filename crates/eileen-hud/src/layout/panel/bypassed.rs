//! What the bypass mode let through (BUILD.md section 2.20): while it is on, each thing that it is on
//! for with its own time, then the calls that would have asked or been refused, the newest first.
//! The list stays when the mode ends, so the user can look at what was done while they were away,
//! and a page of it stays at the same calls when new ones come in at its top.

use std::time::Duration;

use eileen_contracts::hud::{HudBypass, HudBypassedCall};
use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::Tier;

use super::super::Standing;
use super::super::bypass::{longest_first, time};
use super::{
    Block, Ctx, FINE, ON_PAGES, Panel, START_LINES, Tone, Words, indent, minutes_since, until,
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
            let line = format!("{}: {left}", cover.what);
            let words = Words::quoted(&line, ctx.inner(), FINE, ON_PAGES, ctx);
            Block::Text { words, tone: Tone::Plain }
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
    // The line that counts them stands for one of the older calls.
    let unlisted = usize::try_from(older.saturating_sub(1)).ok();
    Panel { unlisted, ..Panel::new("What I let through", blocks) }
}

/// One call: what it did, what Eileen would have done without the mode, when, and whose it was.
/// Her own words come before the name, which is someone else's and may be long.
fn call(call: &HudBypassedCall, ctx: Ctx<'_>) -> Block {
    let otherwise = match call.tier {
        Tier::Blocked => "refused",
        Tier::Observe | Tier::Reversible | Tier::Consequential => "asked",
    };
    let ago = ago(call.at, ctx.now);
    let whose = format!("I would have {otherwise}. {ago}, by {}", call.by);
    let beside = ctx.inner().saturating_sub(indent(ctx));
    let words = |said: &str, most| Words::quoted(said, beside, FINE, most, ctx);
    let (said, whose) = (words(&call.summary, ON_PAGES), words(&whose, START_LINES));
    Block::Call { tier: call.tier, said, whose: Some(whose) }
}

/// How long ago `at` was, in whole minutes, hours or days, whichever is the first that has two
/// digits or fewer.
fn ago(at: WallTime, now: WallTime) -> String {
    let minutes = minutes_since(at, now);
    match (minutes, minutes / 60) {
        (0, _) => "Just now".to_owned(),
        (minutes, _) if minutes < 100 => format!("{minutes} min ago"),
        (_, hours) if hours < 100 => format!("{hours} h ago"),
        (_, hours) => format!("{} d ago", hours / 24),
    }
}

/// How long the list says the same of when each call was.
pub(in crate::layout) fn let_through_for(
    calls: &[HudBypassedCall],
    now: WallTime,
) -> Option<Duration> {
    let next = |call: &HudBypassedCall| {
        let minutes = minutes_since(call.at, now);
        let next = match (minutes, minutes / 60) {
            (minutes, _) if minutes < 100 => minutes + 1,
            (_, hours) if hours < 100 => (hours + 1) * 60,
            (_, hours) => (hours / 24 + 1) * 24 * 60,
        };
        until(call.at, next, now)
    };
    calls.iter().filter_map(next).min()
}
