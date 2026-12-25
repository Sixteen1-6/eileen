//! The HUD process's logic, without windows or pipes (BUILD.md section 2.9): it reads the core's
//! state lines, keeps the frame to draw, and turns a click on the strip into an input line with
//! the click's `physical` flag. [`crate::process`] gives it the screen, the clocks and each click,
//! draws the frames that [`Session::draw`] hands it, and moves lines between it and the pipes.
//!
//! **What shows is the core's.** The frame comes only from the last state the core sent, so a
//! restarted HUD draws nothing until the core sends its state again, then the same frame as before
//! (WP8 acceptance 1). A line the HUD cannot read leaves it on the last state it accepted, and the
//! mic's row then says that the display is out of date. Before its first state the HUD has nowhere
//! to say that, so only the log does.
//!
//! **A click answers what the user saw.** The strip's rows move as questions come and go: the
//! second click of a double click on Allow would land on the next question's Allow. So a click that
//! allows, answers, starts, changes or closes something counts only on a control that has settled:
//!
//! - It has been on screen in the same place, with the same meaning, for the system's double-click
//!   time, or [`MIN_SETTLE`] when that is longer, and no other click came within that time. The time
//!   starts when the frame was drawn, not when it was laid out, and a click is judged by when the
//!   button went down, not by when the HUD got to it. After a drawing that failed, nobody knows
//!   what is on screen, and every control starts again with the next one.
//! - Close alone keeps its time when it moves, because a reply that streams in moves it with every
//!   line, but not onto a place where the last frame had another control.
//! - Nothing the core has said since then changes what the click would do, whether or not that has
//!   been drawn. After a line the HUD could not read, only an input that names all it acts on still
//!   counts, as Allow names its question. While the HUD is behind with the core's lines, it cannot
//!   know, and none counts.
//!
//! **In doubt, the mic is muted.** A click lets the mic listen again only on a "Muted" that has
//! settled and has shown for [`UNMUTE_SETTLE`]. It names that mute, so one that came since then
//! stands, and is new here, though the strip says "Muted" all along. Any other click on the mic
//! mutes, as at the tray (`eileen_platform::shell_component`): it may have been made for a mic that
//! was on. What only stops or takes something back (muting, pausing the desktop jobs, emptying the
//! consent box) works at once, and sent twice it changes nothing more.
//!
//! A click that counts is sent whether it was physical or not, with its flag, and the core ignores
//! the inputs that need a physical one (section 3.3.6). One that no device made never holds back
//! the user's own.

use std::mem::{discriminant, take};
use std::time::Duration;

use eileen_contracts::hud::{HeardLine, HudInput, HudPanel, HudState, MicState};
use eileen_contracts::ids::{ApprovalId, TurnId, WallTime};
use eileen_contracts::jobs::Tier;

use crate::draw::{Frame, Rect};
use crate::layout::{Screen, Standing, changes_in, layout};
use crate::protocol::{LineError, decode_state, encode_input};
use crate::text::TextMeasure;

/// The least time a control shows before a click on it can allow, answer or start something.
pub const MIN_SETTLE: Duration = Duration::from_millis(500);

/// The least time the strip says "Muted" before a click lets the mic listen again: until then the
/// user may still be answering a mic that was on. The tray and the mute key wait as long.
pub const UNMUTE_SETTLE: Duration = Duration::from_secs(1);

/// The HUD process's state between events. What it is told happened "at" a time is on one clock,
/// the time since the process started, which never goes back; the wall clock is only for the
/// countdowns to a deadline. `T` is the engine that draws the frames' texts.
#[derive(Debug, Clone, PartialEq)]
pub struct Session<T> {
    /// The monitor the HUD is on.
    screen: Screen,
    /// Asked how much room each text takes.
    text: T,
    /// How long a control must have shown, and how far apart clicks must be.
    settle: Duration,
    /// The last state the core sent that the HUD could read.
    state: Option<HudState>,
    /// Whether that is also the last thing the core sent.
    standing: Standing,
    /// The frame to show for it.
    frame: Option<Frame>,
    /// The time that frame was laid out for.
    laid_out: WallTime,
    /// Whether that frame is on screen.
    on_screen: bool,
    /// Whether the windows are hidden.
    hidden: bool,
    /// The strip's controls in the frame that was drawn last, in drawing order.
    controls: Vec<Control>,
    /// When it was drawn.
    drawn_at: Duration,
    /// When the last click on a control was made, whether or not it counted.
    clicked: Option<Duration>,
    /// When the last physical one was.
    clicked_by_hand: Option<Duration>,
}

