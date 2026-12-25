//! What is on the desktop, read anew for every call.
//!
//! - **Nothing is remembered.** What is told is what this look read, and what it could not read is
//!   named. The system's reports would miss some of it: an app that crashes closes its windows
//!   without one, and a browser sends none when the focus moves inside a page.
//! - **An answer is one moment.** What is marked does not say where. So it counts only when the
//!   same window with the same title is in front, and the same element has the focus, before it is
//!   read and after.
//! - **A private window keeps its text.** Its title and its page are dropped as they come in. Nobody
//!   asks what has the focus or what is marked while it is known to be in front, and what a question
//!   brings while the user turns to one does not count. Nor does anybody ask what is marked in a
//!   password field.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::desktop::{DesktopState, ElementInfo, Monitor, WindowInfo};
use eileen_contracts::ids::{Personal, Untrusted, WallTime};
use eileen_contracts::tools::desktop::SelectionOutput;
use eileen_platform::{Deadline, Grounding, PlatformError};

use super::lock;
use crate::guard::Guard;
use crate::placement::{Ordinals, monitor_of, with_ordinals};
use crate::selection::marked;
use crate::state::{Field, reference_to};

/// How long the app in front has for each question. It is short, because the user is waiting.
const QUICK: Deadline = Deadline::after(Duration::from_millis(500));

/// How often a look asks what is inside the window in front, when that keeps changing.
pub(super) const ROUNDS: usize = 3;

/// The desktop, for every call.
pub(super) struct Desk {
    grounding: Arc<dyn Grounding>,
    guard: Guard,
    /// The numbers of the screens, which outlast a look.
    ordinals: Mutex<Ordinals>,
}

/// What a look found.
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

/// What has the focus in the window in front, and what is marked there.
type Inside = Result<(Option<ElementInfo>, Result<Option<SelectionOutput>, Gap>), Gap>;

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
    pub(super) fn new(grounding: Arc<dyn Grounding>, guard: Guard) -> Self {
        Self { grounding, guard, ordinals: Mutex::default() }
    }

    /// The app of a window as its system names it, when it does.
    pub(super) fn app_id(&self, window: &WindowInfo) -> Option<String> {
        self.grounding.app_id(reference_to(window)).ok().flatten()
    }

    /// The windows and the screens.
    pub(super) fn list(&self) -> Result<Listing, PlatformError> {
        Ok(self.numbered(self.windows()?))
    }

    /// What the user is looking at, read after `at`.
    pub(super) fn look(&self, at: WallTime) -> Result<Look, PlatformError> {
        let (windows, inside) = self.settled()?;
        let Listing { windows, monitors } = self.numbered(windows);
        let (focus, marked) = match inside {
            Ok((focus, marked)) => (Ok(focus), marked),
            Err(gap) => (Err(gap.clone()), Err(gap)),
        };
        let presentation = self.grounding.presentation_state().map_err(Gap::from);
        let mic = self.grounding.mic_in_use_elsewhere().map_err(Gap::from);
        let mut gaps = Gaps::default();
        let monitors = gaps.fill(Field::Monitors, monitors);
        let focused_element = gaps.fill(Field::FocusedElement, focus);
        let marked = gaps.fill(Field::Selection, marked);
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

    /// The windows, with what is inside the one in front at the same moment.
    fn settled(&self) -> Result<(Vec<WindowInfo>, Inside), PlatformError> {
        for _ in 0..ROUNDS {
            let before = self.windows()?;
            let inside = self.inside(&before);
            if let Err(Gap::Unasked | Gap::Platform(_)) = inside {
                return Ok((before, inside));
            }
            let windows = self.windows()?;
            if let Ok((focus, _)) = &inside
                && page(&before) == page(&windows)
                && self.focus(&windows).as_ref() == Ok(focus)
            {
                return Ok((windows, inside));
            }
        }
        Ok((self.windows()?, Err(Gap::Unsettled)))
    }

    fn inside(&self, windows: &[WindowInfo]) -> Inside {
        let focus = self.focus(windows)?;
        let marked = match &focus {
            None => Ok(None),
            Some(element) if element.is_password => Err(Gap::Unasked),
            Some(_) => self.marked(),
        };
        Ok((focus, marked))
    }

    /// What has the focus in the window in front. What has it elsewhere got it since, or is in a
    /// window that nobody listed.
    fn focus(&self, windows: &[WindowInfo]) -> Result<Option<ElementInfo>, Gap> {
        let front = front(windows).filter(|front| !front.is_private).ok_or(Gap::Unasked)?;
        let focus = self.grounding.focused_element(QUICK)?;
        let is_inside = |element: &ElementInfo| element.window == reference_to(front);
        if focus.as_ref().is_none_or(is_inside) { Ok(focus) } else { Err(Gap::Unsettled) }
    }

    fn marked(&self) -> Result<Option<SelectionOutput>, Gap> {
        Ok(self.grounding.selection(false, QUICK)?.and_then(|found| marked(found.text.get())))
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

fn front(windows: &[WindowInfo]) -> Option<&WindowInfo> {
    windows.iter().find(|window| window.is_foreground)
}

/// What the window in front says that it shows.
fn page(windows: &[WindowInfo]) -> Option<(&str, Option<&Personal<String>>)> {
    front(windows).map(|front| (front.title.get().as_str(), front.url_host.as_ref()))
}
