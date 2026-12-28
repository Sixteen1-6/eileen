//! `eileen-platform`'s `Grounding` for [`LinuxDesktop`]: the windows, which one is in front, what has
//! the focus in it and what is marked there, from AT-SPI2. The rest is `PlatformError::Unavailable`,
//! each method's doc saying why.
//!
//! Each error means what the desktop server takes it for (`eileen-desktop`'s `server`):
//! `Unavailable` that there is nothing to ask, so asking again is no use, and `DeadlineExceeded`
//! that an app did not say, so the same call can bring more later. `Refused` is for a field that
//! hides its text, and `NotFound` for a window or an element that went while it was read. None of
//! them stands for a change that may have been made, since nothing here changes anything.

use eileen_contracts::desktop::{
    DesktopChange, ElementInfo, Monitor, Point, PresentationState, Rect, Selection,
    SelectionSource, WindowInfo, WindowRef,
};
use eileen_platform::{Deadline, Grounding, PlatformError, Subscription, TreeLimits};
use tokio::time::Instant;

use crate::LinuxDesktop;
use crate::atspi::{Element, FOCUS, ObjectRef};
use crate::controls::{control_type, patterns};

/// What errors of the marked text's calls name.
const SELECTION: &str = "marked text";
/// The most characters of the marked text, as `Selection::text` has it.
const SELECTION_CHARS: usize = 4_000;
/// How much of a window is read to find what has the focus. A page nests its elements deeply.
const FOCUS_LIMITS: TreeLimits = TreeLimits { max_depth: 64, max_nodes: 2_000 };

const fn unavailable<T>(what: &'static str) -> Result<T, PlatformError> {
    Err(PlatformError::Unavailable { what })
}

/// `element` as the shared rules know it, in `window`, with `also` as one more of its patterns.
pub(crate) fn element_info(
    element: Element,
    window: WindowRef,
    also: Option<&'static str>,
) -> ElementInfo {
    let Element { accessible, id, is_password, presses, unproven: _ } = element;
    let mut patterns = [presses, patterns(&accessible)].concat();
    patterns.extend(also.filter(|also| !patterns.contains(also)));
    ElementInfo {
        control_type: control_type(&accessible).to_owned(),
        patterns: patterns.into_iter().map(str::to_owned).collect(),
        is_password,
        automation_id: id,
        name: accessible.name,
        rect: Rect::default(),
        window,
    }
}

impl Grounding for LinuxDesktop {
    /// Each app's windows: the one in front, then the rest in the registry's order, which says
    /// nothing of what covers what, since GNOME tells no program that. An app is asked anew each
    /// time, all side by side.
    ///
    /// - `hwnd` fits 53 bits, and is the same in every process for as long as the window is there.
    /// - `process` is the file name of the app's executable. It is empty where the process is not the
    ///   app itself: every Flatpak app is on the bus through `xdg-dbus-proxy`, and some run in
    ///   `python3`, `gjs`, `node`, `java`, `perl` or `ruby`.
    /// - `frame_rect` is empty. A Wayland desktop tells a program no window's place, and GTK 4 answers
    ///   0,0 for it, so a size alone would be read as a window in the corner of the screen.
    /// - `is_private` is true for a browser's window until its title shows that it is an ordinary
    ///   one, which only Firefox's, Chrome's and Chromium's can, and for one whose app is not known.
    /// - `is_minimized` is true only where the toolkit says so. GTK does not on Wayland, which tells
    ///   an app nothing of it, so such a window is listed as any other.
    /// - `title` is empty for a GTK 4 window whose title may be of another object's text
    ///   (`src/atspi/element.rs`).
    /// - `is_cloaked` is never true, `url_host` and `exe_version` are `None`: nothing says.
    ///
    /// An app that does not answer in time is listed as it was, with empty titles, and then nobody
    /// knows which window is in front, so none is marked so. When it has not answered since this
    /// began, nobody knows what windows it has, and the call is `DeadlineExceeded`: a list without
    /// them would say that they have closed. GNOME Shell's own stage is not listed, and while that has
    /// the keyboard no window is in front. Nor are the title bars that `mutter-x11-frames` draws
    /// around X11 apps' windows. An app whose tree is not on the bus is not listed either:
    /// Qt, Chromium, Electron and Firefox wait for the person to turn accessibility on.
    fn windows(&self, include_minimized: bool) -> Result<Vec<WindowInfo>, PlatformError> {
        let mut windows = self.list("desktop windows", self.deadline())?.windows;
        windows.retain(|window| include_minimized || !window.is_minimized);
        Ok(windows)
    }

    /// The window that [`Self::windows`] marks as the one in front. It is `DeadlineExceeded` while
    /// nobody knows, because an app did not answer that may have it.
    fn foreground(&self) -> Result<Option<WindowRef>, PlatformError> {
        let front = self.front("foreground window", self.deadline())?;
        Ok(front.map(|(_, window)| WindowRef { hwnd: window.hwnd, pid: window.pid }))
    }

