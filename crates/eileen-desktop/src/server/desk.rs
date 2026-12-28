//! What is on the desktop, read anew for every call.
//!
//! - **Every look is new.** What is told is what this look read, and what it could not read is
//!   named. The system's reports would miss some of it: an app that crashes closes its windows
//!   without one, and a browser sends none when the focus moves inside a page. The look before it
//!   is kept for one thing, to number this one ([`Desk::number`]).
//! - **An answer is one moment.** What is marked does not say where. So it counts only when the
//!   same window with the same title is in front, and the same element has the focus, before it is
//!   read and after.
//! - **A private window keeps its text.** Its title and its page are dropped as they come in. Nobody
//!   asks what has the focus or what is marked while it is known to be in front, nor in any other
//!   window that is left alone ([`Guard::protects`]), and what a question brings while the user
//!   turns to one does not count. Nor does anybody ask what is marked in a password field.
//! - **An app that hangs is left alone for a while** ([`crate::hangs`]), so that a caller who asks
//!   again and again does not wait each time.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::desktop::{
    DesktopState, ElementInfo, Monitor, PresentationState, Rect, Selection, WindowInfo, WindowRef,
};
use eileen_contracts::ids::{MonoTime, Personal, Untrusted, WallTime};
use eileen_platform::{Deadline, Grounding, PlatformError};
use eileen_stdx::clock::Clock;
use eileen_trace::redact::Redactor;

use super::{Failure, lock};
use crate::guard::{Event, Guard, Refusal};
use crate::hangs::{App, Ended, Hangs};
use crate::placement::{Ordinals, monitor_of, with_ordinals};
use crate::selection::marked;
use crate::state::{Field, reference_to};

/// How long the app in front has for each question of a look. It is short, because the user is
/// waiting. An app that needs longer may only be busy, so it does not count as one that hangs.
const QUICK: Deadline = Deadline::after(Duration::from_millis(500));

/// How long it has when the call is about the marked text alone. Three questions in a row still
/// leave the time to say which one had no answer.
pub(super) const PATIENT: Deadline = Deadline::after(Duration::from_secs(2));

/// How often a look asks what is inside the window in front, when that keeps changing.
pub(super) const ROUNDS: usize = 3;

/// The desktop, for every call.
pub(super) struct Desk {
    grounding: Arc<dyn Grounding>,
    clock: Arc<dyn Clock>,
    redactor: Arc<Redactor>,
    guard: Guard,
    hangs: Mutex<Hangs>,
    /// The numbers of the screens, which outlast a look.
    ordinals: Mutex<Ordinals>,
    /// The last look, with its number.
    last: Mutex<(u64, Option<Look>)>,
}

/// What a look found.
#[derive(Clone, PartialEq)]
pub(super) struct Look {
    pub(super) state: DesktopState,
    /// Whether more is marked than the text that the state has, such as a picture.
    pub(super) is_partial: bool,
    /// Why the system refused to say a part of it, if it did.
    pub(super) refusal: Option<PlatformError>,
}

/// The windows front to back, each with the number of its screen when the screens are known.
pub(super) struct Listing {
    pub(super) windows: Vec<WindowInfo>,
    pub(super) monitors: Result<Vec<Monitor>, Gap>,
}

/// Why a part of the desktop is not known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Gap {
    /// Nobody asked for it: the window in front is left alone, or there is none.
    Unasked,
    /// It changed each time that it was read.
    Unsettled,
    /// It is not in the window in front, but in a panel over it, for example.
    Elsewhere,
    /// The question had no answer.
    Failed(Failure),
}

impl<T: Into<Failure>> From<T> for Gap {
    fn from(failure: T) -> Self {
        Self::Failed(failure.into())
    }
}

/// What is inside the window in front.
pub(super) struct Inside {
    /// What has the focus there.
    pub(super) focus: Result<Option<ElementInfo>, Gap>,
    /// What is marked there, as the platform gives it.
    pub(super) marked: Result<Option<Selection>, Gap>,
}

/// Collects what is not known while a state is put together.
#[derive(Default)]
struct Gaps {
    fields: Vec<String>,
    /// What the system refused to say first.
    refusal: Option<PlatformError>,
}

impl Gaps {
    /// What was read of a field, or nothing in its place.
    fn fill<T: Default>(&mut self, field: Field, read: Result<T, Gap>) -> T {
        read.unwrap_or_else(|gap| {
            self.fields.push(field.name().to_owned());
            if let Gap::Failed(Failure::Platform(refusal @ PlatformError::Refused { .. })) = gap {
                self.refusal.get_or_insert(refusal);
            }
            T::default()
        })
    }
}

