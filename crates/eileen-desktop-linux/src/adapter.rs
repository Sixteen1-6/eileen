//! [`LinuxDesktop`]: the desktop process's platform traits on Linux over `eileen-dbus-linux`'s
//! [`Bridge`]. `Grounding` is in `src/grounding.rs`, `Automation` in `src/automation.rs`, and what
//! refuses for now in `src/refusals.rs`.
//!
//! Each question is one job on the bridge's thread. The job takes the session bus there, asks
//! `org.a11y.Bus` for the accessibility bus, connects to it for itself alone and answers plain
//! data, so that connection is made, used and dropped on the bridge's thread.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use eileen_contracts::desktop::WindowInfo;
use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE, DbusError};
use eileen_platform::{Deadline, PlatformError};
use tokio::time::Instant;

use crate::atspi::{Atspi, CALL_TIMEOUT, ObjectRef, accessibility_bus};
use crate::input::LinuxInput;
use crate::known::{Known, Listing, Place};
use crate::process::Process;
use crate::toplevel::read_apps;

/// How long a [`LinuxDesktop`] waits. The product takes the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinuxDesktopSettings {
    /// How long a call that takes no `Deadline` may take, and the longest that one that takes one
    /// uses: [`DEFAULT_DEADLINE`].
    pub deadline: Deadline,
    /// How long each app has for all it is asked in a listing, and each call on the accessibility
    /// bus: [`CALL_TIMEOUT`].
    pub patience: Duration,
}

impl Default for LinuxDesktopSettings {
    fn default() -> Self {
        Self { deadline: DEFAULT_DEADLINE, patience: CALL_TIMEOUT }
    }
}

/// The desktop of the session that this process is in, and its idle time, on one bridge of their own.
/// Nothing is asked and no bus connected before the first call.
///
/// # Errors
///
/// Those of [`Bridge::start`], whose thread did not start.
pub fn system() -> Result<(LinuxDesktop, LinuxInput), PlatformError> {
    let bridge = Bridge::start()?;
    let input = LinuxInput::new(bridge.clone());
    Ok((LinuxDesktop::new(bridge, LinuxDesktopSettings::default()), input))
}

/// The desktop process's traits on Linux.
#[derive(Debug)]
pub struct LinuxDesktop {
    bridge: Bridge,
    settings: LinuxDesktopSettings,
    known: Mutex<Known>,
}

impl LinuxDesktop {
    /// A desktop on `bridge`, a clone of the process's one bridge. It calls nothing yet.
    #[must_use]
    pub fn new(bridge: Bridge, settings: LinuxDesktopSettings) -> Self {
        Self { bridge, settings, known: Mutex::default() }
    }

    /// When a call that begins now and has `deadline` ends.
    pub(crate) fn ends(&self, deadline: Deadline) -> Instant {
        Instant::now() + deadline.budget().min(self.settings.deadline.budget())
    }

    /// Asks the accessibility bus `question`, until `ends`; errors of a late answer name `call`.
    pub(crate) fn ask<T, F, Fut>(
        &self,
        call: &'static str,
        ends: Instant,
        question: F,
    ) -> Result<T, PlatformError>
    where
        T: Send + 'static,
        F: FnOnce(Atspi) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, DbusError>> + 'static,
    {
        let patience = self.settings.patience;
        let left = Deadline::after(ends.saturating_duration_since(Instant::now()));
        self.bridge.call(call, left, move |buses| async move {
            let session = buses.session().await?;
            Ok(question(accessibility_bus(&session, patience).await?).await?)
        })
    }

    /// Every window of every app the registry lists, minimized ones included, within `deadline`;
    /// errors name `call`.
    ///
    /// The apps have until four fifths of the deadline at most, so that what is known of the silent
    /// ones is still told within it. The processes are named here, on the caller's thread, so the
    /// bridge's thread reads no file.
    pub(crate) fn list(
        &self,
        call: &'static str,
        deadline: Deadline,
    ) -> Result<Listing, PlatformError> {
        let patience = self.settings.patience;
        let (asked, ends) = (Instant::now(), self.ends(deadline));
        let last = asked + ends.duration_since(asked) * 4 / 5;
        let apps = self
            .ask(call, ends, move |atspi| async move { read_apps(&atspi, patience, last).await })?;
        // A listing is taken in whole or, when a thread panicked in it, in a part that the next one
        // replaces, so a poisoned lock is used as it is.
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.take(asked, apps, Process::of).ok_or(PlatformError::DeadlineExceeded { call })
    }

    /// The window in front, and its object. It is `DeadlineExceeded` while nobody knows, because an
    /// app did not answer that may have it.
    pub(crate) fn front(
        &self,
        call: &'static str,
        deadline: Deadline,
    ) -> Result<Option<(ObjectRef, WindowInfo)>, PlatformError> {
        let Listing { windows, front_known, front } = self.list(call, deadline)?;
        if !front_known {
            return Err(PlatformError::DeadlineExceeded { call });
        }
        Ok(front.zip(windows.into_iter().next()))
    }

    /// Where the window `hwnd` is, from the listings so far or else from a new one, until `ends`.
    /// Whether it is still there, a job asks its app ([`crate::toplevel::still_there`]).
    pub(crate) fn window(
        &self,
        call: &'static str,
        hwnd: i64,
        ends: Instant,
    ) -> Result<Place, PlatformError> {
        let known = || self.known.lock().unwrap_or_else(PoisonError::into_inner).place(hwnd);
        if let Some(place) = known() {
            return Ok(place);
        }
        self.list(call, Deadline::after(ends.saturating_duration_since(Instant::now())))?;
        known().ok_or(PlatformError::NotFound { what: "window" })
    }

    /// How long a call that takes no `Deadline` may take.
    pub(crate) const fn deadline(&self) -> Deadline {
        self.settings.deadline
    }
}