    /// Nobody could say which screen a window is on, whose place is not known.
    fn monitors(&self) -> Result<Vec<Monitor>, PlatformError> {
        unavailable("monitors")
    }

    /// GNOME gives a program no point on the screen to start from.
    fn window_from_point(&self, _p: Point) -> Result<Option<WindowRef>, PlatformError> {
        unavailable("window under a point")
    }

    /// As [`Self::window_from_point`].
    fn element_from_point(
        &self,
        _p: Point,
        _deadline: Deadline,
    ) -> Result<Option<ElementInfo>, PlatformError> {
        unavailable("element under a point")
    }

    /// The element with the focus in the window in front, as
    /// [`Atspi::focused`](crate::Atspi::focused) finds it.
    ///
    /// - `None` when no window is in front, which is so while GNOME Shell has the keyboard, and when
    ///   nothing in that window has the focus. Where nobody knows, it is an error.
    /// - It is told as [`Automation::tree`](eileen_platform::Automation::tree) tells it, by UI
    ///   Automation's names (`src/controls.rs`).
    /// - `rect` is empty, as a window's is. The app can say where the element is in its window, but
    ///   that would be read as a place on the screen.
    /// - `is_password` is true too for a field that does not say whether it hides its text, and false
    ///   for an empty one without the role, as [`Atspi::is_password`](crate::Atspi::is_password) says.
    /// - `automation_id` is `AccessibleId`, which a page sets as it likes in a browser.
    fn focused_element(&self, deadline: Deadline) -> Result<Option<ElementInfo>, PlatformError> {
        let ends = self.ends(deadline);
        let Some((window, WindowInfo { hwnd, pid, .. })) = self.front(FOCUS, deadline)? else {
            return Ok(None);
        };
        self.ask(FOCUS, ends, move |atspi| async move {
            let Some(element) = atspi.focused(&window, FOCUS_LIMITS).await? else {
                return Ok(None);
            };
            let element = atspi.element_alone(element, ends).await?;
            Ok(Some(element_info(element, WindowRef { hwnd, pid }, None)))
        })
    }

    /// What is marked in the element with the focus, at most 4,000 characters.
    ///
    /// It is told only when the same window is in front before and after it is read, and that window
    /// is no private one either time: the user may have been in another one for a moment, and the
    /// answer does not say whose text it is. Otherwise it is `None`, as it is when nothing is marked.
    /// Which other windows are left alone is for the desktop server to say, and it does not ask then.
    ///
    /// - An element that does not serve AT-SPI's `Text` is `Unavailable`: it may show marked text that
    ///   it has no way to tell. A field that hides its text, or does not say whether it does, is
    ///   `Refused` before it is asked what is marked.
    /// - The clipboard is not read, since it does not say whether what it holds is private. So with
    ///   `allow_clipboard` no marked text is `Unavailable` too.
    fn selection(
        &self,
        allow_clipboard: bool,
        deadline: Deadline,
    ) -> Result<Option<Selection>, PlatformError> {
        let ends = self.ends(deadline);
        let front = || -> Result<Option<ObjectRef>, PlatformError> {
            let left = ends.saturating_duration_since(Instant::now());
            let front = self.front(SELECTION, Deadline::after(left))?;
            Ok(front.filter(|(_, window)| !window.is_private).map(|(object, _)| object))
        };
        let mut marked = None;
        if let Some(window) = front()? {
            let at = window.clone();
            let read = self.ask(SELECTION, ends, move |atspi| async move {
                match atspi.focused(&at, FOCUS_LIMITS).await? {
                    Some(element) => atspi.selection(&element, SELECTION_CHARS).await,
                    None => Ok(None),
                }
            })?;
            if read.is_some() && front()? == Some(window) {
                marked = read;
            }
        }
        if marked.is_none() && allow_clipboard {
            return unavailable("the clipboard");
        }
        Ok(marked.map(|text| Selection { text, source: SelectionSource::TextPattern }))
    }

    /// GNOME tells a program neither whether a window fills the screen nor whether somebody
    /// presents. To say that nobody does would let others than the user get in their way.
    fn presentation_state(&self) -> Result<PresentationState, PlatformError> {
        unavailable("presentation state")
    }

    /// The audio server knows who records, and Eileen's client of it does not ask for that list.
    fn mic_in_use_elsewhere(&self) -> Result<bool, PlatformError> {
        unavailable("microphone use elsewhere")
    }

    /// The desktop server asks anew at each call and follows nothing.
    fn subscribe(
        &self,
        _sink: Box<dyn Fn(DesktopChange) + Send + Sync>,
    ) -> Result<Subscription, PlatformError> {
        unavailable("desktop changes")
    }
}