impl Desk {
    /// Looks are counted from `first`.
    pub(super) fn new(
        grounding: Arc<dyn Grounding>,
        clock: Arc<dyn Clock>,
        redactor: Arc<Redactor>,
        guard: Guard,
        first: u32,
    ) -> Self {
        let hangs = Mutex::new(Hangs::new(clock.mono()));
        let last = Mutex::new((first.into(), None));
        Self { grounding, clock, redactor, guard, hangs, ordinals: Mutex::default(), last }
    }

    fn now(&self) -> MonoTime {
        self.clock.mono()
    }

    /// The app of a window as its system names it, when it does.
    pub(super) fn app_id(&self, window: &WindowInfo) -> Option<String> {
        self.grounding.app_id(reference_to(window)).ok().flatten()
    }

    /// The windows and the screens.
    pub(super) fn list(&self) -> Result<Listing, PlatformError> {
        Ok(self.numbered(self.windows()?))
    }

    /// An open window whose inside may be read.
    pub(super) fn readable(&self, hwnd: i64) -> Result<WindowInfo, Failure> {
        let window = self.windows()?.into_iter().find(|window| window.hwnd == hwnd);
        let window = window.ok_or(Failure::NoWindow(hwnd))?;
        if let Some(refusal) = self.protects(&window) {
            Err(refusal.into())
        } else if window.is_cloaked {
            Err(Failure::Hidden)
        } else {
            Ok(window)
        }
    }

    /// Why nobody looks into a window, if so.
    pub(super) fn protects(&self, window: &WindowInfo) -> Option<Refusal> {
        self.guard.protects(window)
    }

    /// Whether something may be done to a window right now ([`Guard::check`]).
    pub(super) fn check(&self, event: &Event<'_>) -> Result<(), Refusal> {
        self.guard.check(event)
    }

    /// What the system says of a presentation.
    pub(super) fn presentation(&self) -> Result<PresentationState, PlatformError> {
        self.grounding.presentation_state()
    }

    /// Whether another app uses the microphone, as in a call.
    pub(super) fn is_in_call(&self) -> Result<bool, PlatformError> {
        self.grounding.mic_in_use_elsewhere()
    }

    /// Asks the app of a window something, unless it did not answer a moment ago. It has
    /// `patience` for that.
    pub(super) fn ask<T>(
        &self,
        window: WindowRef,
        patience: Deadline,
        ask: impl FnOnce(Deadline) -> Result<T, PlatformError>,
    ) -> Result<T, Failure> {
        Ok(self.put(window, patience, ask)??)
    }

    /// The same for what may change something: its own error tells whether it can have done so.
    pub(super) fn put<T>(
        &self,
        window: WindowRef,
        patience: Deadline,
        ask: impl FnOnce(Deadline) -> Result<T, PlatformError>,
    ) -> Result<Result<T, PlatformError>, Failure> {
        // Which of an app's threads answers for a window is only known to the backend.
        let app = App { process: window.pid, thread: window.pid };
        if patience == QUICK {
            lock(&self.hangs).check(app, false, self.now())?;
            return Ok(ask(patience));
        }
        lock(&self.hangs).admit(app, false, self.now())?;
        let answer = ask(patience);
        // The backend does not say yet which worker still waits.
        let is_late = matches!(answer, Err(PlatformError::DeadlineExceeded { .. }));
        let ended = if is_late { Ended::GaveUp } else { Ended::Answered };
        lock(&self.hangs).ended(app, ended, self.now());
        Ok(answer)
    }

    /// The number of a look: that of the look before it when the two say the same, and otherwise
    /// the next one.
    pub(super) fn number(&self, look: &Look) -> u64 {
        let (number, last) = &mut *lock(&self.last);
        if let Some(last) = last {
            last.state.captured_at = look.state.captured_at;
        }
        if last.as_ref() != Some(look) {
            *number += 1;
            *last = Some(look.clone());
        }
        *number
    }

    /// What the user is looking at, read after `at`.
    pub(super) fn look(&self, at: WallTime) -> Result<Look, PlatformError> {
        let (windows, Inside { focus, marked: found }) = self.settled(QUICK)?;
        let Listing { windows, monitors } = self.numbered(windows);
        let presentation = self.presentation().map_err(Gap::from);
        let mic = self.is_in_call().map_err(Gap::from);
        let mut gaps = Gaps::default();
        let monitors = gaps.fill(Field::Monitors, monitors);
        let focused_element = gaps.fill(Field::FocusedElement, focus);
        let found = gaps.fill(Field::Selection, found);
        let marked = found.and_then(|found| marked(found.text.get(), &self.redactor));
        let is_partial = marked.as_ref().is_some_and(|marked| marked.partial);
        let state = DesktopState {
            captured_at: at,
            monitors,
            foreground: front(&windows).map(reference_to),
            windows,
            focused_element,
            selection: marked.and_then(|marked| marked.selection),
            // Only reports tell the caret and what the user referred to, and nobody takes them yet.
            caret: gaps.fill(Field::Caret, Err(Gap::Unasked)),
            recent_references: Vec::new(),
            presentation: gaps.fill(Field::Presentation, presentation),
            mic_in_use_elsewhere: gaps.fill(Field::MicInUseElsewhere, mic),
            now_playing: None,
            degraded: Vec::new(),
        };
        let state = DesktopState { degraded: gaps.fields, ..state };
        Ok(Look { state, is_partial, refusal: gaps.refusal })
    }

