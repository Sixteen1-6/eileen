//! The overlay's boxes, which take no clicks: the indicators row and the live jobs.

use eileen_contracts::hud::{HudJob, Indicators};
use eileen_contracts::jobs::JobStatus;

use super::{
    Ctx, GAP, LINE, PAD, SMALL, SMALL_LINE, Stack, TEXT, bold, offset, panel, portion, right,
    signed, span, text,
};
use crate::draw::{Align, Icon, Item, Rect, Text, Weight};
use crate::protocol::MAX_JOBS;

// Sizes in device-independent pixels at 100 percent.
/// An indicator icon.
const INDICATOR: u32 = 18;
/// The plan usage figure's width.
const USAGE_WIDTH: u32 = 36;
/// The space above and below a job's two lines.
const JOB_PAD: u32 = 6;
/// A job's box: its name, then its route, status and last line.
const JOB: u32 = 2 * JOB_PAD + LINE + SMALL_LINE;
/// A job's progress bar.
const PROGRESS: u32 = 2;

/// The height the indicators row takes on the overlay with the gap before it, or zero when no
/// indicator is on. The strip leaves this much of the column free, so approvals and queued
/// jobs never push the recording and off-the-record icons off the screen.
pub(super) fn indicators_room(indicators: &Indicators, ctx: Ctx<'_>) -> u32 {
    if any_on(indicators) { ctx.px(GAP).saturating_add(row_height(ctx)) } else { 0 }
}

/// Whether any indicator shows.
const fn any_on(indicators: &Indicators) -> bool {
    indicators.recording
        || indicators.off_the_record
        || indicators.learning
        || indicators.brain_warming
        || indicators.rendering_voice
        || indicators.desktop_jobs_paused
        || indicators.plan_usage_pct.is_some()
}

/// The indicators row's height.
fn row_height(ctx: Ctx<'_>) -> u32 {
    ctx.px(INDICATOR).saturating_add(ctx.px(PAD / 2).saturating_mul(2))
}

/// The indicators row: one icon per indicator that is on, and plan usage with its figure.
pub(super) fn indicators(
    items: &mut Vec<Item>,
    stack: &mut Stack,
    indicators: &Indicators,
    ctx: Ctx<'_>,
) {
    let theme = ctx.theme;
    let flags = [
        (indicators.recording, Icon::Recording, theme.alert),
        (indicators.off_the_record, Icon::OffTheRecord, theme.warn),
        (indicators.learning, Icon::Learning, theme.text),
        (indicators.brain_warming, Icon::Warming, theme.dim),
        (indicators.rendering_voice, Icon::Voice, theme.dim),
        (indicators.desktop_jobs_paused, Icon::Paused, theme.warn),
    ];
    if !any_on(indicators) {
        return;
    }
    let on: Vec<_> = flags.iter().filter(|(on, ..)| *on).collect();
    let pad = ctx.px(PAD / 2);
    let icon = ctx.px(INDICATOR);
    let Some(row) = stack.take(row_height(ctx)) else { return };
    panel(items, row, ctx);
    let gap = ctx.px(GAP);
    let mut x = offset(row.x, ctx.px(PAD));
    let y = offset(row.y, pad);
    // When rounding leaves the row short, it keeps the icons that fit.
    let end = right(&row).saturating_sub(signed(ctx.px(PAD)));
    let fits = |x: i32, w: u32| offset(x, w) <= end;
    for (_, kind, colour) in on {
        if !fits(x, icon) {
            return;
        }
        items.push(Item::Icon {
            rect: Rect { x, y, w: icon, h: icon },
            icon: *kind,
            colour: *colour,
        });
        x = offset(x, icon + gap);
    }
    let usage_width = ctx.px(USAGE_WIDTH);
    if let Some(pct) = indicators.plan_usage_pct
        && fits(x, icon + gap / 2 + usage_width)
    {
        let colour = if pct >= 90 { theme.warn } else { theme.dim };
        items.push(Item::Icon { rect: Rect { x, y, w: icon, h: icon }, icon: Icon::Gauge, colour });
        let figure = Rect { x: offset(x, icon + gap / 2), y, w: usage_width, h: icon };
        items.push(text(figure, format!("{pct}%"), ctx.px(SMALL), theme.text, 1));
    }
}