/// A place to click on the strip, as it was drawn.
#[derive(Debug, Clone, PartialEq)]
struct Control {
    /// Where.
    rect: Rect,
    /// What a click sends.
    input: HudInput,
    /// Since when it has shown in this place with this meaning.
    since: Duration,
    /// Whether a click still does what the user read there, by all the core has said since, and the
    /// HUD has read all of that and shown each frame since.
    still: bool,
}

/// What a click on the strip did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Click {
    /// Send this line to the core: the input the click asks for, with its `physical` flag.
    Send(Vec<u8>),
    /// Nothing: no control shows there.
    Nothing,
    /// Nothing: the control has not settled.
    Held,
    /// The input would not fit in one line, so nothing was sent.
    Refused(LineError),
}

impl<T: TextMeasure> Session<T> {
    /// A HUD on `screen` with nothing to draw until the core sends a state. `double_click` is the
    /// system's double-click time (`GetDoubleClickTime` on Windows), which people who click more
    /// slowly set higher. `text` is the engine that draws the frames.
    #[must_use]
    pub fn new(screen: Screen, double_click: Duration, text: T) -> Self {
        Self {
            screen,
            text,
            settle: double_click.max(MIN_SETTLE),
            state: None,
            standing: Standing::Latest,
            frame: None,
            laid_out: WallTime(0),
            on_screen: false,
            hidden: false,
            controls: Vec::new(),
            drawn_at: Duration::ZERO,
            clicked: None,
            clicked_by_hand: None,
        }
    }

    /// Takes one state line from the core, and lays it out at `now`.
    ///
    /// # Errors
    ///
    /// The [`LineError`] the line broke. The session keeps the last state it accepted, and its
    /// frame says that it is out of date.
    pub fn state_line(&mut self, line: &[u8], now: WallTime) -> Result<(), LineError> {
        let read = decode_state(line);
        if let Some(last) = &self.state {
            let next = read.as_ref().ok();
            for control in &mut self.controls {
                if control.still && !means_the_same(&control.input, last, next) {
                    control.still = false;
                    // It settles anew once it is drawn again, even when the frame looks the same.
                    self.on_screen = false;
                }
            }
        }
        let accepted = match read {
            Ok(state) => {
                (self.state, self.standing) = (Some(state), Standing::Latest);
                Ok(())
            }
            Err(error) => {
                self.standing = Standing::OutOfDate;
                Err(error)
            }
        };
        self.tick(now);
        accepted
    }

    /// Moves the HUD to another monitor, or keeps it on one whose size, DPI or place changed. The
    /// frame is drawn again even when it stays the same, because the system may have moved the
    /// windows with the monitor.
    pub fn move_to(&mut self, screen: Screen, now: WallTime) {
        (self.screen, self.on_screen) = (screen, false);
        self.tick(now);
    }

    /// Lays the state out again at `now`, for the countdowns.
    pub fn tick(&mut self, now: WallTime) {
        let Some(state) = &self.state else { return };
        let frame = layout(state, self.standing, &self.screen, now, &self.text);
        self.on_screen &= self.frame.as_ref() == Some(&frame);
        (self.frame, self.laid_out) = (Some(frame), now);
    }

    /// How long after `now` the frame stays as it is while the core says nothing, or `None` when it
    /// does until the core speaks. Hidden windows need no new one.
    pub fn changes_in(&self, now: WallTime) -> Option<Duration> {
        let shown = self.state.as_ref().filter(|_| !self.hidden)?;
        // A step of a countdown may have passed since the frame was laid out, while it was drawn.
        let past = u64::try_from(now.0.saturating_sub(self.laid_out.0)).unwrap_or(0);
        let stays = changes_in(shown, self.laid_out)?;
        Some(stays.saturating_sub(Duration::from_micros(past)))
    }

    /// The HUD does not know everything the core has said by now, or what is on the screen. So
    /// nothing that shows there is sure to mean what it did, and every control settles anew once it
    /// is drawn again.
    pub fn unsettle(&mut self) {
        self.controls.iter_mut().for_each(|control| control.still = false);
        self.on_screen = false;
    }

    /// The windows are hidden, as for a full-screen app, or show again. A control that comes back
    /// under the pointer settles like a new one.
    pub fn hide(&mut self, hidden: bool) {
        if hidden != self.hidden {
            (self.hidden, self.on_screen) = (hidden, false);
            self.controls.clear();
        }
    }

