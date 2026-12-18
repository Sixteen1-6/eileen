//! [`LinuxInput`]: `eileen-platform`'s `Input` on Linux, through the D-Bus bridge. So far it
//! serves `user_idle_ms`, from GNOME's idle monitor: one `GetIdletime` call to the core monitor of
//! `org.gnome.Mutter.IdleMonitor` on the session bus, the object that counts every input device.
//! Taking the foreground, sending input and restoring answer `Unavailable` (docs/LINUX.md section
//! 4: input is libei through the `RemoteDesktop` portal, in L2).
//!
//! # Traps
//!
//! - Mutter counts input from virtual devices as the user's: what comes through libei, the
//!   `RemoteDesktop` portal or uinput resets the idle time, another app's remote session's input
//!   included, and so would Eileen's own once it sends any. The trait's doc has synthetic input
//!   leave the idle time alone, and its "from Raw Input" is Windows' source, which can tell the
//!   two apart. `wp10/shell-physical-activity` records the cause for the owner (WP10's record,
//!   Findings for other packages, on activity that may come from a virtual device).
//! - Only GNOME serves the monitor. On KDE Plasma, wlroots compositors and weston nothing owns its
//!   name and `user_idle_ms` is `Unavailable`, which `eileen-desktop`'s `Show` counts as unsafe,
//!   as any idle time it cannot read. The desktop lane's session runs weston, so only CI's fake on
//!   the private bus checks this module, never a real monitor.
//! - GNOME Shell keeps some of its own D-Bus interfaces to the callers it allows. Whether GNOME 50
//!   lets any caller on the session bus call `GetIdletime` is not measured: it is to be measured
//!   on a GNOME desktop.

use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE, DbusError};
use eileen_platform::{
    Deadline, ForegroundGuard, ForegroundOutcome, Input, InputEvent, PlatformError, RestoreToken,
    SendOutcome,
};
use zbus::proxy::CacheProperties;

/// What `user_idle_ms` names when it passes its deadline.
const IDLE_TIME: &str = "user idle time";
/// What the idle monitor's errors name: where nothing owns its name, it is not available.
const MONITOR: &str = "GNOME's idle monitor";
/// What `take_foreground` names.
const FOREGROUND: &str = "taking the foreground";
/// What `send` names.
const SYNTHETIC_INPUT: &str = "synthetic input";
/// What `restore` names.
const RESTORE: &str = "restoring the foreground";

/// GNOME's idle monitor: its core monitor, which counts the input of every device, with the one
/// member this module reads.
#[zbus::proxy(
    interface = "org.gnome.Mutter.IdleMonitor",
    default_service = "org.gnome.Mutter.IdleMonitor",
    default_path = "/org/gnome/Mutter/IdleMonitor/Core"
)]
trait IdleMonitor {
    /// The time since the last input event, in milliseconds.
    fn get_idletime(&self) -> zbus::Result<u64>;
}

/// `Input` on Linux, served on a [`Bridge`]: so far the user's idle time, from GNOME's idle
/// monitor (the module's doc says what that time counts).
///
/// - `user_idle_ms` asks the monitor afresh on every call, on the bridge's session bus. The trait
///   takes no `Deadline`, so it waits at most [`DEFAULT_DEADLINE`] unless [`Self::new_within`]
///   gives another. A monitor that does not answer ends at the session connection's method
///   timeout, `DeadlineExceeded` naming "GNOME's idle monitor"; the bridge's own deadline, naming
///   "user idle time", comes first only when `new_within` gives one shorter than that timeout.
///   The monitor answers a `u64`, which saturates at `u32::MAX` (about 49.7 days). Where nothing
///   owns the monitor's name, as on KDE Plasma or weston, the call is `Unavailable` naming
///   "GNOME's idle monitor"; any other failure is its `DbusError`'s `PlatformError` twin, a
///   refused caller `Refused` with "not authorized".
/// - `take_foreground`, `send` and `restore` answer `Unavailable`, each saying why.
#[derive(Debug, Clone)]
pub struct LinuxInput {
    bridge: Bridge,
    /// How long `user_idle_ms` waits for its answer.
    deadline: Deadline,
}

impl LinuxInput {
    /// Input on `bridge`'s session bus, `user_idle_ms` waiting at most [`DEFAULT_DEADLINE`].
    #[must_use]
    pub const fn new(bridge: Bridge) -> Self {
        Self::new_within(bridge, DEFAULT_DEADLINE)
    }

    /// Input on `bridge`'s session bus, `user_idle_ms` waiting at most `deadline` instead: for a
    /// caller that needs an answer sooner, such as a test that holds a call past its deadline.
    #[must_use]
    pub const fn new_within(bridge: Bridge, deadline: Deadline) -> Self {
        Self { bridge, deadline }
    }
}

impl Input for LinuxInput {
    fn user_idle_ms(&self) -> Result<u32, PlatformError> {
        let idle = self.bridge.call(IDLE_TIME, self.deadline, |buses| async move {
            Ok(idle_time(&buses.session().await?).await?)
        })?;
        Ok(u32::try_from(idle).unwrap_or(u32::MAX))
    }

    /// `Unavailable`: Wayland gives a client no way to bring another client's window to the front.
    fn take_foreground(&self, _hwnd: i64) -> Result<ForegroundOutcome, PlatformError> {
        Err(PlatformError::Unavailable { what: FOREGROUND })
    }

    /// `Unavailable` until L2: synthetic input goes through libei on the socket that the
    /// `RemoteDesktop` portal's `ConnectToEIS` hands over, and `reis`, a libei client in Rust, is
    /// not pinned in BUILD.md section 4.1.
    fn send(
        &self,
        _hwnd: i64,
        _events: &[InputEvent],
        _guard: ForegroundGuard,
    ) -> Result<SendOutcome, PlatformError> {
        Err(PlatformError::Unavailable { what: SYNTHETIC_INPUT })
    }

    /// `Unavailable`: it puts back what `take_foreground` and `send` change, and neither is
    /// served.
    fn restore(&self, _token: RestoreToken, _cursor_if_unmoved: bool) -> Result<(), PlatformError> {
        Err(PlatformError::Unavailable { what: RESTORE })
    }
}

/// The core monitor's idle time on `session`, in milliseconds. The proxy keeps no property
/// cache, so building it makes no call and adds no match rule.
async fn idle_time(session: &zbus::Connection) -> Result<u64, DbusError> {
    let monitor = IdleMonitorProxy::builder(session)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(|error| DbusError::from_zbus(MONITOR, &error))?;
    monitor.get_idletime().await.map_err(|error| DbusError::from_zbus(MONITOR, &error))
}
