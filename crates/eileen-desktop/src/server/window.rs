//! What changes a window: `desktop_window`.
//!
//! - **The answer is what came of it.** An app can refuse a size, and a system the front. So the
//!   platform reads back what a change led to, and the answer tells where the window is and how it
//!   stands. One that is as it was, though it should not be, is an error and no success.
//! - **A window goes as near as it can.** Its app may keep a size of its own, and the user has to be
//!   able to take hold of it. The answer then names what was asked for. That is no error, however
//!   often it is asked.
//! - **What was so before is said to have been,** and nothing is done.
//! - **An app that hangs in its own elements keeps no window from moving** (BUILD.md section 2.6),
//!   so [`crate::hangs`] has no say here. Each question has a short time of its own instead.
//! - **Nobody can tell what became of a change without an answer,** so a caller is told to look
//!   before it tries again.

use std::time::Duration;

use eileen_contracts::core_io::Rung;
use eileen_contracts::desktop::{Rect, WindowInfo, WindowRef};
use eileen_contracts::tools::desktop::{
    DesktopWindow, ShowReason, SnapZone, WindowAction, WindowCloseOutput, WindowFocusOutput,
    WindowMaximizeOutput, WindowMinimizeOutput, WindowMoveOutput, WindowRestoreOutput,
    WindowShowOutput, WindowSnapOutput, WindowState,
};
use eileen_platform::{Deadline, PlatformError, TreeLimits, WindowPlacement};
use serde::Serialize;
use serde_json::json;

use super::consent::{Asker, Question, Touch};
use super::desk::PATIENT;
use super::{Failure, LATE, Reply, Seen, Shared, words};
use crate::guard::Refusal;
use crate::placement::{align, monitor_of, sized, snap, within_reach};
use crate::show::{AppName, ShownWindow, spoken_line};
use crate::state::reference_to;
use crate::unsaved::report;

/// How long an app has to say where its window is.
const QUICK: Deadline = Deadline::after(Duration::from_secs(1));

/// How long it has for a change. A place can take two.
const CHANGE: Deadline = Deadline::after(Duration::from_secs(2));

/// How long a window has to close. One that asks about unsaved work is still open then.
const CLOSING: Deadline = Deadline::after(Duration::from_secs(3));

/// How far a frame may be from what was asked and still count as the same: a screen with a scale
/// rounds it.
const ROUNDING: u32 = 2;

/// What an answer counts as having seen that holds nothing but Eileen's own values.
const NOTHING: Seen = (None, Rung::AppApi);

/// A window before a change and after it.
struct Changed {
    before: WindowPlacement,
    after: WindowPlacement,
}

impl Shared {
    pub(super) fn window(&self, call: DesktopWindow, by: &Asker) -> Result<Reply, Failure> {
        let DesktopWindow { hwnd, action } = call;
        let window = self.desk.readable(hwnd)?;
        let named = reference_to(&window);
        match action {
            WindowAction::Focus => self.focus(&window, by),
            WindowAction::Minimize => self.minimize(named, by),
            WindowAction::Maximize => self.maximize(named, by),
            WindowAction::Restore => self.restore(named, by),
            WindowAction::Move { rect } => self.move_to(named, rect, by),
            WindowAction::Snap { monitor, zone, fraction_pct } => {
                self.snap(named, (monitor, zone, fraction_pct), by)
            }
            WindowAction::Close => self.close(&window, by),
            WindowAction::Show { reason } => self.show(&window, reason, by),
        }
    }

    fn placement(&self, named: WindowRef) -> Result<WindowPlacement, Failure> {
        self.control.placement(named.hwnd, QUICK).map_err(|error| unknown(error, named))
    }

    /// Makes a change, unless the window is so already.
    fn change(
        &self,
        (named, by): (WindowRef, &Asker),
        touch: Touch<'_>,
        is_so: impl FnOnce(&WindowPlacement) -> bool,
        change: impl FnOnce() -> Result<WindowPlacement, PlatformError>,
    ) -> Result<Changed, Failure> {
        let before = self.placement(named)?;
        if is_so(&before) {
            self.still(named)?;
            return Ok(Changed { before, after: before });
        }
        self.ready(named, by, touch)?;
        let after = change().map_err(|error| unsure(error, named))?;
        Ok(Changed { before, after })
    }

    fn minimize(&self, window: WindowRef, by: &Asker) -> Result<Reply, Failure> {
        let is_so = |now: &WindowPlacement| now.state == WindowState::Minimized;
        let minimize = || self.control.minimize(window.hwnd, CHANGE);
        let changed = self.change((window, by), Touch::Stays, is_so, minimize)?;
        if !is_so(&changed.after) {
            return Err(Failure::Kept);
        }
        let output = WindowMinimizeOutput {
            window,
            previous_state: changed.before.state,
            was_maximized: changed.after.was_maximized,
        };
        changed.told(window, "", &output)
    }