    /// The windows, with what is inside the one in front at the same moment. Its app has
    /// `patience` for each question.
    pub(super) fn settled(
        &self,
        patience: Deadline,
    ) -> Result<(Vec<WindowInfo>, Inside), PlatformError> {
        let mut gap = Gap::Unsettled;
        for _ in 0..ROUNDS {
            let before = self.windows()?;
            let inside = self.inside(&before, patience);
            if let Err(Gap::Unasked | Gap::Failed(_)) = inside.focus {
                return Ok((before, inside));
            }
            let windows = self.windows()?;
            if inside.focus.is_ok()
                && page(&before) == page(&windows)
                && self.focus(&windows, patience) == inside.focus
            {
                return Ok((windows, inside));
            }
            gap = inside.focus.err().unwrap_or(Gap::Unsettled);
        }
        Ok((self.windows()?, Inside { focus: Err(gap.clone()), marked: Err(gap) }))
    }

    fn inside(&self, windows: &[WindowInfo], patience: Deadline) -> Inside {
        let focus = self.focus(windows, patience);
        let marked = match (&focus, self.open_front(windows)) {
            (Ok(Some(element)), _) if element.is_password => Err(Gap::Unasked),
            (Ok(Some(_)), Some(front)) => {
                let ask = |patience| self.grounding.selection(false, patience);
                self.ask(reference_to(front), patience, ask).map_err(Gap::from)
            }
            (Ok(_), _) => Ok(None),
            (Err(gap), _) => Err(gap.clone()),
        };
        Inside { focus, marked }
    }

    /// What has the focus in the window in front. What has it elsewhere got it since, or is in a
    /// panel or a window that nobody listed.
    fn focus(
        &self,
        windows: &[WindowInfo],
        patience: Deadline,
    ) -> Result<Option<ElementInfo>, Gap> {
        let front = reference_to(self.open_front(windows).ok_or(Gap::Unasked)?);
        let ask = |patience| self.grounding.focused_element(patience);
        let focus = self.ask(front, patience, ask)?;
        let is_inside = |element: &ElementInfo| element.window == front;
        if focus.as_ref().is_none_or(is_inside) { Ok(focus) } else { Err(Gap::Elsewhere) }
    }

    /// The window in front, when it is one that may be looked into.
    fn open_front<'a>(&self, windows: &'a [WindowInfo]) -> Option<&'a WindowInfo> {
        front(windows).filter(|front| self.protects(front).is_none())
    }

    /// The windows front to back, and of a private one only its app and its place.
    pub(super) fn windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        let mut windows = self.grounding.windows(true)?;
        windows.sort_by_key(|window| window.z_order);
        for window in &mut windows {
            window.is_private = self.guard.is_private(window);
            if window.is_private {
                window.title = Untrusted::new(String::new());
                window.url_host = None;
            }
        }
        Ok(windows)
    }

    fn numbered(&self, mut windows: Vec<WindowInfo>) -> Listing {
        let monitors = self.note_screens(&mut windows);
        Listing { windows, monitors }
    }

    /// Gives the windows Eileen's numbers of the screens that they are on. A minimized one has none,
    /// because its frame can be anywhere. Nor has one of which the system does not say where it is.
    pub(super) fn note_screens(&self, windows: &mut [WindowInfo]) -> Result<Vec<Monitor>, Gap> {
        let monitors = self.monitors().map_err(Gap::from);
        let known = monitors.as_deref().unwrap_or_default();
        for window in windows {
            let screen = monitor_of(window.frame_rect, known);
            window.monitor_ordinal = screen.filter(|_| !window.is_minimized && has_place(window));
        }
        monitors
    }

    /// The screens with Eileen's numbers.
    pub(super) fn monitors(&self) -> Result<Vec<Monitor>, PlatformError> {
        let monitors = self.grounding.monitors()?;
        let known = &mut *lock(&self.ordinals);
        let (monitors, ordinals) = with_ordinals(monitors, known);
        *known = ordinals;
        Ok(monitors)
    }
}

pub(super) fn front(windows: &[WindowInfo]) -> Option<&WindowInfo> {
    windows.iter().find(|window| window.is_foreground)
}

/// Whether the system says where a window is.
pub(super) fn has_place(window: &WindowInfo) -> bool {
    window.frame_rect != Rect::default()
}

/// What the window in front says that it shows.
fn page(windows: &[WindowInfo]) -> Option<(&str, Option<&Personal<String>>)> {
    front(windows).map(|front| (front.title.get().as_str(), front.url_host.as_ref()))
}
