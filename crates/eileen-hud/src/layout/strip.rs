//! The strip's rows: the controls the user can click (the mic, "Ask me again" on the bypass mode's
//! bar, the first run's choices, the open approvals with Allow and Deny, the pages of a long one,
//! Continue after the user took over, "start it anyway" for each queued job, the open panel, Back
//! and "Save a test", and a greyed heard line), a line that names what waits for the user and has
//! no room, the lease's countdown, what was heard, and the live thumbnail of a window a job works
//! in (a DWM thumbnail, which BUILD.md section 2.9 places in the strip). The rows that change most
//! often come last, so streaming words never move a button under the pointer. The strip sends what
//! a click hits with the click's `physical` flag. A click that was not physical can stop something,
//! as one that mutes does, but the core takes no approval, unmute, "start it anyway" or first-run
//! consent from it.

use std::time::Duration;

use eileen_contracts::bus::{HudOnlyReason, VoiceApproval};
use eileen_contracts::hud::{
    HeardLine, HudApproval, HudInput, HudJob, HudLease, HudState, HudWatch, MicState,
};
use eileen_contracts::ids::{CallId, JobId, TurnId, WallTime};
use eileen_contracts::jobs::{JobStatus, Tier};

use super::bypass::{self, Bypass};
use super::first_run::{self, FirstRun};
use super::overlay;
use super::pager::Pager;
use super::panel::{self as hud_panel, Panel};
use super::room::{Intro, Part, Waiting};
use super::words::{BODY, ON_PAGES, START_LINES, Shows, WHOLE_LINES, Words};
use super::{
    ASKING_OPACITY, BUTTON, Ctx, GAP, LINE, PAD, SMALL, SMALL_LINE, Stack, Standing, TEXT, WIDTH,
    bold, bold_centred, centred, offset, panel, portion, right, signed, span, text,
};
use crate::draw::{Icon, Item, Layer, Rect, Rgba};
use crate::pages::{Line, Paged, Turn};
use crate::text::Answers;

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
/// The width of "Start anyway" and "Ask me again".
pub(super) const START_WIDTH: u32 = 104;
/// A small button's corner radius.
const CONTROL_RADIUS: u32 = 6;
/// The stripe that shows an approval's tier.
const STRIPE: u32 = 3;
/// Allow and Deny under what a question asks, with the gap over them.
pub(super) const ANSWERS: u32 = GAP + CONTROL;
/// Continue's width.
const CONTINUE_WIDTH: u32 = 80;
/// The most lines the heard words take.
const HEARD_LINES: u32 = 2;
/// The most lines of heard words that a click runs.
const RUN_LINES: u32 = 4;
/// The live thumbnail's height: 16 by 9 across the strip's inner width.
const THUMBNAIL: u32 = (WIDTH - 2 * PAD) * 9 / 16;
/// The watch row: what the window is, then its thumbnail.
const WATCH: u32 = SMALL_LINE + GAP + THUMBNAIL;