    /// Puts the frame on screen with `draw`, which answers when the user could see it. It is not
    /// called when that frame is on screen already, while the windows are hidden, or before the
    /// first state. Until it is, a click is judged by the frame that was drawn before.
    ///
    /// # Errors
    ///
    /// What `draw` answered. The next call offers the frame again.
    pub fn draw<E>(&mut self, draw: impl FnOnce(&Frame) -> Result<Duration, E>) -> Result<(), E> {
        let (Some(state), Some(frame)) = (&self.state, &self.frame) else { return Ok(()) };
        if self.on_screen || self.hidden {
            return Ok(());
        }
        let up = match draw(frame) {
            Ok(up) => up.max(self.drawn_at),
            Err(error) => {
                self.unsettle();
                return Err(error);
            }
        };
        let known = (self.standing == Standing::Latest).then_some(state);
        let last = take(&mut self.controls);
        let control = |(rect, input): (&Rect, &HudInput)| {
            let clear = |old: &Control| old.input == *input || !overlap(&old.rect, rect);
            let moves = *input == HudInput::DismissPanel && last.iter().all(clear);
            let stayed =
                |old: &&Control| old.still && old.input == *input && (old.rect == *rect || moves);
            let since = last.iter().find(stayed).map_or(up, |old| old.since);
            let still = means_the_same(input, state, known);
            Control { rect: *rect, input: input.clone(), since, still }
        };
        self.controls = frame.strip.hits().map(control).collect();
        (self.on_screen, self.drawn_at) = (true, up);
        Ok(())
    }

    /// A click at `(x, y)` in physical pixels of the virtual screen, on the strip. `physical`
    /// says whether it passed the check of BUILD.md section 2.9. `at` is when the button went
    /// down, by the event's own time.
    pub fn click(&mut self, x: i32, y: i32, physical: bool, at: Duration) -> Click {
        let hit = self.controls.iter_mut().rev().find(|control| holds(&control.rect, x, y));
        let Some(control) = hit else { return Click::Nothing };
        let before = if physical { self.clicked_by_hand } else { self.clicked };
        self.clicked = self.clicked.max(Some(at));
        if physical {
            self.clicked_by_hand = self.clicked_by_hand.max(Some(at));
        }

        let past = |then: Duration, wait: Duration| at >= then.saturating_add(wait);
        let settled = settles_in(&control.input, self.settle).is_none_or(|wait| {
            let alone = before.is_none_or(|before| past(before, self.settle));
            control.still && past(control.since, wait) && alone
        });
        let input = if settled {
            &control.input
        } else if matches!(control.input, HudInput::Unmute { .. }) {
            &HudInput::Mute
        } else {
            return Click::Held;
        };
        match encode_input(input, physical) {
            Ok(line) => Click::Send(line),
            Err(error) => Click::Refused(error),
        }
    }
}

/// How long a control that sends `input` must have shown before a click on it counts, where
/// `settle` is the wait of most, or `None` for one that works at once.
fn settles_in(input: &HudInput, settle: Duration) -> Option<Duration> {
    match input {
        HudInput::Mute
        | HudInput::PauseDesktopJobs
        | HudInput::ConsentOwnVoice { ticked: false } => None,
        HudInput::Unmute { .. } => Some(settle.max(UNMUTE_SETTLE)),
        HudInput::Approve(_)
        | HudInput::Deny(_)
        | HudInput::CancelJob(_)
        | HudInput::ContinueDesktopJobs
        | HudInput::SaveScenario { .. }
        | HudInput::DismissPanel
        | HudInput::ApproveSkillLine { .. }
        | HudInput::ApproveDraft { .. }
        | HudInput::Answer { .. }
        | HudInput::AcceptRoute { .. }
        | HudInput::RunHeardLine { .. }
        | HudInput::SetSetting { .. }
        | HudInput::ConsentOwnVoice { ticked: true }
        | HudInput::FirstRun { .. }
        | HudInput::StartAnyway(_)
        | HudInput::Fix { .. }
        | HudInput::Back { .. }
        | HudInput::DropFile { .. } => Some(settle),
    }
}

