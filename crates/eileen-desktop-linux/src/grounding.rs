//! `eileen-platform`'s `Grounding` for [`LinuxDesktop`]: the windows and which one is in front, from
//! AT-SPI2. The rest is `PlatformError::Unavailable`, each method's doc saying why.
//!
//! Each error means what the desktop server takes it for (`eileen-desktop`'s `server`):
//! `Unavailable` that there is nothing to ask, so asking again is no use, and `DeadlineExceeded`
//! that an app did not say, so the same call can bring more later. None of them stands for a
//! change that may have been made, since nothing here changes anything.

use eileen_contracts::desktop::{
    DesktopChange, ElementInfo, Monitor, Point, PresentationState, Selection, WindowInfo, WindowRef,
};
use eileen_platform::{Deadline, Grounding, PlatformError, Subscription};

use crate::LinuxDesktop;

const fn unavailable<T>(what: &'static str) -> Result<T, PlatformError> {
    Err(PlatformError::Unavailable { what })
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
        let mut windows = self.list("desktop windows")?.windows;
        windows.retain(|window| include_minimized || !window.is_minimized);
        Ok(windows)
    }

    /// The window that [`Self::windows`] marks as the one in front. It is `DeadlineExceeded` while
    /// nobody knows, because an app did not answer that may have it.
    fn foreground(&self) -> Result<Option<WindowRef>, PlatformError> {
        const CALL: &str = "foreground window";
        let listing = self.list(CALL)?;
        if !listing.front_known {
            return Err(PlatformError::DeadlineExceeded { call: CALL });
        }
        let front = listing.windows.first().filter(|window| window.is_foreground);
        Ok(front.map(|window| WindowRef { hwnd: window.hwnd, pid: window.pid }))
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

    /// Not built yet.
    fn focused_element(&self, _deadline: Deadline) -> Result<Option<ElementInfo>, PlatformError> {
        unavailable("focused element")
    }

    /// Not built yet.
    fn selection(
        &self,
        _allow_clipboard: bool,
        _deadline: Deadline,
    ) -> Result<Option<Selection>, PlatformError> {
        unavailable("selection")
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
