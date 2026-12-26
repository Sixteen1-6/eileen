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
//!   time, or [`MIN_SETTLE`] when that is longer, and no other click came within that time. The
//!   time starts when the frame was drawn, not when it was laid out, and a click is judged by when
//!   the button went down, not by when the HUD got to it. After a drawing that failed, nobody knows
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
//! consent box, ending the bypass mode) works at once, and sent twice it changes nothing more. When
//! the HUD hears of such a click only once the control has moved or gone, as of one that is made
//! just as slides start, the click counts by where the control was then.
//!
//! **A long text shows in pages, and which one shows is the HUD's own** ([`crate::pages`]). It
//! turns at a click, sends nothing, and starts over when another panel opens, or when a question or
//! a panel that a click can agree to says anything else. "Back" works at once. "Next" waits until
//! its page has shown for as long as a control has to settle, however quick the clicks are, so a
//! double click turns one page, and where a click can agree to what the pages say, only the user's
//! own turns it. "Next page" and "previous page" turn the first text on the strip that turns that
//! way, as the user's own click would, once for each time that they were said. It must have been
//! the first when the user began to say them, and its page must have shown for that long then, so
//! words for one text never turn another. So whoever answers with the approve hotkey needs no mouse
//! to read to the end either. The core takes these words for the HUD only while a page there turns,
//! so the session says when that changes ([`Session::pages_line`]).
//!
//! **The bypass mode is always seen** (BUILD.md section 2.20). While the HUD hides, as for a film,
//! or cannot draw all that it has to show, the mode's bar stays, or comes when the mode begins, and
//! its button works throughout.
//!
//! A click that counts is sent whether it was physical or not, with its flag, and the core ignores
//! the inputs that need a physical one (section 3.3.6). One that no device made never holds back
//! the user's own.

use std::collections::VecDeque;
use std::mem::{discriminant, take};
use std::time::Duration;

use eileen_contracts::hud::{
    HeardLine, HudInput, HudPanel, HudState, HudStateLine, HudTurned, MicState,
};
use eileen_contracts::ids::{ApprovalId, TurnId, WallTime};
use eileen_contracts::jobs::Tier;

use crate::draw::{Frame, Rect};
use crate::layout::{Screen, Standing, asks, changes_in, layout, while_hidden};
use crate::pages::{Paged, Pages, Turn};
use crate::protocol::{LineError, decode_state_line, encode_input};
use crate::text::TextMeasure;

/// The least time a control shows before a click on it can allow, answer or start something.
pub const MIN_SETTLE: Duration = Duration::from_millis(500);

/// The least time the strip says "Muted" before a click lets the mic listen again: until then the
/// user may still be answering a mic that was on. The tray and the mute key wait as long.
pub const UNMUTE_SETTLE: Duration = Duration::from_secs(1);

/// The most places from which a control that works at once has gone that are kept for a late click.
const GONE: usize = 8;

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
    /// The frame to show for it, if there is anything to show.
    frame: Option<Frame>,
    /// The time that frame was laid out for.
    laid_out: WallTime,
    /// Whether that frame is on screen.
    on_screen: bool,
    /// Whether the HUD hides, all but the bypass mode's bar.
    hidden: bool,
    /// Which page shows of a long text.
    pages: Pages,
    /// The strip's controls in the frame that was drawn last, in drawing order.
    controls: Vec<Control>,
    /// Where the controls that work at once were in the frames before, the last [`GONE`] of them.
    gone: VecDeque<Gone>,
    /// When it was drawn.
    drawn_at: Duration,
    /// When the last click on a control was made, whether or not it counted.
    clicked: Option<Duration>,
    /// When the last physical one was.
    clicked_by_hand: Option<Duration>,
    /// Since when "previous page" has been about the text that it is about now, and "next page"
    /// about the page.
    about: [Duration; 2],
    /// The last words for the pages that the core handed on, which may have turned none.
    turned: Option<TurnId>,
    /// Whether the core has heard that a page turns back, and that one turns on.
    told: [bool; 2],
}

