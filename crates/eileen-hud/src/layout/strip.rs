//! The strip's rows: the controls the user can click (the mic, the open approvals with Allow and
//! Deny, and "start it anyway" for each queued job) and a count of approvals that did not fit.
//! The strip sends what a click hits with the click's `physical` flag; the core ignores an
//! approval, a mute change or "start it anyway" that was not physical.

use eileen_contracts::bus::{HudOnlyReason, VoiceApproval};
use eileen_contracts::hud::{HudApproval, HudInput, HudJob, HudState, MicState};
use eileen_contracts::ids::WallTime;
use eileen_contracts::jobs::{JobStatus, Tier};

use super::{
    BUTTON, Ctx, GAP, LINE, PAD, SMALL, SMALL_LINE, Stack, TEXT, bold, centred, offset, panel,
    portion, right, signed, span, text,
};
use crate::draw::{Align, Icon, Item, Rect, Rgba, Text, Weight};

/// The most approvals the strip shows at once; the rest wait behind a count.
pub(super) const MAX_APPROVALS: usize = 3;

// Sizes in device-independent pixels at 100 percent.
/// The icon inside the mic button.
const ICON: u32 = 20;
/// The mic level meter's height.
const METER: u32 = 4;
/// A small button's height, the height of a queued job's row, and two lines of small text.
const CONTROL: u32 = 2 * SMALL_LINE;
/// Allow and Deny's width.
const CONTROL_WIDTH: u32 = 64;
/// "Start anyway"'s width.
const START_WIDTH: u32 = 104;
/// A small button's corner radius.
const CONTROL_RADIUS: u32 = 6;
/// The stripe that shows an approval's tier.
const STRIPE: u32 = 3;
/// An approval's row: two lines of summary, then its buttons.
const APPROVAL: u32 = 2 * LINE + GAP + CONTROL;

