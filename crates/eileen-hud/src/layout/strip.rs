//! The strip's rows: the controls the user can click (the mic, the first run's choices, the open
//! approvals with Allow and Deny, Continue after the user took over, "start it anyway" for each
//! queued job, the open panel and a greyed heard line), a count of approvals that did not fit, the
//! lease's countdown, what was heard, and the live thumbnail of a window a job works in (a DWM
//! thumbnail, which BUILD.md section 2.9 places in the strip). The rows that change most often come
//! last, so streaming words never move a button under the pointer. The strip sends what a click
//! hits with the click's `physical` flag; the core ignores an approval, a mute change, "start it
//! anyway" or first-run consent that was not physical.

use eileen_contracts::bus::{HudOnlyReason, VoiceApproval};
use eileen_contracts::hud::{
    HudApproval, HudInput, HudJob, HudLease, HudState, HudWatch, MicState,
};
use eileen_contracts::ids::{JobId, Personal, TurnId, WallTime};
use eileen_contracts::jobs::{JobStatus, Tier};

use super::first_run::{self, FirstRun};
use super::panel::{self as hud_panel, Panel};
use super::{
    BUTTON, Ctx, GAP, INNER, LINE, PAD, SMALL, SMALL_LINE, Stack, Standing, TEXT, WIDTH, bold,
    centred, lines_for, offset, panel, portion, right, signed, span, tail, text,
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
pub(super) const CONTROL: u32 = 2 * SMALL_LINE;
/// Allow and Deny's width.
pub(super) const CONTROL_WIDTH: u32 = 64;
/// "Start anyway"'s width.
const START_WIDTH: u32 = 104;
/// A small button's corner radius.
const CONTROL_RADIUS: u32 = 6;
/// The stripe that shows an approval's tier.
const STRIPE: u32 = 3;
/// An approval's row: two lines of summary, then its buttons.
const APPROVAL: u32 = 2 * LINE + GAP + CONTROL;
/// Continue's width.
const CONTINUE_WIDTH: u32 = 80;
/// The most lines the heard words take.
const HEARD_LINES: u8 = 2;
/// The live thumbnail's height: 16 by 9 across the strip's inner width.
const THUMBNAIL: u32 = (WIDTH - 2 * PAD) * 9 / 16;
/// The watch row: what the window is, then its thumbnail.
const WATCH: u32 = SMALL_LINE + GAP + THUMBNAIL;

/// One row of the strip.
#[derive(Debug)]
pub(super) enum Row<'a> {
    /// The mic button and the mic's state, with a ring while the conversation window is open.
    Mic(&'a HudState),
    /// The first run's choices, its getting-ready bar or its reveal.
    FirstRun(FirstRun),
    /// An open approval.
    Approval(&'a HudApproval),
    /// How many approvals did not fit.
    More(usize),
    /// A job holds the foreground, or the user took it back.
    Lease(Lease<'a>),
    /// A queued job, with "start it anyway".
    Queued(&'a HudJob),
    /// The open panel.
    Panel(Panel),
    /// What was heard.
    Heard(Heard),
    /// The window a job works in.
    Watch(&'a HudWatch),
}

/// What was heard, ready to draw.
#[derive(Debug)]
pub(super) struct Heard {
    /// The words, or the newest part of live words after an ellipsis. Personal, so a `Debug`
    /// print of a row leaves them out.
    words: Personal<String>,
    /// The lines the words take, by the layout's estimate.
    lines: u8,
    /// Whether the words were not for Eileen: greyed, and a tap runs them as `turn`.
    not_addressed: Option<TurnId>,
}

/// The foreground lease, with the job's name looked up.
#[derive(Debug)]
pub(super) enum Lease<'a> {
    /// The job holds the foreground for `seconds` more.
    Active { job: &'a str, seconds: u16 },
    /// The user took over and the job stopped.
    TookOver { job: &'a str },
}

impl Row<'_> {
    /// The row's height in device-independent pixels.
    fn height(&self) -> u32 {
        match self {
            Self::Mic(..) => BUTTON,
            Self::Heard(heard) => {
                let hint = if heard.not_addressed.is_some() { SMALL_LINE } else { 0 };
                LINE * u32::from(heard.lines) + hint
            }
            Self::Lease(_) | Self::Queued(_) => CONTROL,
            Self::Approval(_) => APPROVAL,
            Self::More(_) => SMALL_LINE,
            Self::Panel(panel) => panel.height(),
            Self::FirstRun(first_run) => first_run.height(),
            Self::Watch(_) => WATCH,
        }
    }
}

/// The rows that fit in `room` pixels: the mic always, then the first run's row while it shows, up
/// to [`MAX_APPROVALS`] approvals and a count of the rest, the lease, one row per queued job, the
/// open panel (cut to the room left), what was heard (unless the user turned the transcript off),
/// and the watched window. Controls come first, so they keep the room when it is short, and words
/// that change as they stream come after them; an open panel takes the room it needs before the
/// heard words and the thumbnail, which show only in what it leaves. The caller leaves out of
/// `room` what the overlay must keep, such as the indicators.
pub(super) fn rows<'a>(state: &'a HudState, room: u32, ctx: Ctx<'_>) -> Vec<Row<'a>> {
    let mut rows = vec![Row::Mic(state)];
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
    if let Some(first_run) = state.first_run.as_ref().and_then(FirstRun::new) {
        push(&mut rows, Row::FirstRun(first_run));
    }
    let mut hidden = state.approvals.len().saturating_sub(MAX_APPROVALS);
    for approval in state.approvals.iter().take(MAX_APPROVALS) {
        if !push(&mut rows, Row::Approval(approval)) {
            hidden += 1;
        }
    }
    if hidden > 0 {
        push(&mut rows, Row::More(hidden));
    }
    if let Some(lease) = &state.lease {
        let name = |id: &JobId| {
            state.jobs.iter().find(|job| job.id == *id).map_or("A job", |job| job.name.as_str())
        };
        let lease = match lease {
            HudLease::Active { job, seconds_left } => {
                Lease::Active { job: name(job), seconds: *seconds_left }
            }
            HudLease::TookOver { job } => Lease::TookOver { job: name(job) },
        };
        push(&mut rows, Row::Lease(lease));
    }
    for job in state.jobs.iter().filter(|job| job.status == JobStatus::Queued) {
        push(&mut rows, Row::Queued(job));
    }
    if let Some(open) = &state.panel {
        let left = room.saturating_sub(height(&rows, ctx)).saturating_sub(ctx.px(GAP));
        if let Some(panel) = hud_panel::build(open, &state.jobs, ctx.dips(left), ctx) {
            push(&mut rows, Row::Panel(panel));
        }
    }
    if let Some(heard) = state.heard.as_ref().filter(|_| state.layout.show_transcript) {
        // Live words keep their newest part; a final line keeps its start, so the user sees
        // what a click on a greyed line would run.
        let said = heard.text.get();
        let words =
            if heard.is_final { said.clone() } else { tail(said, INNER, TEXT, HEARD_LINES) };
        let lines = lines_for(&words, INNER, TEXT, HEARD_LINES);
        let not_addressed = (heard.addressed == Some(false)).then_some(heard.turn);
        push(&mut rows, Row::Heard(Heard { words: Personal::new(words), lines, not_addressed }));
    }
    if let Some(watch) = &state.watch {
        push(&mut rows, Row::Watch(watch));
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
            Row::FirstRun(first_run) => first_run::draw(items, first_run, rect, ctx),
            Row::Heard(heard) => self::heard(items, heard, rect, ctx),
            Row::Lease(lease) => self::lease(items, lease, rect, ctx),
            Row::Approval(approval) => self::approval(items, approval, rect, ctx),
            Row::More(count) => {
                let noun = if *count == 1 { "approval" } else { "approvals" };
                let line = format!("{count} more {noun} waiting");
                items.push(text(rect, line, ctx.px(SMALL), ctx.theme.dim, 1));
            }
            Row::Queued(job) => queued(items, job, rect, ctx),
            Row::Panel(panel) => hud_panel::draw(items, panel, rect, ctx),
            Row::Watch(watch) => self::watch(items, watch, rect, ctx),
        }
    }
}

/// The mic button, with a ring while the conversation window is open, and the mic's state beside
/// it, or that the display is out of date when the HUD could not read what the core said last. A
/// click on it mutes, and on a mic shown as muted it ends that mute and no other.
fn mic(items: &mut Vec<Item>, state: &HudState, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let size = ctx.px(BUTTON);
    let button = Rect { x: row.x, y: row.y, w: size, h: size };
    let known = (ctx.standing == Standing::Latest).then_some(&state.mic);
    let (icon, colour, label) = match known {
        None => (Icon::Hourglass, theme.warn, "Display out of date".to_owned()),
        Some(MicState::LoadingSpeech) => (Icon::Hourglass, theme.dim, "Loading speech".to_owned()),
        Some(MicState::Listening) => (Icon::Mic, theme.text, "Listening".to_owned()),
        Some(MicState::Hearing { .. }) => (Icon::Mic, theme.live, "Hearing".to_owned()),
        Some(MicState::Muted) => (Icon::MicOff, theme.alert, "Muted".to_owned()),
        Some(MicState::Dictating { target }) => {
            (Icon::Keyboard, theme.accent, format!("Dictating into {target}"))
        }
        Some(MicState::SpeechRestarting) => {
            (Icon::Hourglass, theme.dim, "Speech restarting".to_owned())
        }
    };
    items.push(Item::Fill { rect: button, radius: size / 2, colour: theme.track });
    let ring = state.conversation.is_some() && known.is_some();
    let edge = if ring { Some(theme.accent) } else { theme.border };
    if let Some(colour) = edge {
        let width = ctx.line_width();
        items.push(Item::Stroke { rect: button, radius: size / 2, width, colour });
    }
    items.push(Item::Icon { rect: centred(button, ctx.px(ICON).min(size)), icon, colour });
    let input = if known == Some(&MicState::Muted) {
        HudInput::Unmute { epoch: state.mute.epoch }
    } else {
        HudInput::Mute
    };
    items.push(Item::Hit { rect: button, input });

    let x = offset(button.x, size + ctx.px(GAP));
    let w = span(x, right(&row));
    let mut label_box = Rect { x, y: button.y, w, h: size };
    if let Some(MicState::Hearing { level_pct }) = known {
        let meter = ctx.px(METER).max(1);
        label_box.h = size.saturating_sub(meter + ctx.px(GAP));
        let track = Rect { x, y: offset(button.y, size.saturating_sub(meter)), w, h: meter };
        let filled = Rect { w: portion(w, *level_pct), ..track };
        items.push(Item::Fill { rect: track, radius: meter / 2, colour: theme.track });
        items.push(Item::Fill { rect: filled, radius: meter / 2, colour: theme.live });
    }
    items.push(bold(label_box, label, ctx.px(TEXT), theme.text));
}

/// What was heard. Words that were not for Eileen are greyed, with a hint, and a click anywhere
/// on the row runs them as if they had been. The hint speaks as Eileen, like the rest of the HUD,
/// because the assistant's name is a setting the state does not carry.
fn heard(items: &mut Vec<Item>, heard: &Heard, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let hint_h = if heard.not_addressed.is_some() { ctx.px(SMALL_LINE).min(row.h) } else { 0 };
    let words = Rect { h: row.h - hint_h, ..row };
    let colour = if heard.not_addressed.is_some() { theme.dim } else { theme.text };
    items.push(text(words, heard.words.get().clone(), ctx.px(TEXT), colour, heard.lines));
    if let Some(turn) = heard.not_addressed {
        let hint = Rect { y: offset(row.y, words.h), h: hint_h, ..row };
        let line = "Not for me? Click if it was".to_owned();
        items.push(text(hint, line, ctx.px(SMALL), theme.accent, 1));
        items.push(Item::Hit { rect: row, input: HudInput::RunHeardLine { turn } });
    }
}

/// The lease: the countdown while a job holds the foreground, or "you took over" with Continue,
/// which lets paused desktop jobs act again.
fn lease(items: &mut Vec<Item>, lease: &Lease<'_>, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let line = ctx.px(SMALL_LINE).min(row.h);
    let first = Rect { h: line, ..row };
    let second_y = offset(row.y, line);
    let second = Rect { y: second_y, h: span(second_y, offset(row.y, row.h)), ..row };
    match lease {
        Lease::Active { job, seconds } => {
            let head = format!("{job} has the screen: {seconds} s");
            items.push(bold(first, head, ctx.px(SMALL), theme.warn));
            let hint = "Move the mouse to stop".to_owned();
            items.push(text(second, hint, ctx.px(SMALL), theme.dim, 1));
        }
        Lease::TookOver { job } => {
            let w = ctx.px(CONTINUE_WIDTH).min(row.w);
            let resume = Rect { x: right(&row).saturating_sub(signed(w)), w, ..row };
            let label_w = span(row.x, resume.x.saturating_sub(signed(ctx.px(GAP))));
            let head = "You took over, I stopped".to_owned();
            items.push(bold(Rect { w: label_w, ..first }, head, ctx.px(SMALL), theme.text));
            let paused = format!("{job} is paused");
            items.push(text(Rect { w: label_w, ..second }, paused, ctx.px(SMALL), theme.dim, 1));
            let colours = (theme.accent, theme.on_accent);
            button(items, resume, "Continue", colours, HudInput::ContinueDesktopJobs, ctx);
        }
    }
}

/// The window a job works in: what it is, and its live thumbnail below.
fn watch(items: &mut Vec<Item>, watch: &HudWatch, row: Rect, ctx: Ctx<'_>) {
    let line = ctx.px(SMALL_LINE).min(row.h);
    let label = format!("Watching {}", watch.label);
    items.push(text(Rect { h: line, ..row }, label, ctx.px(SMALL), ctx.theme.dim, 1));
    let y = offset(row.y, (line + ctx.px(GAP)).min(row.h));
    let thumbnail = Rect { y, h: span(y, offset(row.y, row.h)), ..row };
    items.push(Item::Thumbnail { rect: thumbnail, hwnd: watch.hwnd });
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
pub(super) fn button(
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
