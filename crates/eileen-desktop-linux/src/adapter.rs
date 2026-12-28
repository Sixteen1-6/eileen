//! [`LinuxDesktop`]: the desktop process's platform traits on Linux over `eileen-dbus-linux`'s
//! [`Bridge`]. `Grounding` is in `src/grounding.rs`, and what refuses for now in `src/refusals.rs`.
//!
//! A listing is one job on the bridge's thread. The job takes the session bus there, asks
//! `org.a11y.Bus` for the accessibility bus, connects to it for itself alone and answers plain
//! data, so that connection is made, used and dropped on the bridge's thread.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE};
use eileen_platform::{Deadline, PlatformError};
use tokio::time::Instant;

use crate::atspi::{Atspi, CALL_TIMEOUT, accessibility_bus};
use crate::input::LinuxInput;
use crate::known::{Known, Listing};
use crate::process::Process;
use crate::toplevel::read_apps;

/// How long a [`LinuxDesktop`] waits. The product takes the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinuxDesktopSettings {
    /// How long a call that takes no `Deadline` may take: [`DEFAULT_DEADLINE`].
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

    /// Every window of every app the registry lists, minimized ones included; errors name `call`.
    ///
    /// The apps have until four fifths of the deadline at most, so that what is known of the silent
    /// ones is still told within it. The processes are named here, on the caller's thread, so the
    /// bridge's thread reads no file.
    pub(crate) fn list(&self, call: &'static str) -> Result<Listing, PlatformError> {
        let LinuxDesktopSettings { deadline, patience } = self.settings;
        let asked = Instant::now();
        let last = asked + deadline.budget() * 4 / 5;
        let apps = self.bridge.call(call, deadline, move |buses| async move {
            let session = buses.session().await?;
            let atspi: Atspi = accessibility_bus(&session, patience).await?;
            Ok(read_apps(&atspi, patience, last).await?)
        })?;
        // A listing is taken in whole or, when a thread panicked in it, in a part that the next one
        // replaces, so a poisoned lock is used as it is.
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.take(asked, apps, Process::of).ok_or(PlatformError::DeadlineExceeded { call })
    }
}