/// One row of the strip.
#[derive(Debug)]
pub(super) enum Row<'a> {
    /// The mic button and the mic's state.
    Mic(&'a MicState),
    /// An open approval.
    Approval(&'a HudApproval),
    /// How many approvals did not fit.
    More(usize),
    /// A queued job, with "start it anyway".
    Queued(&'a HudJob),
}

impl Row<'_> {
    /// The row's height in device-independent pixels.
    const fn height(&self) -> u32 {
        match self {
            Self::Mic(_) => BUTTON,
            Self::Approval(_) => APPROVAL,
            Self::More(_) => SMALL_LINE,
            Self::Queued(_) => CONTROL,
        }
    }
}

/// The rows that fit in `room` pixels: the mic always, then up to [`MAX_APPROVALS`] approvals
/// and a count of the rest, then one row per queued job. The caller leaves out of `room` what
/// the overlay must keep, such as the indicators.
pub(super) fn rows<'a>(state: &'a HudState, room: u32, ctx: Ctx<'_>) -> Vec<Row<'a>> {
    let mut rows = vec![Row::Mic(&state.mic)];
    let mut used = height(&rows, ctx);
    let mut push = |rows: &mut Vec<Row<'a>>, row: Row<'a>| {
        let more = ctx.px(GAP).saturating_add(ctx.px(row.height()));
        let fits = used.saturating_add(more) <= room;
        if fits {
            used = used.saturating_add(more);
            rows.push(row);
        }
        fits
    };
    let mut hidden = state.approvals.len().saturating_sub(MAX_APPROVALS);
    for approval in state.approvals.iter().take(MAX_APPROVALS) {
        if !push(&mut rows, Row::Approval(approval)) {
            hidden += 1;
        }
    }
    if hidden > 0 {
        push(&mut rows, Row::More(hidden));
    }
    for job in state.jobs.iter().filter(|job| job.status == JobStatus::Queued) {
        push(&mut rows, Row::Queued(job));
    }
    rows
}

/// The strip's height for these rows, padding and gaps included.
pub(super) fn height(rows: &[Row<'_>], ctx: Ctx<'_>) -> u32 {
    let gaps = ctx.px(GAP).saturating_mul(u32::try_from(rows.len().saturating_sub(1)).unwrap_or(0));
    rows.iter()
        .map(|row| ctx.px(row.height()))
        .fold(ctx.px(PAD).saturating_mul(2).saturating_add(gaps), u32::saturating_add)
}

/// Draws the strip's background and its rows, the first against the corner's edge.
pub(super) fn draw(items: &mut Vec<Item>, rows: &[Row<'_>], strip: Rect, up: bool, ctx: Ctx<'_>) {
    panel(items, strip, ctx);
    let pad = ctx.px(PAD);
    let top = offset(strip.y, pad);
    let bottom = offset(strip.y, strip.h).saturating_sub(signed(pad));
    let (start, limit) = if up { (bottom, top) } else { (top, bottom) };
    let x = offset(strip.x, pad);
    let w = strip.w.saturating_sub(pad.saturating_mul(2));
    let mut stack = Stack::new(x, w, start, up, limit, ctx.px(GAP));
    for row in rows {
        let Some(rect) = stack.take(ctx.px(row.height())) else { break };
        match row {
            Row::Mic(state) => mic(items, state, rect, ctx),
            Row::Approval(approval) => self::approval(items, approval, rect, ctx),
            Row::More(count) => {
                let noun = if *count == 1 { "approval" } else { "approvals" };
                let line = format!("{count} more {noun} waiting");
                items.push(text(rect, line, ctx.px(SMALL), ctx.theme.dim, 1));
            }
            Row::Queued(job) => queued(items, job, rect, ctx),
        }
    }
}

/// The mic button, which toggles mute, and the mic's state beside it.
fn mic(items: &mut Vec<Item>, mic: &MicState, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let size = ctx.px(BUTTON);
    let button = Rect { x: row.x, y: row.y, w: size, h: size };
    let (icon, colour, label) = match mic {
        MicState::LoadingSpeech => (Icon::Hourglass, theme.dim, "Loading speech".to_owned()),
        MicState::Listening => (Icon::Mic, theme.text, "Listening".to_owned()),
        MicState::Hearing { .. } => (Icon::Mic, theme.live, "Hearing".to_owned()),
        MicState::Muted => (Icon::MicOff, theme.alert, "Muted".to_owned()),
        MicState::Dictating { target } => {
            (Icon::Keyboard, theme.accent, format!("Dictating into {target}"))
        }
        MicState::SpeechRestarting => (Icon::Hourglass, theme.dim, "Speech restarting".to_owned()),
    };
    items.push(Item::Fill { rect: button, radius: size / 2, colour: theme.track });
    if let Some(border) = theme.border {
        let width = ctx.line_width();
        items.push(Item::Stroke { rect: button, radius: size / 2, width, colour: border });
    }
    items.push(Item::Icon { rect: centred(button, ctx.px(ICON).min(size)), icon, colour });
    items.push(Item::Hit { rect: button, input: HudInput::ToggleMute });

    let x = offset(button.x, size + ctx.px(GAP));
    let w = span(x, right(&row));
    let mut label_box = Rect { x, y: button.y, w, h: size };
    if let MicState::Hearing { level_pct } = mic {
        let meter = ctx.px(METER).max(1);
        label_box.h = size.saturating_sub(meter + ctx.px(GAP));
        let track = Rect { x, y: offset(button.y, size.saturating_sub(meter)), w, h: meter };
        let filled = Rect { w: portion(w, *level_pct), ..track };
        items.push(Item::Fill { rect: track, radius: meter / 2, colour: theme.track });
        items.push(Item::Fill { rect: filled, radius: meter / 2, colour: theme.live });
    }
    items.push(bold(label_box, label, ctx.px(TEXT), theme.text));
}

/// An approval: its tier's stripe, its summary, Allow and Deny, how it can be answered by voice
/// and when it declines by default.
fn approval(items: &mut Vec<Item>, approval: &HudApproval, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let stripe = match approval.tier {
        Tier::Observe => theme.dim,
        Tier::Reversible => theme.accent,
        Tier::Consequential => theme.warn,
        Tier::Blocked => theme.alert,
    };
    let stripe_w = ctx.px(STRIPE).max(1);
    items.push(Item::Fill {
        rect: Rect { w: stripe_w, ..row },
        radius: stripe_w / 2,
        colour: stripe,
    });

    let gap = ctx.px(GAP);
    let x = offset(row.x, stripe_w + gap);
    // The buttons sit on the row's bottom edge and the summary takes what is left above them,
    // so separately rounded parts never pass the row.
    let (w, h) = (ctx.px(CONTROL_WIDTH), ctx.px(CONTROL).min(row.h));
    let y = offset(row.y, row.h - h);
    let summary_h = span(row.y, y.saturating_sub(signed(gap)));
    let allow = Rect { x, y, w, h };
    let deny = Rect { x: offset(right(&allow), gap), y, w, h };
    button(
        items,
        allow,
        "Allow",
        (theme.accent, theme.on_accent),
        HudInput::Approve(approval.id),
        ctx,
    );
    button(items, deny, "Deny", (theme.track, theme.text), HudInput::Deny(approval.id), ctx);

    let summary = Rect { x, y: row.y, w: span(x, right(&row)), h: summary_h };
    items.push(Item::Text(Text {
        rect: summary,
        content: approval.summary.clone(),
        size: ctx.px(TEXT),
        weight: Weight::Bold,
        colour: theme.text,
        max_lines: 2,
        align: Align::Start,
    }));

    let hint_x = offset(right(&deny), gap);
    let hint_w = span(hint_x, right(&row));
    let line = ctx.px(SMALL_LINE).min(h);
    let first = Rect { x: hint_x, y, w: hint_w, h: line };
    let second_y = offset(y, line);
    let second = Rect { x: hint_x, y: second_y, w: hint_w, h: span(second_y, offset(y, h)) };
    items.push(text(first, voice_hint(approval), ctx.px(SMALL), theme.dim, 1));
    items.push(text(second, declines(approval.deadline, ctx.now), ctx.px(SMALL), theme.dim, 1));
}

/// How the approval can be answered by voice, or why only by click.
fn voice_hint(approval: &HudApproval) -> String {
    match &approval.voice {
        VoiceApproval::ActionWord { word, .. } => match approval.seconds_left_voice {
            Some(seconds) => format!("Say \"{word}\" ({seconds} s)"),
            None => "Click to answer".to_owned(),
        },
        VoiceApproval::HudOnly { reason } => match reason {
            HudOnlyReason::OtherAudio => "Audio playing: click only",
            HudOnlyReason::MicInUse => "Mic busy: click only",
            HudOnlyReason::Unparsed => "Unclear call: click only",
            HudOnlyReason::RunsCode => "Runs code: click only",
            HudOnlyReason::Fleet => "Test run: click only",
        }
        .to_owned(),
    }
}

/// The countdown to the default decline, from the HUD's own clock: whole seconds rounded up
/// under 100, then whole minutes rounded up.
pub(super) fn declines(deadline: WallTime, now: WallTime) -> String {
    let micros = deadline.0.saturating_sub(now.0);
    if micros <= 0 {
        return "Declining now".to_owned();
    }
    let seconds = micros.saturating_add(999_999) / 1_000_000;
    if seconds < 100 {
        format!("Declines in {seconds} s")
    } else {
        format!("Declines in {} min", seconds.saturating_add(59) / 60)
    }
}

/// A queued job's row: its name, and "Start anyway", which admits it without waiting for
/// available memory or a quiet paging rate, though never past the commit headroom floor.
fn queued(items: &mut Vec<Item>, job: &HudJob, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let w = ctx.px(START_WIDTH).min(row.w);
    let start = Rect { x: right(&row).saturating_sub(signed(w)), w, ..row };
    let label = Rect { w: span(row.x, start.x.saturating_sub(signed(ctx.px(GAP)))), ..row };
    let line = format!("{} is waiting", job.name);
    items.push(text(label, line, ctx.px(SMALL), theme.text, 1));
    button(
        items,
        start,
        "Start anyway",
        (theme.track, theme.text),
        HudInput::StartAnyway(job.id),
        ctx,
    );
}

/// A small button: its fill, a border in high contrast, its centred label and its hit area.
fn button(
    items: &mut Vec<Item>,
    rect: Rect,
    label: &str,
    (fill, ink): (Rgba, Rgba),
    input: HudInput,
    ctx: Ctx<'_>,
) {
    let radius = ctx.px(CONTROL_RADIUS);
    items.push(Item::Fill { rect, radius, colour: fill });
    if let Some(colour) = ctx.theme.border {
        items.push(Item::Stroke { rect, radius, width: ctx.line_width(), colour });
    }
    items.push(Item::Text(Text {
        rect,
        content: label.to_owned(),
        size: ctx.px(SMALL),
        weight: Weight::Bold,
        colour: ink,
        max_lines: 1,
        align: Align::Centre,
    }));
    items.push(Item::Hit { rect, input });
}
