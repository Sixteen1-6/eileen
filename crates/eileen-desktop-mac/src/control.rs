//! What Eileen does to a window, for `eileen-platform`'s `WindowControl`.
//!
//! Accessibility asks the window's own app for each change. The app can refuse it, or make something
//! else of it, so every answer is what the window is afterwards. Its main thread does the work, and is
//! busy for about half a second while a window minimizes or comes back, so a change waits for it for as
//! long as the caller does.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::desktop::{Monitor, Rect, WindowRef};
use eileen_contracts::tools::desktop::WindowState;
use eileen_platform::{Deadline, PlatformError, WindowControl, WindowPlacement};
use eileen_stdx::clock::system;

use crate::ffi::{self, Described, Numbered, Silence, Stand, Window};
use crate::grounding::{MacGrounding, NOT_ALLOWED};
use crate::listing::{App, rect};
use crate::patience::Patience;
use crate::screens;
use crate::standing::{self, Filled, free_area, has_place, has_size, is_near};

/// How long an app may take to begin with a change, and the window server to show what came of it.
const SETTLED: Duration = Duration::from_millis(250);

/// How long a window stays as it is before that counts as the answer to a new frame. An app that shows
/// it by and by draws the window at least every 50 ms on the way.
const STILL: Duration = Duration::from_millis(150);

/// How long a window can still look as it did in full-screen mode after its app says that it has left.
const LEAVING: Duration = Duration::from_millis(700);

/// What a change keeps of its time to put the window in front back there.
const RAISING: Duration = Duration::from_millis(300);

const GONE: PlatformError = PlatformError::NotFound { what: "the window" };

/// This Mac's windows, changed through their own apps, with neither the pointer nor the keyboard.
///
/// It takes the permission for Accessibility. Eileen's own windows, and those in which macOS asks for
/// the user's finger or password, are left alone.
#[derive(Debug)]
pub struct MacWindowControl {
    screens: fn() -> Result<Vec<Monitor>, PlatformError>,
    grounding: MacGrounding,
    /// The windows that Eileen maximized, by their numbers.
    filled: Mutex<BTreeMap<u32, Filled>>,
}

impl MacWindowControl {
    /// The windows of the user that this process runs for.
    #[must_use]
    pub const fn system() -> Self {
        Self::with_screens(screens::system)
    }

    /// The same windows, on screens that the caller knows. A process whose first thread does not
    /// listen cannot ask macOS for them (see [`beside_the_screens`](crate::beside_the_screens)).
    #[must_use]
    pub const fn with_screens(screens: fn() -> Result<Vec<Monitor>, PlatformError>) -> Self {
        Self { screens, grounding: MacGrounding::system(), filled: Mutex::new(BTreeMap::new()) }
    }