/// One box per live job, in the core's order, until the work area runs out: its ordinal, name,
/// route, status and last line, a progress bar when it reports one, and an accent border on
/// the job the user is focused on.
pub(super) fn jobs(items: &mut Vec<Item>, stack: &mut Stack, jobs: &[HudJob], ctx: Ctx<'_>) {
    let theme = ctx.theme;
    for job in jobs.iter().take(MAX_JOBS) {
        let Some(rect) = stack.take(ctx.px(JOB)) else { return };
        panel(items, rect, ctx);
        if job.focus {
            let radius = ctx.px(super::RADIUS);
            let width = ctx.line_width();
            items.push(Item::Stroke { rect, radius, width, colour: theme.accent });
        }
        let pad = ctx.px(PAD);
        let left = offset(rect.x, pad);
        let end = right(&rect).saturating_sub(signed(pad));
        let top = offset(rect.y, ctx.px(JOB_PAD));
        let line = ctx.px(LINE);

        let name_x = match job.ordinal {
            None => left,
            Some(ordinal) => {
                let badge = Rect { x: left, y: top, w: line, h: line };
                items.push(Item::Fill { rect: badge, radius: line / 2, colour: theme.track });
                items.push(Item::Text(Text {
                    rect: badge,
                    content: ordinal.to_string(),
                    size: ctx.px(SMALL),
                    weight: Weight::Bold,
                    colour: theme.text,
                    max_lines: 1,
                    align: Align::Centre,
                }));
                offset(right(&badge), ctx.px(GAP))
            }
        };
        let name = Rect { x: name_x, y: top, w: span(name_x, end), h: line };
        items.push(bold(name, job.name.clone(), ctx.px(TEXT), theme.text));

        let (status, colour) = status(job, ctx);
        let detail = match &job.line {
            Some(last) => format!("{}, {status}: {}", job.route, last.get()),
            None => format!("{}, {status}", job.route),
        };
        // The progress bar sits in the bottom padding and the second line ends above it, so
        // separately rounded parts never overlap.
        let bottom = offset(rect.y, rect.h);
        let bar_h = ctx.px(PROGRESS).max(1);
        let bar_y = bottom.saturating_sub(signed(ctx.px(JOB_PAD / 2) + bar_h));
        let second_y = offset(top, line);
        let second_end = bottom.saturating_sub(signed(ctx.px(JOB_PAD))).min(bar_y);
        let second =
            Rect { x: name_x, y: second_y, w: span(name_x, end), h: span(second_y, second_end) };
        items.push(text(second, detail, ctx.px(SMALL), colour, 1));

        if let Some(pct) = job.pct {
            let track = Rect { x: left, y: bar_y, w: span(left, end), h: bar_h };
            items.push(Item::Fill { rect: track, radius: bar_h / 2, colour: theme.track });
            let done = Rect { w: portion(track.w, pct), ..track };
            items.push(Item::Fill { rect: done, radius: bar_h / 2, colour: theme.accent });
        }
    }
}

/// A job's status word and its colour; paused wins over the status.
const fn status(job: &HudJob, ctx: Ctx<'_>) -> (&'static str, crate::draw::Rgba) {
    let theme = ctx.theme;
    if job.paused {
        return ("paused", theme.warn);
    }
    match job.status {
        JobStatus::Queued => ("queued", theme.dim),
        JobStatus::Running => ("working", theme.text),
        JobStatus::Blocked => ("blocked", theme.warn),
        JobStatus::AwaitingApproval => ("waiting for you", theme.warn),
        JobStatus::Completed => ("done", theme.live),
        JobStatus::Failed => ("failed", theme.alert),
        JobStatus::Cancelled => ("cancelled", theme.dim),
        JobStatus::Interrupted => ("interrupted", theme.alert),
    }
}