    fn maximize(&self, window: WindowRef, by: &Asker) -> Result<Reply, Failure> {
        let is_so = |now: &WindowPlacement| now.state == WindowState::Maximized;
        let maximize = || self.control.maximize(window.hwnd, CHANGE);
        let changed = self.change((window, by), Touch::Raises, is_so, maximize)?;
        let is_whole = is_so(&changed.after);
        if !is_whole && changed.is_kept() {
            return Err(Failure::Kept);
        }
        let output = WindowMaximizeOutput {
            window,
            rect: changed.after.frame,
            previous_state: changed.before.state,
            previous_rect: changed.before.normal_frame,
        };
        changed.told(window, if is_whole { "" } else { words::SMALLER }, &output)
    }

    fn restore(&self, window: WindowRef, by: &Asker) -> Result<Reply, Failure> {
        let is_so = |now: &WindowPlacement| now.state == WindowState::Normal;
        let restore = || self.control.restore(window.hwnd, CHANGE);
        let changed = self.change((window, by), Touch::Raises, is_so, restore)?;
        let Changed { before, after } = &changed;
        if !is_so(after) && after.state == before.state {
            let has_no_other =
                before.state == WindowState::Maximized && before.normal_frame == before.frame;
            return Err(if has_no_other { Failure::NoWayBack } else { Failure::Kept });
        }
        let output =
            WindowRestoreOutput { window, rect: after.frame, previous_state: before.state };
        changed.told(window, "", &output)
    }

    fn move_to(&self, window: WindowRef, asked: Rect, by: &Asker) -> Result<Reply, Failure> {
        if asked.w == 0 || asked.h == 0 {
            return Err(Failure::NoSize);
        }
        let monitors = self.desk.monitors()?;
        let there = |size: Rect| within_reach(Rect { x: asked.x, y: asked.y, ..size }, &monitors);
        let changed = self.place((window, by), there(sized(asked, &monitors)), there)?;
        let output = WindowMoveOutput {
            window,
            rect: changed.after.frame,
            previous_state: changed.before.state,
            previous_rect: changed.before.normal_frame,
        };
        changed.told(window, &changed.missed(asked), &output)
    }

    fn snap(
        &self,
        window: WindowRef,
        (monitor, zone, share): (Option<u8>, SnapZone, Option<u8>),
        by: &Asker,
    ) -> Result<Reply, Failure> {
        let monitors = self.desk.monitors()?;
        let now = self.placement(window)?;
        // The size that it has when it is not maximized, on the screen that it is on. One that is
        // larger than what it fills there would count as on the next screen.
        let (w, h) = (now.normal_frame.w.min(now.frame.w), now.normal_frame.h.min(now.frame.h));
        let rect = snap(Rect { w, h, ..now.frame }, &monitors, monitor, zone, share)?;
        let on = monitor_of(rect, &monitors);
        let screen = monitors.iter().find(|monitor| Some(monitor.ordinal) == on);
        let there = |size: Rect| screen.map_or(size, |on| align(rect, size, on.work_rect));
        let changed = self.place((window, by), rect, there)?;
        let output = WindowSnapOutput {
            window,
            rect: changed.after.frame,
            previous_state: changed.before.state,
            previous_rect: changed.before.normal_frame,
        };
        changed.told(window, &changed.missed(rect), &output)
    }

    /// Gives a window this frame. When its app keeps a size of its own, `there` says where a window
    /// with that size belongs, and it goes there.
    fn place(
        &self,
        (window, by): (WindowRef, &Asker),
        frame: Rect,
        there: impl Fn(Rect) -> Rect,
    ) -> Result<Changed, Failure> {
        let place = |frame| self.control.place(window.hwnd, frame, CHANGE);
        let is_so = |now: &WindowPlacement| now.is_at(frame);
        let mut changed = self.change((window, by), Touch::Stays, is_so, || place(frame))?;
        let belongs = there(changed.after.frame);
        let is_normal = changed.after.state == WindowState::Normal;
        let is_near = |now: &WindowPlacement| is_so(now) || is_normal && now.is_at(belongs);
        if is_normal && !is_near(&changed.after) {
            // Its app may have taken a while, so it is judged anew.
            let is_ready = self.ready(window, by, Touch::Stays);
            let place = |_| place(belongs).map_err(|error| unsure(error, window));
            match is_ready.and_then(place) {
                Ok(after) => changed.after = after,
                // The user is at it, or nobody can tell, or its app refuses: it stays where it is.
                Err(
                    Failure::InTheWay(_)
                    | Failure::PersonCheck
                    | Failure::Refused(Refusal::UnknownApp)
                    | Failure::NoAnswer
                    | Failure::Platform(_),
                ) => {}
                Err(failure) => return Err(failure),
            }
        }
        let is_kept = changed.is_kept() && !is_near(&changed.after);
        if is_kept { Err(Failure::Kept) } else { Ok(changed) }
    }