    /// Changes a window, unless it stands as it is wanted, and reads what came of it. One that is
    /// minimized or in full-screen mode joins the others for it, behind the one in front.
    fn change(
        &self,
        call: &'static str,
        (hwnd, deadline): (i64, Deadline),
        wanted: Option<WindowState>,
        change: impl FnOnce(&Target<'_>, WindowPlacement, &[Monitor]) -> Result<(), PlatformError>,
    ) -> Result<WindowPlacement, PlatformError> {
        let whole = Patience::until(system(), deadline.budget());
        let screens = (self.screens)()?;
        let target = Target::find(call, hwnd, &whole)?;
        let stand = target.stand()?;
        let now = self.placed(&target, stand, &screens);
        if wanted == Some(now.state) {
            return Ok(now);
        }
        if !stand.is_minimized && !stand.is_full_screen {
            change(&target, now, &screens)?;
            return Ok(self.placed(&target, target.stand()?, &screens));
        }
        let front = self.grounding.front(&whole.briefly())?;
        let most = whole.but(RAISING);
        let target = Target { patience: &most, ..target };
        let joins = || {
            if stand.is_full_screen {
                target.leave_full_screen()?;
            }
            change(&target, now, &screens)?;
            if stand.is_minimized {
                target.set_minimized(false)?;
            }
            Ok(self.placed(&target, target.stand()?, &screens))
        };
        let after = joins();
        // It came above every other window, and within the app in front it took the typing too.
        if let Some(front) = front.filter(|front| front.hwnd != hwnd) {
            let _is_above = self.put_back(front, hwnd, &whole);
        }
        after
    }

    /// Raises the window that was in front before another one changed, unless the user has turned to a
    /// third one since.
    fn put_back(
        &self,
        front: WindowRef,
        changed: i64,
        patience: &Patience<'_>,
    ) -> Result<bool, PlatformError> {
        let now = self.grounding.front(&patience.briefly())?;
        if now.is_some_and(|now| now.hwnd != front.hwnd && now.hwnd != changed) {
            return Ok(false);
        }
        Target::find("raise", front.hwnd, patience)?.raise()
    }

    /// Has a window fill an area, and remembers where it was.
    fn fill(&self, target: &Target<'_>, from: Rect, area: Rect) -> Result<(), PlatformError> {
        let there = ffi::everywhere()?;
        let took = target.go(area)?;
        if !is_near(took, area) && has_size(took, from) {
            // Its app keeps the size, so it would only have moved.
            return target.go(from).map(drop);
        }
        let mut filled = self.filled();
        filled.retain(|number, _| there.iter().any(|window| window.number == *number));
        filled.insert(target.number, Filled { from, took });
        drop(filled);
        Ok(())
    }

    /// Reads how it stands, and forgets where it was once it has left the frame that Eileen gave it.
    fn placed(&self, target: &Target<'_>, now: Stand, screens: &[Monitor]) -> WindowPlacement {
        let mut filled = self.filled();
        filled.retain(|number, filled| *number != target.number || !filled.is_over(now));
        let known = filled.get(&target.number).copied();
        drop(filled);
        standing::placement(now, screens, known)
    }

    fn filled(&self) -> MutexGuard<'_, BTreeMap<u32, Filled>> {
        self.filled.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl WindowControl for MacWindowControl {
    fn placement(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        let patience = Patience::until(system(), deadline.budget());
        let screens = (self.screens)()?;
        let target = Target::find("placement", hwnd, &patience)?;
        Ok(self.placed(&target, target.stand()?, &screens))
    }

    fn focus(&self, hwnd: i64, deadline: Deadline) -> Result<bool, PlatformError> {
        let patience = Patience::until(system(), deadline.budget());
        let target = Target::find("focus", hwnd, &patience)?;
        if target.stand()?.is_minimized {
            target.set_minimized(false)?;
        }
        target.raise()?;
        ffi::bring_forward(target.pid)?;
        let is_front = || {
            let front = self.grounding.front(&patience.briefly())?;
            Ok(front.is_some_and(|front| front.hwnd == hwnd))
        };
        until(&patience, is_front)
    }

    fn minimize(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        let patience = Patience::until(system(), deadline.budget());
        let screens = (self.screens)()?;
        let target = Target::find("minimize", hwnd, &patience)?;
        let now = target.stand()?;
        if now.is_full_screen {
            let reason = "it is in full-screen mode: restore it first";
            return Err(PlatformError::Refused { what: "minimizing it", reason });
        }
        if !now.is_minimized {
            target.set_minimized(true)?;
        }
        Ok(self.placed(&target, target.stand()?, &screens))
    }

    fn maximize(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        let wanted = Some(WindowState::Maximized);
        self.change("maximize", (hwnd, deadline), wanted, |target, now, screens| {
            if now.was_maximized {
                return Ok(());
            }
            let area = free_area(now.frame, screens);
            let area = area.ok_or(PlatformError::Unavailable { what: "the list of screens" })?;
            self.fill(target, now.frame, area)
        })
    }

    fn restore(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        let wanted = Some(WindowState::Normal);
        self.change("restore", (hwnd, deadline), wanted, |target, now, _| {
            let is_filled = now.state == WindowState::Maximized && now.normal_frame != now.frame;
            if is_filled { target.go(now.normal_frame).map(drop) } else { Ok(()) }
        })
    }

    fn place(
        &self,
        hwnd: i64,
        frame: Rect,
        deadline: Deadline,
    ) -> Result<WindowPlacement, PlatformError> {
        self.change("place", (hwnd, deadline), None, |target, _, _| target.go(frame).map(drop))
    }

    fn close(&self, hwnd: i64, deadline: Deadline) -> Result<bool, PlatformError> {
        let patience = Patience::until(system(), deadline.budget());
        let target = Target::find("close", hwnd, &patience)?;
        let button = target.answered(target.window.close_button(&patience))?;
        let button = button.ok_or(PlatformError::Refused {
            what: "closing it",
            reason: "it has no button for that, or its app has greyed it out",
        })?;
        // An app that asks about unsaved work can stop everything else until the user has said what to
        // do, the answer to this press too, though it still answers what it is asked.
        let _is_pressed = button.press(&patience.briefly());
        until(&patience, || target.answered(target.window.is_gone(&patience)))
    }
}

/// A window that something is done to, for as long as its caller waits.
struct Target<'a> {
    /// What is done to it.
    call: &'static str,
    number: u32,
    pid: u32,
    window: Window,
    patience: &'a Patience<'a>,
}

impl<'a> Target<'a> {
    fn find(
        call: &'static str,
        hwnd: i64,
        patience: &'a Patience<'a>,
    ) -> Result<Self, PlatformError> {
        if !ffi::is_allowed() {
            return Err(NOT_ALLOWED);
        }
        let refused = |reason| PlatformError::Refused { what: "changing that window", reason };
        let is_it = |window: &Described| i64::from(window.number) == hwnd;
        let Described { number, pid, is_on_screen, .. } =
            ffi::everywhere()?.into_iter().find(is_it).ok_or(GONE)?;
        let app = App::new(&ffi::program(pid).ok_or(GONE)?);
        if !app.is_asked() {
            return Err(refused("it is Eileen's own, or one in which macOS asks for the user"));
        }
        let window = Window::find(pid, number, Numbered::find()?, patience)
            .map_err(|_| PlatformError::DeadlineExceeded { call })?;
        // What its app does not name off the screen is closed, or on another desktop.
        let missing = if is_on_screen { refused("its app lets nobody reach it") } else { GONE };
        let window = window.ok_or(missing)?;
        Ok(Self { call, number, pid, window, patience })
    }