/// A place to click on the strip, as it was drawn.
#[derive(Debug, Clone, PartialEq)]
struct Control {
    /// Where.
    rect: Rect,
    /// What a click does.
    does: Does,
    /// Since when it has shown in this place with this meaning.
    since: Duration,
    /// Whether a click still does what the user read there, by all the core has said since, and the
    /// HUD has read all of that and shown each frame since.
    still: bool,
}

/// A control that is no longer in this place. The user may have clicked it while it was.
#[derive(Debug, Clone, PartialEq)]
struct Gone {
    control: Control,
    /// When the frame without it showed.
    until: Duration,
}

/// What a click on a control does.
#[derive(Debug, Clone, PartialEq)]
enum Does {
    /// It sends this.
    Send(HudInput),
    /// It turns the page of a long text.
    Turn(Turn),
}

/// What a click on the strip did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Click {
    /// Send this line to the core: the input the click asks for, with its `physical` flag.
    Send(Vec<u8>),
    /// It turned the page of a long text, which [`Session::draw`] now has.
    Turned,
    /// Nothing: no control shows there.
    Nothing,
    /// Nothing: the control has not settled, or takes only a physical click.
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
            pages: Pages::default(),
            controls: Vec::new(),
            gone: VecDeque::new(),
            drawn_at: Duration::ZERO,
            clicked: None,
            clicked_by_hand: None,
            about: [Duration::ZERO; 2],
            turned: None,
            told: [false; 2],
        }
    }

    /// Takes one state line from the core at `at`, turns the page that the user asked for in it by
    /// voice, and lays it out at `now`. Returns the line's number, with which the core is told that
    /// the state shows.
    ///
    /// # Errors
    ///
    /// The [`LineError`] the line broke. The session keeps the last state it accepted, and its
    /// frame says that it is out of date.
    pub fn state_line(
        &mut self,
        line: &[u8],
        at: Duration,
        now: WallTime,
    ) -> Result<Option<u64>, LineError> {
        let read = decode_state_line(line);
        if let Some(last) = &self.state {
            let next = read.as_ref().ok().map(|line| &line.state);
            for control in &mut self.controls {
                if control.still && !control.does.means_the_same(last, next) {
                    control.still = false;
                    // It settles anew once it is drawn again, even when the frame looks the same.
                    self.on_screen = false;
                }
            }
        }
        let accepted = match read {
            Ok(HudStateLine { seq, state, .. }) => {
                let last = self.state.as_ref();
                self.pages.keep(|text| last.is_some_and(|last| reads_on(text, last, &state)));
                let words = state.indicators.turned.filter(|words| self.turned != Some(words.turn));
                if let Some(HudTurned { turn, next, said }) = words {
                    self.turned = Some(turn);
                    let [back, on] = self.about;
                    let (since, wait) =
                        if next { (on, self.settle) } else { (back, Duration::ZERO) };
                    let meant = past(at.saturating_sub(ago(said, now)), since, wait);
                    if let Some(turn) = first(&self.controls, next).filter(|_| meant) {
                        self.pages.turn(turn);
                    }
                }
                (self.state, self.standing) = (Some(state), Standing::Latest);
                Ok(seq)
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
        let frame = if self.hidden {
            while_hidden(state, self.standing, &self.screen, now, &self.text)
        } else {
            Some(layout(state, self.standing, &self.screen, now, &self.text, self.pages))
        };
        self.put(frame, now);
    }

    /// Makes this the frame to show, which was laid out at `now`.
    fn put(&mut self, frame: Option<Frame>, now: WallTime) {
        self.on_screen &= self.frame == frame;
        (self.frame, self.laid_out) = (frame, now);
    }

    /// How long after `now` the frame stays as it is while the core says nothing, or `None` when it
    /// does until the core speaks, as the bypass mode's bar does while the rest hides.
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

    /// The HUD hides, as for a full-screen app, or shows again, laid out at `now`: all of it but
    /// the bar of the bypass mode. A control that comes back under the pointer settles like a new
    /// one. Those that work at once still take a click, which was then made before.
    pub fn hide(&mut self, hidden: bool, now: WallTime) {
        if hidden != self.hidden {
            self.hidden = hidden;
            self.controls.retain(|control| control.does.is_never_late());
            self.controls.iter_mut().for_each(|control| control.still = false);
            self.tick(now);
        }
    }

    /// Leaves nothing in the frame but the bar of the bypass mode, laid out at `now`, for when all of
    /// it could not be drawn. The rest is back with the next state or [`Session::tick`]. It answers
    /// whether there is a bar.
    pub fn leave_the_bar(&mut self, now: WallTime) -> bool {
        let Some(state) = &self.state else { return false };
        let left = while_hidden(state, self.standing, &self.screen, now, &self.text);
        self.put(left, now);
        self.shows()
    }

    /// Whether there is anything to show. The windows are off the screen while there is not: before
    /// the first state, and while the HUD hides with the bypass mode off.
    #[must_use]
    pub const fn shows(&self) -> bool {
        self.frame.is_some()
    }

    /// Puts the frame on screen with `draw`, which answers when the user could see it. It is not
    /// called when that frame is on screen already, or when there is nothing to show
    /// ([`Session::shows`]). Until it is, a click is judged by the frame that was drawn before.
    ///
    /// # Errors
    ///
    /// What `draw` answered. The next call offers the frame again.
    pub fn draw<E>(&mut self, draw: impl FnOnce(&Frame) -> Result<Duration, E>) -> Result<(), E> {
        let (Some(state), Some(frame)) = (&self.state, &self.frame) else { return Ok(()) };
        if self.on_screen {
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
        let control = |(rect, does): (&Rect, Does)| {
            let clear = |old: &Control| old.does == does || !overlap(&old.rect, rect);
            let moves = does == Does::Send(HudInput::DismissPanel) && last.iter().all(clear);
            let stayed =
                |old: &&Control| old.still && old.does == does && (old.rect == *rect || moves);
            let since = last.iter().find(stayed).map_or(up, |old| old.since);
            let still = does.means_the_same(state, known);
            Control { rect: *rect, does, since, still }
        };
        let sends = frame.strip.hits().map(|(rect, input)| (rect, Does::Send(input.clone())));
        let turns = frame.strip.turns().map(|(rect, turn)| (rect, Does::Turn(*turn)));
        self.controls = sends.chain(turns).map(control).collect();
        let there = |it: &Control| (it.rect, it.since);
        let stays = |old: &Control| self.controls.iter().any(|new| there(new) == there(old));
        let gone = last.iter().filter(|old| old.does.is_never_late() && !stays(old)).cloned();
        // The mic mutes for a click that comes so late, whatever it was for.
        let gone =
            gone.map(|control| Gone { control: Control { still: false, ..control }, until: up });
        self.gone.extend(gone);
        self.gone.drain(..self.gone.len().saturating_sub(GONE));
        for (since, next) in self.about.iter_mut().zip([false, true]) {
            let [before, now] = [&last, &self.controls].map(|controls| first(controls, next));
            // Going back passes over nothing, so any page of the same text will do.
            let place = |turn: Turn| (turn.text, next.then_some(turn.to));
            if before.map(place) != now.map(place) {
                *since = up;
            }
        }
        (self.on_screen, self.drawn_at) = (true, up);
        Ok(())
    }

    /// A click at `(x, y)` in physical pixels of the virtual screen, on the strip. `physical`
    /// says whether it passed the check of BUILD.md section 2.9. `at` is when the button went
    /// down, by the event's own time, and `now` lays out the page that the click turns to.
    pub fn click(&mut self, x: i32, y: i32, physical: bool, at: Duration, now: WallTime) -> Click {
        let there = |control: &&Control| holds(&control.rect, x, y);
        let gone = self.gone.iter().rev().filter(|gone| at <= gone.until).map(|gone| &gone.control);
        let late = gone.filter(|control| at >= control.since).find(there);
        let hit = late.or_else(|| self.controls.iter().rev().find(there));
        let Some(control) = hit else { return Click::Nothing };
        let before = if physical { self.clicked_by_hand } else { self.clicked };
        self.clicked = self.clicked.max(Some(at));
        if physical {
            self.clicked_by_hand = self.clicked_by_hand.max(Some(at));
        }

        let input = match &control.does {
            Does::Send(input) => input,
            Does::Turn(turn) => {
                let own = physical || !turn.by_hand;
                let read = !turn.next || past(at, control.since, self.settle);
                if !(control.still && own && read) {
                    return Click::Held;
                }
                self.pages.turn(*turn);
                self.tick(now);
                return Click::Turned;
            }
        };
        let settled = settles_in(input, self.settle).is_none_or(|wait| {
            let alone = before.is_none_or(|before| past(at, before, self.settle));
            control.still && past(at, control.since, wait) && alone
        });
        let input = if settled {
            input
        } else if matches!(input, HudInput::Unmute { .. }) {
            &HudInput::Mute
        } else {
            return Click::Held;
        };
        match encode_input(input, physical) {
            Ok(line) => Click::Send(line),
            Err(error) => Click::Refused(error),
        }
    }

    /// The line that tells the core which ways the pages turn, when that is no longer what it has
    /// heard. The process asks for it after each call of [`Session::draw`] and [`Session::hide`].
    pub fn pages_line(&mut self) -> Option<Vec<u8>> {
        let ways = [false, true].map(|next| first(&self.controls, next).is_some());
        if ways == self.told {
            return None;
        }
        self.told = ways;
        let [back, next] = ways;
        encode_input(&HudInput::Pages { back, next }, false).ok()
    }
}

/// What "next page" turns, or "previous page": the first text on the strip that turns that way,
/// while a click on it still would.
fn first(controls: &[Control], next: bool) -> Option<Turn> {
    let turn = |control: &Control| match control.does {
        Does::Turn(turn) => Some((turn, control.still)),
        Does::Send(_) => None,
    };
    let (turn, still) = controls.iter().filter_map(turn).find(|(turn, _)| turn.next == next)?;
    still.then_some(turn)
}

/// How long ago `then` was, or no time at all when the clock was set back since.
fn ago(then: WallTime, now: WallTime) -> Duration {
    Duration::from_micros(u64::try_from(now.0.saturating_sub(then.0)).unwrap_or(0))
}

/// Whether `at` is at least `wait` after `then`.
fn past(at: Duration, then: Duration, wait: Duration) -> bool {
    at >= then.saturating_add(wait)
}

/// How long a control that sends `input` must have shown before a click on it counts, where
/// `settle` is the wait of most, or `None` for one that works at once.
fn settles_in(input: &HudInput, settle: Duration) -> Option<Duration> {
    match input {
        HudInput::Mute
        | HudInput::PauseDesktopJobs
        | HudInput::ConsentOwnVoice { ticked: false }
        | HudInput::EndBypass => None,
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
        | HudInput::ShowBypassed
        | HudInput::Pages { .. }
        | HudInput::DropFile { .. } => Some(settle),
    }
}

impl Does {
    /// Whether a click counts however late it is heard of, since it stops something: each that works
    /// at once, and one on the mic while it is off, which mutes when it is not sure to be for that.
    fn is_never_late(&self) -> bool {
        let Self::Send(input) = self else { return false };
        matches!(input, HudInput::Unmute { .. }) || settles_in(input, Duration::ZERO).is_none()
    }

    /// Whether a click still does what it did in the `last` state, now that the core has sent `now`,
    /// or a line the HUD could not read (`None`), which leaves the panel on the screen as it was.
    fn means_the_same(&self, last: &HudState, now: Option<&HudState>) -> bool {
        match self {
            Self::Send(input) => means_the_same(input, last, now),
            Self::Turn(turn) => now.is_none_or(|now| reads_on(turn.text, last, now)),
        }
    }
}

/// Whether what the user has read of a text in pages still holds. A question, and a panel that a
/// click can agree to, have to say exactly what they did.
fn reads_on(text: Paged, last: &HudState, now: &HudState) -> bool {
    match text {
        Paged::Panel => {
            let (last, now) = (last.panel.as_ref(), now.panel.as_ref());
            if last.is_some_and(asks) { last == now } else { same_panel(last, now) }
        }
        Paged::Question(id) => question(last, id) == question(now, id),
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
        | HudInput::EndBypass
        | HudInput::ShowBypassed
        | HudInput::Pages { .. }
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
/// panel while its text only grows, and a preview of what would be shared only while it says the
/// same.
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
        (HudPanel::ScenarioPreview { .. }, HudPanel::ScenarioPreview { .. }) => last == now,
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
