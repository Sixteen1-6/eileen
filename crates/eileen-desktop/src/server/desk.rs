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
//!   asks what has the focus or what is marked while it is known to be in front, and what a question
//!   brings while the user turns to one does not count. Nor does anybody ask what is marked in a
//!   password field.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::desktop::{DesktopState, ElementInfo, Monitor, Selection, WindowInfo};
use eileen_contracts::ids::{Personal, Untrusted, WallTime};
use eileen_platform::{Deadline, Grounding, PlatformError};

use super::{Failure, lock};
use crate::guard::Guard;
use crate::placement::{Ordinals, monitor_of, with_ordinals};
use crate::selection::marked;
use crate::state::{Field, reference_to};

/// How long the app in front has for each question of a look. It is short, because the user is
/// waiting.
const QUICK: Deadline = Deadline::after(Duration::from_millis(500));

/// How long it has when the call is about the marked text alone. Three questions in a row still
/// leave the time to say which one had no answer.
pub(super) const PATIENT: Deadline = Deadline::after(Duration::from_secs(2));

/// How often a look asks what is inside the window in front, when that keeps changing.
pub(super) const ROUNDS: usize = 3;

/// The desktop, for every call.
pub(super) struct Desk {
    grounding: Arc<dyn Grounding>,
    guard: Guard,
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
    /// Nobody asked for it: it is private, or no window is in front.
    Unasked,
    /// It changed each time that it was read.
    Unsettled,
    /// The platform could not say.
    Platform(PlatformError),
}

impl From<PlatformError> for Gap {
    fn from(error: PlatformError) -> Self {
        Self::Platform(error)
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
            if let Gap::Platform(refusal @ PlatformError::Refused { .. }) = gap {
                self.refusal.get_or_insert(refusal);
            }
            T::default()
        })
    }
}

impl Desk {
    /// Looks are counted from `first`.
    pub(super) fn new(grounding: Arc<dyn Grounding>, guard: Guard, first: u32) -> Self {
        let last = Mutex::new((first.into(), None));
        Self { grounding, guard, ordinals: Mutex::default(), last }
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
        if let Some(refusal) = self.guard.protects(&window) {
            Err(refusal.into())
        } else if window.is_cloaked {
            Err(Failure::Hidden)
        } else {
            Ok(window)
        }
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
        let presentation = self.grounding.presentation_state().map_err(Gap::from);
        let mic = self.grounding.mic_in_use_elsewhere().map_err(Gap::from);
        let mut gaps = Gaps::default();
        let monitors = gaps.fill(Field::Monitors, monitors);
        let focused_element = gaps.fill(Field::FocusedElement, focus);
        let found = gaps.fill(Field::Selection, found);
        let marked = found.and_then(|found| marked(found.text.get()));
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
        for _ in 0..ROUNDS {
            let before = self.windows()?;
            let inside = self.inside(&before, patience);
            if let Err(Gap::Unasked | Gap::Platform(_)) = inside.focus {
                return Ok((before, inside));
            }
            let windows = self.windows()?;
            if inside.focus.is_ok()
                && page(&before) == page(&windows)
                && self.focus(&windows, patience) == inside.focus
            {
                return Ok((windows, inside));
            }
        }
        let inside = Inside { focus: Err(Gap::Unsettled), marked: Err(Gap::Unsettled) };
        Ok((self.windows()?, inside))
    }

    fn inside(&self, windows: &[WindowInfo], patience: Deadline) -> Inside {
        let focus = self.focus(windows, patience);
        let marked = match &focus {
            Ok(None) => Ok(None),
            Ok(Some(element)) if element.is_password => Err(Gap::Unasked),
            Ok(Some(_)) => self.grounding.selection(false, patience).map_err(Gap::from),
            Err(gap) => Err(gap.clone()),
        };
        Inside { focus, marked }
    }

    /// What has the focus in the window in front. What has it elsewhere got it since, or is in a
    /// window that nobody listed.
    fn focus(
        &self,
        windows: &[WindowInfo],
        patience: Deadline,
    ) -> Result<Option<ElementInfo>, Gap> {
        let front = front(windows).filter(|front| !front.is_private).ok_or(Gap::Unasked)?;
        let focus = self.grounding.focused_element(patience)?;
        let is_inside = |element: &ElementInfo| element.window == reference_to(front);
        if focus.as_ref().is_none_or(is_inside) { Ok(focus) } else { Err(Gap::Unsettled) }
    }

    /// The windows front to back, and of a private one only its app and its place.
    fn windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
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

    /// The windows with Eileen's numbers of the screens. A minimized one has none, because its frame
    /// can be anywhere.
    fn numbered(&self, mut windows: Vec<WindowInfo>) -> Listing {
        let monitors = self.monitors().map_err(Gap::from);
        let known = monitors.as_deref().unwrap_or_default();
        for window in &mut windows {
            let screen = monitor_of(window.frame_rect, known);
            window.monitor_ordinal = screen.filter(|_| !window.is_minimized);
        }
        Listing { windows, monitors }
    }

    fn monitors(&self) -> Result<Vec<Monitor>, PlatformError> {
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

/// What the window in front says that it shows.
fn page(windows: &[WindowInfo]) -> Option<(&str, Option<&Personal<String>>)> {
    front(windows).map(|front| (front.title.get().as_str(), front.url_host.as_ref()))
}