/// One row of the strip.
#[derive(Debug)]
pub(super) enum Row<'a> {
    /// The mic button and the mic's state, with a ring while the conversation window is open.
    Mic(&'a HudState),
    /// The bar of the bypass mode.
    Bypass(Bypass),
    /// The first run's choices, its getting-ready bar or its reveal.
    FirstRun(FirstRun),
    /// An open approval.
    Approval(Asked<'a>),
    /// What waits and has no room, by name.
    More(String),
    /// A job holds the foreground, or the user took it back.
    Lease(Lease<'a>),
    /// A queued job, with "start it anyway".
    Queued(&'a HudJob),
    /// The open panel.
    Panel(Panel),
    /// Back, from the `Show` whose window is still in front, and "Save a test", for the request
    /// it saves.
    Actions { back: Option<CallId>, save: Option<TurnId> },
    /// What was heard.
    Heard(Heard),
    /// The window a job works in.
    Watch(&'a HudWatch),
}

/// An open approval, ready to draw.
#[derive(Debug)]
pub(super) struct Asked<'a> {
    /// The approval.
    approval: &'a HudApproval,
    /// What it would do, or the part of that on the page that shows.
    summary: Words,
    /// Which page that is, when it shows in pages.
    pager: Option<Pager>,
    /// The number of all that the engine answered about the summary.
    answers: u64,
    /// Why there is no "Allow", or `None` when the user sees all of the summary, or its last page.
    why_not: Option<&'static str>,
}

impl<'a> Asked<'a> {
    /// The approval with all of its summary, however long that is.
    fn new(approval: &'a HudApproval, ctx: Ctx<'_>) -> Self {
        let width = ctx.inner().saturating_sub(indent(ctx));
        let answers = Answers::of(ctx.text);
        let asks = Ctx { text: &answers, ..ctx };
        let summary = Words::agreed(&approval.summary, width, BODY.bold(), ON_PAGES, asks);
        let why_not = match summary.shows() {
            Shows::Whole => None,
            Shows::Cut => Some("Too long to show"),
            Shows::Hidden => Some("Hidden characters"),
            Shows::Blank => Some("Says nothing"),
        };
        Self { approval, summary, pager: None, answers: answers.number(), why_not }
    }

    /// The approval with the start of its summary, which can be all of a short one.
    fn start(self) -> Self {
        let cut = self.summary.lines() > START_LINES;
        let why_not = self.why_not.or_else(|| cut.then_some("Waits for its turn"));
        Self { summary: self.summary.start(START_LINES), why_not, ..self }
    }

    /// The approval with the page of its summary where the user reads, each `lines` long.
    fn page(self, lines: u32, ctx: Ctx<'_>) -> Self {
        let (text, answers) = (Paged::Question(self.approval.id), Some(self.answers));
        let starts = (0..self.summary.lines()).step_by(lines.max(1) as usize);
        let starts: Vec<_> = starts.map(|line| Line { block: 0, line }).collect();
        let read = ctx.pages.line(text, answers);
        let shows = starts.iter().rposition(|start| *start <= read).unwrap_or(0);
        let start = starts.get(shows).copied().unwrap_or_default();
        let mut summary = self.summary;
        summary.cut(start.line, starts.get(shows + 1).map(|next| next.line));
        let pager = Pager::new(text, &starts, shows, LINE.saturating_mul(lines), answers);
        let why_not = (!pager.is_last()).then_some("Read on to allow");
        Self { summary, pager: Some(pager), why_not, ..self }
    }

    /// Whether the user can read its summary to its end, if only from page to page.
    pub(super) const fn can_be_read(&self) -> bool {
        self.why_not.is_none()
    }

    /// Whether all of its summary may show at once, with "Allow" under it.
    pub(super) const fn can_show_whole(&self) -> bool {
        self.can_be_read() && self.summary.lines() <= WHOLE_LINES
    }

    /// Whether its start is all of it.
    pub(super) const fn is_short(&self) -> bool {
        self.summary.lines() <= START_LINES
    }

    /// The row's height in device-independent pixels: the summary or its page, then the buttons.
    pub(super) fn height(&self) -> u32 {
        let words = self.pager.as_ref().map_or_else(|| self.summary.height(), Pager::height);
        words.saturating_add(ANSWERS)
    }

    /// The height of the row with the start of the summary.
    pub(super) fn start_height(&self) -> u32 {
        LINE.saturating_mul(self.summary.lines().min(START_LINES)).saturating_add(ANSWERS)
    }
}

/// How far the words and buttons of a call are from the left edge of its row, which is where its
/// tier's stripe is.
pub(super) fn indent(ctx: Ctx<'_>) -> u32 {
    ctx.px(STRIPE).max(1).saturating_add(ctx.px(GAP))
}

/// What was heard, ready to draw.
#[derive(Debug)]
pub(super) struct Heard {
    /// The words, or the newest part of live words.
    words: Words,
    /// Whether the words were not for Eileen, which greys them.
    greyed: bool,
    /// The turn that runs the words as if they had been for Eileen, once they are final.
    turn: Option<TurnId>,
}

impl Heard {
    /// Live words keep their newest part, and final ones their start. All of a greyed line shows
    /// when it has room, because a click on it runs what it says.
    fn new(heard: &HeardLine, ctx: Ctx<'_>) -> Self {
        let (said, width) = (heard.text.get(), ctx.inner());
        let greyed = heard.addressed == Some(false);
        let turn = (greyed && heard.is_final).then_some(heard.turn);
        let words = if turn.is_some() {
            let words = Words::agreed(said, width, BODY, RUN_LINES, ctx);
            if words.shows() == Shows::Whole { words } else { words.start(HEARD_LINES) }
        } else if heard.is_final {
            Words::new(said, width, BODY, HEARD_LINES, ctx)
        } else {
            Words::newest(said, width, BODY, HEARD_LINES, ctx)
        };
        Self { words, greyed, turn }
    }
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
            Self::Bypass(bypass) => bypass.height(),
            Self::Heard(heard) => {
                let hint = if heard.turn.is_some() { SMALL_LINE } else { 0 };
                heard.words.height() + hint
            }
            Self::Lease(_) | Self::Queued(_) | Self::Actions { .. } => CONTROL,
            Self::Approval(asked) => asked.height(),
            Self::More(_) => SMALL_LINE,
            Self::Panel(panel) => panel.height(),
            Self::FirstRun(first_run) => first_run.height(),
            Self::Watch(_) => WATCH,
        }
    }

    /// Whether the user must be able to read the row, however faint they set the HUD: it waits for
    /// their answer, names what does, is a panel that they opened, or says that everything is
    /// allowed.
    pub(super) const fn must_be_read(&self) -> bool {
        matches!(
            self,
            Self::Bypass(_)
                | Self::FirstRun(_)
                | Self::Approval(_)
                | Self::More(_)
                | Self::Panel(_)
                | Self::Lease(Lease::TookOver { .. })
        )
    }
}

/// The rows that fit in `room` pixels: the mic always, and the bypass mode's bar while it is on,
/// then what waits for the user as [`room`](super::room) shares what is left (the first run's row,
/// the open approvals, a line that names what has no room, the lease and the open panel) with one
/// row per queued job before the panel, Back and "Save a test" when the indicators offer them, what
/// was heard (unless the user turned the transcript off), and the watched window. A queued job
/// waits for memory and not for the user, so it takes no room from the rest and is not named.
/// Controls come first, so they keep the room when it is short, and words that change as they
/// stream come after them. Back and "Save a test" come last of the controls, but for the greyed
/// line that a click runs: they come and go without a question asked, so they neither move an
/// answer nor take its room. An open panel takes the room it needs before the heard words and the
/// thumbnail, which show only in what it leaves. The caller leaves out of `room` what the overlay
/// must keep, which is the indicators. The two notices that it has room for as well give way only to
/// what the user can answer ([`Waiting::share`]).
pub(super) fn rows<'a>(state: &'a HudState, room: u32, ctx: Ctx<'_>) -> Vec<Row<'a>> {
    let mut rows = vec![Row::Mic(state)];
    if let Some(mode) = &state.indicators.bypass {
        rows.push(Row::Bypass(Bypass::new(mode, ctx.standing)));
    }
    let left = room.saturating_sub(height(&rows, ctx));
    let mut strip = Filling { rows, left };
    let asked = asked(&state.approvals, ctx);
    let first_run = state.first_run.as_ref().and_then(|view| FirstRun::new(view, ctx));
    let panel = state.panel.as_ref().map(|open| hud_panel::build(open, state, ctx));
    let waiting = Waiting {
        asked: &asked,
        more: state.approvals.len() - asked.len(),
        job: state.lease.is_some(),
        intro: first_run.as_ref().map(FirstRun::height),
        panel: panel.as_ref().map(|panel| panel.heights),
    };
    let notices = overlay::notices_room(state, ctx);
    let shown = waiting.share(strip.left, notices, ctx);
    let line = waiting.line(&shown);
    if let Some(first_run) = first_run.filter(|_| shown.intro == Intro::Row) {
        strip.push(Row::FirstRun(first_run), 0, ctx);
    }
    for (asked, part) in asked.into_iter().zip(&shown.questions) {
        let row = match part {
            Part::Nothing => continue,
            Part::Start => asked.start(),
            Part::Pages(lines) => asked.page(*lines, ctx),
            Part::Whole => asked,
        };
        strip.push(Row::Approval(row), 0, ctx);
    }
    if let Some(line) = line {
        strip.push(Row::More(line), 0, ctx);
    }
    if let Some(lease) = state.lease.as_ref().filter(|_| shown.job) {
        let name = |id: &JobId| {
            state.jobs.iter().find(|job| job.id == *id).map_or("A job", |job| job.name.as_str())
        };
        let lease = match lease {
            HudLease::Active { job, seconds_left } => {
                Lease::Active { job: name(job), seconds: *seconds_left }
            }
            HudLease::TookOver { job } => Lease::TookOver { job: name(job) },
        };
        strip.push(Row::Lease(lease), 0, ctx);
    }
    let kept = if shown.panel > 0 { tall(shown.panel, ctx) } else { 0 };
    for job in state.jobs.iter().filter(|job| job.status == JobStatus::Queued) {
        strip.push(Row::Queued(job), kept.saturating_add(notices), ctx);
    }
    if let Some(panel) = panel.filter(|_| shown.panel > 0) {
        let room = ctx.dips(strip.left.saturating_sub(notices).saturating_sub(ctx.px(GAP)));
        strip.push(Row::Panel(panel.fit(room.max(shown.panel), ctx)), 0, ctx);
    }
    let (back, save) = (state.indicators.go_back, state.indicators.save_test);
    if back.is_some() || save.is_some() {
        strip.push(Row::Actions { back, save }, notices, ctx);
    }
    if let Some(heard) = state.heard.as_ref().filter(|_| state.layout.show_transcript) {
        strip.push(Row::Heard(Heard::new(heard, ctx)), notices, ctx);
    }
    if let Some(watch) = &state.watch {
        strip.push(Row::Watch(watch), notices, ctx);
    }
    strip.rows
}

/// The approvals that may show: the first ones, but one that can be allowed before the last of
/// those that nobody can, because of what they hide.
fn asked<'a>(open: &'a [HudApproval], ctx: Ctx<'_>) -> Vec<Asked<'a>> {
    let mut open = open.iter().map(|approval| Asked::new(approval, ctx));
    let mut asked: Vec<_> = open.by_ref().take(MAX_APPROVALS).collect();
    if !asked.iter().any(Asked::can_be_read)
        && let Some(other) = open.find(Asked::can_be_read)
    {
        asked.truncate(MAX_APPROVALS - 1);
        asked.push(other);
    }
    asked
}

/// The strip's rows so far, and the pixels left for more of them.
struct Filling<'a> {
    rows: Vec<Row<'a>>,
    left: u32,
}