/// Whether `input` still does what it did in the `last` state, now that the core has sent `now`, or
/// a line the HUD could not read (`None`). Most inputs name all they act on, and the core gives an
/// id to nothing else; what the user read of it is compared where the state has it. The others act
/// on what is open. An answer to a panel names its id and a line or a place in it, not what that
/// says, so it holds only while the panel stays exactly as it was.
fn means_the_same(input: &HudInput, last: &HudState, now: Option<&HudState>) -> bool {
    match input {
        HudInput::Approve(id) | HudInput::Deny(id) => {
            now.is_none_or(|now| question(last, *id) == question(now, *id))
        }
        HudInput::RunHeardLine { turn } => {
            now.is_none_or(|now| heard(last, *turn) == heard(now, *turn))
        }
        HudInput::Unmute { epoch } => {
            now.is_some_and(|now| now.mic == MicState::Muted && now.mute.epoch == *epoch)
        }
        HudInput::ContinueDesktopJobs => now.is_some_and(|now| last.lease == now.lease),
        HudInput::DismissPanel => {
            now.is_some_and(|now| same_panel(last.panel.as_ref(), now.panel.as_ref()))
        }
        HudInput::ApproveSkillLine { .. }
        | HudInput::ApproveDraft { .. }
        | HudInput::Answer { .. }
        | HudInput::AcceptRoute { .. }
        | HudInput::Fix { .. } => now.is_some_and(|now| last.panel == now.panel),
        HudInput::Mute
        | HudInput::CancelJob(_)
        | HudInput::PauseDesktopJobs
        | HudInput::SaveScenario { .. }
        | HudInput::SetSetting { .. }
        | HudInput::ConsentOwnVoice { .. }
        | HudInput::FirstRun { .. }
        | HudInput::StartAnyway(_)
        | HudInput::Back { .. }
        | HudInput::DropFile { .. } => true,
    }
}

/// What the question asks, while it is open.
fn question(state: &HudState, id: ApprovalId) -> Option<(&str, Tier)> {
    let open = state.approvals.iter().find(|open| open.id == id)?;
    Some((&open.summary, open.tier))
}

/// What was heard as `turn`, while the strip has it.
fn heard(state: &HudState, turn: TurnId) -> Option<&HeardLine> {
    state.heard.as_ref().filter(|heard| heard.turn == turn)
}

/// Whether the open panel is still the one that was open, however its content changed: one of the
/// same kind, about the same thing where the panel names it. A reply that streams in is the same
/// panel while its text only grows.
fn same_panel(last: Option<&HudPanel>, now: Option<&HudPanel>) -> bool {
    let (Some(last), Some(now)) = (last, now) else { return false };
    match (last, now) {
        (HudPanel::Markdown(last), HudPanel::Markdown(now)) => now.get().starts_with(last.get()),
        (HudPanel::Error { id: last, .. }, HudPanel::Error { id: now, .. })
        | (HudPanel::Confirm { id: last, .. }, HudPanel::Confirm { id: now, .. })
        | (HudPanel::ContactSheet { id: last, .. }, HudPanel::ContactSheet { id: now, .. })
        | (HudPanel::VoicePicker { id: last, .. }, HudPanel::VoicePicker { id: now, .. })
        | (HudPanel::SessionQuestion { id: last, .. }, HudPanel::SessionQuestion { id: now, .. }) => {
            last == now
        }
        (HudPanel::Diff { job: last, .. }, HudPanel::Diff { job: now, .. }) => last == now,
        (HudPanel::Settings(last), HudPanel::Settings(now)) => last.proposal == now.proposal,
        (HudPanel::RouteProposal(last), HudPanel::RouteProposal(now)) => {
            last.proposal == now.proposal
        }
        (HudPanel::DraftReview { skill: last, .. }, HudPanel::DraftReview { skill: now, .. }) => {
            last == now
        }
        _ => discriminant(last) == discriminant(now),
    }
}

/// Whether the point lies in the rectangle, its left and top edges included.
const fn holds(rect: &Rect, x: i32, y: i32) -> bool {
    let (right, bottom) = far_edges(rect);
    x >= rect.x && x < right && y >= rect.y && y < bottom
}

/// Whether a point lies in both rectangles.
const fn overlap(a: &Rect, b: &Rect) -> bool {
    let ((a_right, a_bottom), (b_right, b_bottom)) = (far_edges(a), far_edges(b));
    a.x < b_right && b.x < a_right && a.y < b_bottom && b.y < a_bottom
}

/// A rectangle's right and bottom edges, saturating.
const fn far_edges(rect: &Rect) -> (i32, i32) {
    (rect.x.saturating_add_unsigned(rect.w), rect.y.saturating_add_unsigned(rect.h))
}

#[cfg(test)]
pub(crate) mod tests;
