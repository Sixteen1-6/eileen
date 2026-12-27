//! The overlay's boxes, which take no clicks: the indicators row and the machine chip, who holds
//! the input lock, Eileen's short note, what she is saying, the live jobs and the suggestions.

use eileen_contracts::hud::{HudJob, HudState, Indicators, MachineChip};
use eileen_contracts::jobs::JobStatus;

use super::words::{BODY, FINE, Words};
use super::{
    Ctx, GAP, LINE, PAD, SMALL, SMALL_LINE, Stack, TEXT, bold, bold_centred, offset, panel,
    portion, right, signed, span, text,
};
use crate::draw::{Icon, Item, Rect};
use crate::protocol::{MAX_JOBS, MAX_SUGGESTIONS};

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
/// The most lines of what Eileen is saying.
const SPEAKING_LINES: u32 = 3;
/// The most lines of her short note: room for a lookup's long name and for why it failed.
const HINT_LINES: u32 = 5;

/// The height the indicators row and the machine chip take on the overlay with the gap before
/// each, or zero when neither shows. The strip leaves this much of the column free, so
/// approvals, queued jobs and panels never push the recording and off-the-record icons or the
/// chip off the screen.
pub(super) fn indicators_room(indicators: &Indicators, ctx: Ctx<'_>) -> u32 {
    let row = ctx.px(GAP).saturating_add(row_height(ctx));
    let rows = u32::from(any_on(indicators)) + u32::from(indicators.machine.is_some());
    row.saturating_mul(rows)
}

/// The height that two notices take on the overlay with the gap before each: who holds the mouse and
/// keyboard, and Eileen's short note. Nothing else tells of either, so the strip leaves this much of
/// the column free as well, once the user can answer what waits for them there. A panel with a long
/// text would else take all of it.
pub(super) fn notices_room(state: &HudState, ctx: Ctx<'_>) -> u32 {
    let lock = state.input_lock.as_ref().map(|_| lock_height(ctx));
    let note = state.hint.as_ref().map(|note| box_height(&hint_words(note, ctx), ctx));
    let rows = [lock, note].into_iter().flatten().map(|h| ctx.px(GAP).saturating_add(h));
    rows.fold(0, u32::saturating_add)
}

/// Whether any indicator shows. `go_back`, `save_test` and `bypass` are left out: they show on the
/// strip and have no icon here.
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
        items.push(text(figure, format!("{pct}%"), ctx.px(SMALL), theme.text));
    }
}

/// The machine chip: what the live re-check let go and why, tight memory or battery saver, in
/// the chip's own words, which never name an audio endpoint. In the warning colour while
/// something is paused or battery saver holds idle work back.
pub(super) fn machine_chip(
    items: &mut Vec<Item>,
    stack: &mut Stack,
    chip: &MachineChip,
    ctx: Ctx<'_>,
) {
    let theme = ctx.theme;
    let Some(row) = stack.take(row_height(ctx)) else { return };
    panel(items, row, ctx);
    let colour = if chip.paused.is_empty() && !chip.battery_saver { theme.dim } else { theme.warn };
    let icon = ctx.px(INDICATOR);
    let x = offset(row.x, ctx.px(PAD));
    let y = offset(row.y, ctx.px(PAD / 2));
    items.push(Item::Icon { rect: Rect { x, y, w: icon, h: icon }, icon: Icon::Machine, colour });
    let line_x = offset(x, icon + ctx.px(GAP));
    let end = right(&row).saturating_sub(signed(ctx.px(PAD)));
    let line = Rect { x: line_x, y, w: span(line_x, end), h: icon };
    items.push(text(line, chip.line.get().clone(), ctx.px(SMALL), theme.text));
}

/// What Eileen is saying, in up to three lines.
pub(super) fn speaking(items: &mut Vec<Item>, stack: &mut Stack, words: &str, ctx: Ctx<'_>) {
    let words = Words::new(words, ctx.inner(), BODY, SPEAKING_LINES, ctx);
    let Some(rect) = stack.take(box_height(&words, ctx)) else { return };
    panel(items, rect, ctx);
    items.push(words.draw(inset(rect, ctx.px(PAD)), ctx.theme.text));
}

/// The height of a box with these words.
fn box_height(words: &Words, ctx: Ctx<'_>) -> u32 {
    ctx.px(2 * PAD + words.height())
}

/// Eileen's short note: what came of a lookup that nobody asked for, or why a click did nothing.
pub(super) fn hint(items: &mut Vec<Item>, stack: &mut Stack, note: &str, ctx: Ctx<'_>) {
    let words = hint_words(note, ctx);
    let Some(rect) = stack.take(box_height(&words, ctx)) else { return };
    panel(items, rect, ctx);
    items.push(words.draw(inset(rect, ctx.px(PAD)), ctx.theme.text));
}

fn hint_words(note: &str, ctx: Ctx<'_>) -> Words {
    Words::new(note, ctx.inner(), FINE, HINT_LINES, ctx)
}

/// The job holding the mouse and keyboard.
pub(super) fn input_lock(items: &mut Vec<Item>, stack: &mut Stack, holder: &str, ctx: Ctx<'_>) {
    let Some(rect) = stack.take(lock_height(ctx)) else { return };
    panel(items, rect, ctx);
    let line = format!("{holder} is using the mouse and keyboard");
    items.push(text(inset(rect, ctx.px(PAD)), line, ctx.px(SMALL), ctx.theme.warn));
}

/// The height of its box.
fn lock_height(ctx: Ctx<'_>) -> u32 {
    ctx.px(2 * PAD + SMALL_LINE)
}

/// Up to three things the user could say here, under "Try saying".
pub(super) fn suggestions(
    items: &mut Vec<Item>,
    stack: &mut Stack,
    suggestions: &[String],
    ctx: Ctx<'_>,
) {
    let shown = suggestions.iter().take(MAX_SUGGESTIONS);
    let Ok(count) = u32::try_from(shown.len()) else { return };
    if count == 0 {
        return;
    }
    let Some(rect) = stack.take(ctx.px(2 * PAD + SMALL_LINE * (count + 1))) else { return };
    panel(items, rect, ctx);
    let inner = inset(rect, ctx.px(PAD));
    let line = ctx.px(SMALL_LINE);
    let bottom = offset(inner.y, inner.h);
    let mut y = inner.y;
    let lines = std::iter::once(("Try saying".to_owned(), ctx.theme.dim))
        .chain(shown.map(|said| (format!("\"{said}\""), ctx.theme.text)));
    for (content, colour) in lines {
        // The last line ends at the box's padding, so separately rounded lines never pass it.
        let h = line.min(span(y, bottom));
        items.push(text(Rect { y, h, ..inner }, content, ctx.px(SMALL), colour));
        y = offset(y, h);
    }
}

/// `rect` less `pad` on every side.
fn inset(rect: Rect, pad: u32) -> Rect {
    Rect {
        x: offset(rect.x, pad),
        y: offset(rect.y, pad),
        w: rect.w.saturating_sub(pad.saturating_mul(2)),
        h: rect.h.saturating_sub(pad.saturating_mul(2)),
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
                items.push(bold_centred(badge, ordinal.to_string(), ctx.px(SMALL), theme.text));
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
        items.push(text(second, detail, ctx.px(SMALL), colour));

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