    fn focus(&self, window: &WindowInfo, by: &Asker) -> Result<Reply, Failure> {
        let named = reference_to(window);
        let is_so = window.is_foreground && !window.is_minimized;
        let previous = if is_so { Some(named) } else { self.to_front(named, by, Touch::Raises)? };
        let output = WindowFocusOutput { window: named, previous_foreground: previous };
        let reply = Reply::new(words::in_front(named.hwnd, is_so), &output, NOTHING)?;
        Ok(reply.checked(IN_FRONT, json!(named)))
    }

    /// Brings a window to the front and gives the one that was there.
    fn to_front(
        &self,
        named: WindowRef,
        by: &Asker,
        touch: Touch<'_>,
    ) -> Result<Option<WindowRef>, Failure> {
        let previous = self.ready(named, by, touch)?;
        let is_there = self.control.focus(named.hwnd, CHANGE);
        let is_there = is_there.map_err(|error| unsure(error, named))?;
        if is_there { Ok(previous) } else { Err(Failure::Behind) }
    }

    /// Brings a window to the front because the user should look at it, with a line that Eileen
    /// says. It never does so while that would be in their way, whoever asks.
    fn show(&self, window: &WindowInfo, reason: ShowReason, by: &Asker) -> Result<Reply, Failure> {
        let named = reference_to(window);
        let shown = ShownWindow { shown: named, previous: self.to_front(named, by, Touch::Shows)? };
        let line = spoken_line(reason, &AppName::from_executable(&window.process));
        let output = WindowShowOutput { window: named, previous_foreground: shown.back() };
        let reply = Reply::new(words::shown(named.hwnd, &line), &output, NOTHING)?;
        Ok(Reply { says: Some(line), ..reply }.checked(IN_FRONT, json!(named)))
    }

    fn close(&self, window: &WindowInfo, by: &Asker) -> Result<Reply, Failure> {
        let named = reference_to(window);
        let app = self.desk.app_id(window);
        let tabs = || {
            let limits = TreeLimits::default();
            let ask = |patience| self.automation.tree(named.hwnd, limits, patience);
            self.desk.ask(named, PATIENT, ask).ok()
        };
        let risk = report(window, app.as_deref(), tabs).risk(false);
        let is_wanted = by.has_just_agreed(Question::about(window, risk.into_iter().collect()))?;
        self.ready(named, by, Touch::Closes { title: window.title.get(), is_wanted })?;
        let closed = self.control.close(named.hwnd, CLOSING);
        let closed = closed.map_err(|error| unsure(error, named))?;
        let output = WindowCloseOutput { window: named, closed };
        let reply = Reply::new(words::closed(named.hwnd, closed), &output, NOTHING)?;
        Ok(if closed { reply.checked("window_closed", json!(named)) } else { reply })
    }
}

/// What is checked after a window was brought to the front.
const IN_FRONT: &str = "window_in_front";

impl Changed {
    /// Whether the user sees nothing of it.
    fn is_kept(&self) -> bool {
        let Self { before, after } = self;
        let is_as_before = after.state == before.state && after.is_at(before.frame);
        is_as_before || after.state == WindowState::Minimized
    }

    /// What was asked for, when the window did not get it.
    fn missed(&self, asked: Rect) -> String {
        if self.after.is_at(asked) { String::new() } else { words::missed(asked) }
    }

    /// The answer, with a note on what did not go as it was asked.
    fn told(
        &self,
        window: WindowRef,
        note: &str,
        output: &impl Serialize,
    ) -> Result<Reply, Failure> {
        let was_so = self.after == self.before;
        let text = words::placed(window.hwnd, &self.after, was_so, note);
        let seen = json!({ "state": self.after.state, "frame": self.after.frame });
        Ok(Reply::new(text, output, NOTHING)?.checked("placement_read_back", seen))
    }
}

/// Whether the user sees a window with this frame.
trait IsAt {
    fn is_at(&self, frame: Rect) -> bool;
}

impl IsAt for WindowPlacement {
    fn is_at(&self, frame: Rect) -> bool {
        let Rect { x, y, w, h } = self.frame;
        self.state != WindowState::Minimized
            && x.abs_diff(frame.x).max(y.abs_diff(frame.y)) <= ROUNDING
            && w.abs_diff(frame.w).max(h.abs_diff(frame.h)) <= ROUNDING
    }
}

/// Why a question about a window has no answer.
fn unknown(error: PlatformError, named: WindowRef) -> Failure {
    let is_gone = matches!(error, PlatformError::NotFound { .. });
    if is_gone { Failure::NoWindow(named.hwnd) } else { error.into() }
}

/// Why a change has none. The platform refuses a change before it makes it, but whatever else goes
/// wrong can do so after it.
fn unsure(error: PlatformError, named: WindowRef) -> Failure {
    match error {
        PlatformError::NotFound { .. }
        | PlatformError::Refused { .. }
        | PlatformError::Unavailable { .. }
        | PlatformError::Invalid { .. } => unknown(error, named),
        PlatformError::DeadlineExceeded { .. } => Failure::Unsure(LATE.to_owned()),
        PlatformError::Os { .. } | PlatformError::Io { .. } => Failure::Unsure(error.to_string()),
    }
}