    /// How it stands now.
    fn stand(&self) -> Result<Stand, PlatformError> {
        self.answered(self.window.stand(self.patience))?.ok_or(GONE)
    }

    /// Gives it a frame, and corrects its place once. The answer is the frame that its app made of it.
    fn go(&self, to: Rect) -> Result<Rect, PlatformError> {
        let place = || self.answered(self.window.go_to(to.x.into(), to.y.into(), self.patience));
        place()?;
        // An app can show a new place by and by. Until the window is there it grows only as far as the
        // screen goes from the old one.
        self.settled(|now, _| has_place(now, to))?;
        self.answered(self.window.resize(to.w.into(), to.h.into(), self.patience))?;
        let is_there = |now, shown: Option<Rect>| {
            // The window server does not show a minimized one.
            is_near(now, to) && shown.is_none_or(|shown| is_near(shown, to))
        };
        let took = self.settled(is_there)?;
        if has_place(took, to) {
            return Ok(took);
        }
        place()?;
        self.settled(is_there)
    }

    /// Waits until its frame, as its app has it and as the window server shows it, is as it was to be,
    /// or stands still as another one. The answer is the app's.
    fn settled(
        &self,
        is_there: impl Fn(Rect, Option<Rect>) -> bool,
    ) -> Result<Rect, PlatformError> {
        let mut last = None;
        let mut still = Patience::until(system(), STILL);
        loop {
            let now = rect(self.stand()?.frame);
            let shown = self.shown()?.map(|window| rect(window.frame));
            if is_there(now, shown) {
                return Ok(now);
            }
            if last != Some((now, shown)) {
                last = Some((now, shown));
                still = Patience::until(system(), STILL);
            }
            if !still.rest() {
                return Ok(now);
            }
        }
    }

    /// Minimizes it, or brings it back above every other window, and waits until that is over. One
    /// whose app does not do it stays as it is.
    fn set_minimized(&self, is_minimized: bool) -> Result<(), PlatformError> {
        self.answered(self.window.set_minimized(is_minimized, self.patience))?;
        // Its app can still answer before it begins, and has no time for that until it is done.
        let is_so = || Ok(self.stand()?.is_minimized == is_minimized);
        if until(&Patience::until(system(), SETTLED), is_so)? {
            let is_there = || Ok(self.shown()?.is_some() != is_minimized);
            until(&Patience::until(system(), SETTLED), is_there)?;
        }
        Ok(())
    }

    /// Has it leave full-screen mode, and waits until it is back among the other windows.
    fn leave_full_screen(&self) -> Result<(), PlatformError> {
        let full = self.shown()?.map(|window| window.frame);
        self.answered(self.window.leave_full_screen(self.patience))?;
        // Its app can say that it has left before it has, and the window server then still shows it as
        // it was, or does not show it. One that fills the screen outside that mode too looks the same
        // after it, so there it has to stay so for a while.
        let mut left = None;
        let is_back = until(self.patience, || {
            let stand = self.answered(self.window.stand(self.patience))?;
            let shown = self.shown()?.map(|window| window.frame);
            if stand.is_none_or(|stand| stand.is_full_screen) || shown.is_none() {
                left = None;
                return Ok(false);
            }
            let since = left.get_or_insert_with(|| Patience::until(system(), LEAVING));
            Ok(shown != full || since.is_over())
        })?;
        if is_back { Ok(()) } else { Err(PlatformError::DeadlineExceeded { call: self.call }) }
    }

    fn raise(&self) -> Result<bool, PlatformError> {
        self.answered(self.window.raise(self.patience))
    }

    /// What the window server shows of it, or nothing while it is not on the screen.
    fn shown(&self) -> Result<Option<Described>, PlatformError> {
        Ok(ffi::on_screen()?.into_iter().find(|window| window.number == self.number))
    }

    fn answered<T>(&self, answer: Result<T, Silence>) -> Result<T, PlatformError> {
        answer.map_err(|_| PlatformError::DeadlineExceeded { call: self.call })
    }
}

/// Looks until something is so, and answers whether it came to be so in time. With no time for the first
/// look there is no answer.
fn until(
    patience: &Patience<'_>,
    mut is_so: impl FnMut() -> Result<bool, PlatformError>,
) -> Result<bool, PlatformError> {
    let mut has_looked = false;
    loop {
        match is_so() {
            Err(PlatformError::DeadlineExceeded { .. }) if has_looked => return Ok(false),
            Ok(false) => has_looked = true,
            answer => return answer,
        }
        if !patience.rest() {
            return Ok(false);
        }
    }
}