impl<'a> Filling<'a> {
    /// Adds `row` when that leaves `kept` pixels for the rows after it.
    fn push(&mut self, row: Row<'a>, kept: u32, ctx: Ctx<'_>) {
        let left = self.left.checked_sub(tall(row.height(), ctx));
        if let Some(left) = left.filter(|left| *left >= kept) {
            self.left = left;
            self.rows.push(row);
        }
    }
}

/// The pixels that a row of `dips` device-independent pixels takes, with the gap before it.
pub(super) fn tall(dips: u32, ctx: Ctx<'_>) -> u32 {
    ctx.px(GAP).saturating_add(ctx.px(dips))
}

/// Whether one of the rows is the settings panel with the HUD's sizes on it.
pub(super) fn offers_sizes(rows: &[Row<'_>]) -> bool {
    rows.iter().any(|row| matches!(row, Row::Panel(panel) if panel.offers_sizes()))
}

/// The strip's height for these rows, padding and gaps included.
pub(super) fn height(rows: &[Row<'_>], ctx: Ctx<'_>) -> u32 {
    let gaps = ctx.px(GAP).saturating_mul(u32::try_from(rows.len().saturating_sub(1)).unwrap_or(0));
    rows.iter()
        .map(|row| ctx.px(row.height()))
        .fold(ctx.px(PAD).saturating_mul(2).saturating_add(gaps), u32::saturating_add)
}

/// Draws the strip's background and its rows, the first against the corner's edge.
pub(super) fn draw(layer: &mut Layer, rows: &[Row<'_>], up: bool, ctx: Ctx<'_>) {
    let (strip, items) = (layer.bounds, &mut layer.items);
    let faint = layer.opacity_pct < ASKING_OPACITY;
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
            Row::Bypass(bypass) => bypass::draw(items, bypass, rect, ctx),
            Row::FirstRun(first_run) => first_run::draw(items, first_run, rect, ctx),
            Row::Heard(heard) => self::heard(items, heard, faint, rect, ctx),
            Row::Lease(lease) => self::lease(items, lease, rect, ctx),
            Row::Approval(asked) => approval(items, asked, rect, ctx),
            Row::More(line) => {
                items.push(text(rect, line.clone(), ctx.px(SMALL), ctx.theme.dim));
            }
            Row::Queued(job) => queued(items, job, rect, ctx),
            Row::Panel(panel) => hud_panel::draw(items, panel, rect, ctx),
            Row::Actions { back, save } => actions(items, *back, *save, rect, ctx),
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

/// Back on the left half of the row and "Save a test" on the right, each only when offered, so
/// neither moves when the other comes or goes.
fn actions(
    items: &mut Vec<Item>,
    back: Option<CallId>,
    save: Option<TurnId>,
    row: Rect,
    ctx: Ctx<'_>,
) {
    let colours = (ctx.theme.track, ctx.theme.text);
    let half = row.w.saturating_sub(ctx.px(GAP)) / 2;
    if let Some(show) = back {
        button(items, Rect { w: half, ..row }, "Back", colours, HudInput::Back { show }, ctx);
    }
    if let Some(turn) = save {
        let x = offset(row.x, half + ctx.px(GAP));
        let at = Rect { x, w: span(x, right(&row)), ..row };
        button(items, at, "Save a test", colours, HudInput::SaveScenario { turn }, ctx);
    }
}

/// What was heard. Words that were not for Eileen are greyed, and a hint says how to run them as
/// if they had been: a click anywhere on the row when the user sees all of them and the strip is
/// not `faint`, or else a phrase. The hint speaks as Eileen, like the rest of the HUD, because the
/// assistant's name is a setting the state does not carry.
fn heard(items: &mut Vec<Item>, heard: &Heard, faint: bool, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let hint_h = if heard.turn.is_some() { ctx.px(SMALL_LINE).min(row.h) } else { 0 };
    let words = Rect { h: row.h - hint_h, ..row };
    items.push(heard.words.draw(words, if heard.greyed { theme.dim } else { theme.text }));
    let Some(turn) = heard.turn else { return };
    let clicks = !faint && heard.words.shows() == Shows::Whole;
    let line =
        if clicks { "Not for me? Click if it was" } else { "Not for me? Say \"that was for you\"" };
    let hint = Rect { y: offset(row.y, words.h), h: hint_h, ..row };
    items.push(text(hint, line.to_owned(), ctx.px(SMALL), theme.text));
    if clicks {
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
            items.push(text(second, hint, ctx.px(SMALL), theme.dim));
        }
        Lease::TookOver { job } => {
            let w = ctx.px(CONTINUE_WIDTH).min(row.w);
            let resume = Rect { x: right(&row).saturating_sub(signed(w)), w, ..row };
            let label_w = span(row.x, resume.x.saturating_sub(signed(ctx.px(GAP))));
            let head = "You took over, I stopped".to_owned();
            items.push(bold(Rect { w: label_w, ..first }, head, ctx.px(SMALL), theme.text));
            let paused = format!("{job} is paused");
            items.push(text(Rect { w: label_w, ..second }, paused, ctx.px(SMALL), theme.dim));
            let colours = (theme.accent, theme.on_accent);
            button(items, resume, "Continue", colours, HudInput::ContinueDesktopJobs, ctx);
        }
    }
}

/// The window a job works in: what it is, and its live thumbnail below.
fn watch(items: &mut Vec<Item>, watch: &HudWatch, row: Rect, ctx: Ctx<'_>) {
    let line = ctx.px(SMALL_LINE).min(row.h);
    let label = format!("Watching {}", watch.label);
    items.push(text(Rect { h: line, ..row }, label, ctx.px(SMALL), ctx.theme.dim));
    let y = offset(row.y, (line + ctx.px(GAP)).min(row.h));
    let thumbnail = Rect { y, h: span(y, offset(row.y, row.h)), ..row };
    items.push(Item::Thumbnail { rect: thumbnail, hwnd: watch.hwnd });
}

/// An approval: its tier's stripe, its summary, Allow and Deny, how it can be answered by voice
/// and when it declines by default. A summary in pages has Allow on the last one. Where the user
/// has not seen all of it there is no Allow, and the row says why. The place beside Deny then stays
/// empty, so a click meant for Allow never denies.
fn approval(items: &mut Vec<Item>, asked: &Asked<'_>, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let Asked { approval, summary, pager, why_not, .. } = asked;
    stripe(items, approval.tier, row, ctx);
    let gap = ctx.px(GAP);
    let x = offset(row.x, indent(ctx));
    // The buttons sit on the row's bottom edge and the summary takes what is left above them,
    // so separately rounded parts never pass the row.
    let (w, h) = (ctx.px(CONTROL_WIDTH), ctx.px(CONTROL).min(row.h));
    let y = offset(row.y, row.h - h);
    let above_h = span(row.y, y.saturating_sub(signed(gap)));
    let above = Rect { x, y: row.y, w: span(x, right(&row)), h: above_h };
    let allow = Rect { x, y, w, h };
    let deny = Rect { x: offset(right(&allow), gap), y, w, h };
    if why_not.is_none() {
        let colours = (theme.accent, theme.on_accent);
        button(items, allow, "Allow", colours, HudInput::Approve(approval.id), ctx);
    }
    button(items, deny, "Deny", (theme.track, theme.text), HudInput::Deny(approval.id), ctx);
    let words = pager.as_ref().map_or(above, |pager| pager.draw(items, above, ctx));
    // The last page can have fewer lines than there is room for.
    let words = Rect { h: words.h.min(ctx.px(summary.height())), ..words };
    items.push(summary.draw(words, theme.text));

    let hint_x = offset(right(&deny), gap);
    let hint_w = span(hint_x, right(&row));
    let line = ctx.px(SMALL_LINE).min(h);
    let first = Rect { x: hint_x, y, w: hint_w, h: line };
    let second_y = offset(y, line);
    let second = Rect { x: hint_x, y: second_y, w: hint_w, h: span(second_y, offset(y, h)) };
    let (hint, colour) = match why_not {
        Some(why) => ((*why).to_owned(), theme.warn),
        None => (voice_hint(approval), theme.dim),
    };
    items.push(text(first, hint, ctx.px(SMALL), colour));
    items.push(text(second, declines(approval.deadline, ctx.now), ctx.px(SMALL), theme.dim));
}

/// The stripe at the left edge of `row` that shows a call's tier.
pub(super) fn stripe(items: &mut Vec<Item>, tier: Tier, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let colour = match tier {
        Tier::Observe => theme.dim,
        Tier::Reversible => theme.accent,
        Tier::Consequential => theme.warn,
        Tier::Blocked => theme.alert,
    };
    let w = ctx.px(STRIPE).max(1);
    items.push(Item::Fill { rect: Rect { w, ..row }, radius: w / 2, colour });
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

/// How long [`declines`] stays as it is.
pub(super) fn declines_for(deadline: WallTime, now: WallTime) -> Option<Duration> {
    let micros = deadline.0.saturating_sub(now.0);
    if micros <= 0 {
        return None;
    }
    let seconds = micros.saturating_add(999_999) / 1_000_000;
    let next = if seconds < 100 { seconds - 1 } else { ((seconds + 59) / 60 * 60 - 60).max(99) };
    let left = micros.saturating_sub(next.saturating_mul(1_000_000));
    u64::try_from(left).ok().map(Duration::from_micros)
}

/// A queued job's row: its name, and "Start anyway", which admits it without waiting for
/// available memory or a quiet paging rate, though never past the commit headroom floor.
fn queued(items: &mut Vec<Item>, job: &HudJob, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let w = ctx.px(START_WIDTH).min(row.w);
    let start = Rect { x: right(&row).saturating_sub(signed(w)), w, ..row };
    let label = Rect { w: span(row.x, start.x.saturating_sub(signed(ctx.px(GAP)))), ..row };
    let line = format!("{} is waiting", job.name);
    items.push(text(label, line, ctx.px(SMALL), theme.text));
    button(
        items,
        start,
        "Start anyway",
        (theme.track, theme.text),
        HudInput::StartAnyway(job.id),
        ctx,
    );
}

/// A small button: its plate, its centred label and its hit area.
pub(super) fn button(
    items: &mut Vec<Item>,
    rect: Rect,
    label: &str,
    (fill, ink): (Rgba, Rgba),
    input: HudInput,
    ctx: Ctx<'_>,
) {
    plate(items, rect, fill, ctx);
    items.push(bold_centred(rect, label.to_owned(), ctx.px(SMALL), ink));
    items.push(Item::Hit { rect, input });
}

/// A small button that turns the page of a long text.
pub(super) fn turns(items: &mut Vec<Item>, rect: Rect, label: &str, turn: Turn, ctx: Ctx<'_>) {
    plate(items, rect, ctx.theme.track, ctx);
    items.push(bold_centred(rect, label.to_owned(), ctx.px(SMALL), ctx.theme.text));
    items.push(Item::Turn { rect, turn });
}

/// What a small button is drawn on: its fill, and a border in high contrast.
pub(super) fn plate(items: &mut Vec<Item>, rect: Rect, fill: Rgba, ctx: Ctx<'_>) {
    let radius = ctx.px(CONTROL_RADIUS);
    items.push(Item::Fill { rect, radius, colour: fill });
    if let Some(colour) = ctx.theme.border {
        items.push(Item::Stroke { rect, radius, width: ctx.line_width(), colour });
    }
}
