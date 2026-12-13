//! The core process's platform implementations on Linux, as `eileen-shell-win`'s on Windows
//! (BUILD.md sections 2.5, 2.16, 3.3.3 and 3.4; decision D86; docs/LINUX.md sections 4 and 5).
//!
//! # Owns
//!
//! - The machine's facts, load and memory: the processor and its core classes, memory totals, GPUs
//!   and NPUs, the data folder's volume ([`default_data_dir`]), the OS, power and monitors, read
//!   under a [`SysRoot`] in the shapes of [`facts`]; the power facts over D-Bus ([`LinuxPower`])
//!   with a stream of their changes ([`PowerChanges`]), which [`LinuxMachineProbe`] does not use
//!   yet; the local time zone's offsets from `/etc/localtime` ([`zone`]); and `SystemMemory` for
//!   [`LinuxSystemMemory`]: available memory, commit headroom under Linux's overcommit policy,
//!   the major-fault paging rate and the largest process outside Eileen's tree.
//! - `PathProbe` for [`LinuxPathProbe`]: paths as Linux writes them (absolute, from `/`), where
//!   the trait's docs say Windows', walked from `/` one component at a time, with the mount rules
//!   of `/proc/self/mountinfo` and a file's names across the mounts of its file system.
//! - `ShellHost` for [`LinuxShell`], whose D-Bus calls run on `eileen-dbus-linux`'s `Bridge`, and
//!   the trait's clients: the XDG autostart entry ([`set_run_at_sign_in`]), the lock state over
//!   logind ([`SessionLock`]), keeping the session awake ([`LinuxPowerRequest`]), toasts
//!   ([`Notifier`], [`NotificationEvents`]), global shortcuts from the `GlobalShortcuts` portal
//!   ([`ShortcutsSession`], [`ShortcutEvents`], [`trigger_of_chord`]) and the tray's item and
//!   menu ([`TraySettings`]).
//!
//! # Does not own
//!
//! - The traits (`eileen-platform`, WP0) and the facts' final home, `eileen-contracts::machine`,
//!   for which `MachineProbe`'s implementation waits and which [`facts`] will then re-export.
//! - The plan that reads the facts (`eileen_core::fit`, WP1); the runtime's sampler and path
//!   classifier (WP2); the build guard's memory readings (WP0); the audio endpoints.
//! - D-Bus plumbing and bounded reads: [`DbusError`] (re-exported), the buses and the bridge, name
//!   owners, portal requests, the stream helpers and `bounded` are `eileen-dbus-linux`'s.
//!
//! # Invariants
//!
//! - Linux only: the crate is `cfg(target_os = "linux")` and compiles to an empty library
//!   elsewhere, as the `-win` crates do off Windows.
//! - It changes nothing it is not asked to: it writes only Eileen's autostart entry, asks the
//!   session to lock only in [`SessionLock::lock_workstation`], keeps it awake no longer than a
//!   [`LinuxPowerRequest`] and the connections it was given, shows a toast only in
//!   [`Notifier::notify`], binds shortcuts only in [`ShortcutsSession::bind`] and shows the tray
//!   only from `set_tray`. It starts no process itself (a call may let the bus start a service),
//!   never needs elevation, and the path probe opens what it is asked about only with `O_PATH`.
//! - An unreadable fact is named in `degraded`, left at its unknown value, never a real zero. No
//!   entry or error holds a user's or a fixture's path, only the fixed system file it names.
//! - It never reads a serial-number file, user names or accounts, and never keeps the machine's
//!   name (the path probe compares hosts with it) or a unit's id: of NVIDIA's information file
//!   only the `Model` line is kept, and PCI ids are used to look names up, not kept. Over D-Bus
//!   each property is read alone, never with `GetAll`, so no device's serial number is fetched.
//!
//! # Boundaries
//!
//! - May depend on `eileen-platform`, `eileen-contracts` (text wrappers, `Toast`, `WallTime`),
//!   `eileen-dbus-linux` (D-Bus, the bridge, bounded reads), `eileen-stdx` (the clock), `zbus`,
//!   `tokio` (the portal's deadline, the holder tasks), `rustix` (`statvfs`, open flags, `openat2`,
//!   `statx`, `readlinkat`) and `thiserror`. Only Linux's composition root and the fuzz workspace
//!   may use it. No wire types.
//!
//! # Testing
//!
//! - Fast command: `cargo nextest run -p eileen-shell-linux`.
//! - Layers: unit and property tests of each parser and rule, tzdata's zone files among them
//!   (`tests/fixtures/zoneinfo/`); the fuzz targets of `fuzz_entry`, whose seed corpora replay as
//!   tests; six fixture machines in `tests/fixtures/`, live tests of this machine, and the
//!   autostart entry, the zone and the path probe (with recorded `mountinfo`) over real trees a
//!   guard removes. D-Bus clients run against fakes on `eileen-dbus-linux`'s private bus (feature
//!   `private-bus`, tests only) in tokio's paused time, [`LinuxShell`] on them over
//!   `Bridge::on_private_bus`, and both on the desktop lane's real buses (`tests/session/`).
//! - A bug here starts as a machine panel line or spoken hour the PC does not explain, a call the
//!   desktop does not honour, or a path classified under a name the kernel does not give it.
//!
//! # Traps
//!
//! - Each module's doc keeps its traps (`host`'s for `ShellHost`, `paths`'s for the probe).
//!
//! # Logs and tracing
//!
//! - None yet. A keep-awake holder that missed and a refused path's reason are the first things a
//!   span should carry.
//!
//! # Do not change without a decision record
//!
//! - Which source each fact comes from (docs/LINUX.md section 4) and how the core classes are
//!   numbered (higher means faster, as Windows' efficiency classes are).

#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]

mod adapters;
mod autostart;
mod cpu;
mod disk;
mod error;
pub mod facts;
#[doc(hidden)]
pub mod fuzz_entry;
mod host;
mod keep_awake;
mod load;
mod memory;
mod monitors;
mod notifications;
mod os;
mod paths;
mod pci;
mod power;
mod pressure;
mod probe;
mod root;
mod session_lock;
mod shortcuts;
mod tray;
mod upower;
pub mod zone;

pub use autostart::{default_autostart_dir, set_run_at_sign_in};
pub use disk::{Volume, read_volume};
pub use eileen_dbus_linux::DbusError;
pub use error::{AutostartError, ReadError};
pub use host::{
    BoundHotkey, CONSENT_WAIT, LinuxShell, LinuxShellEvent, LinuxShellSettings, RELEASE_WAIT,
    SETTLE, ShortcutId, ShortcutNames,
};
pub use keep_awake::{DesktopHolder, LinuxPowerRequest};
pub use notifications::{
    NotificationCapabilities, NotificationCloseReason, NotificationEvent, NotificationEvents,
    NotificationId, NotificationServer, NotificationServerInfo, Notifier, NotifierSettings,
};
pub use paths::LinuxPathProbe;
pub use pressure::{LinuxSystemMemory, MIN_RATE_INTERVAL_MS};
pub use probe::{LinuxMachineProbe, default_data_dir};
pub use root::SysRoot;
pub use session_lock::SessionLock;
pub use shortcuts::{
    BoundShortcut, Shortcut, ShortcutEvent, ShortcutEvents, ShortcutsSession, trigger_of_chord,
    trigger_of_key,
};
pub use tray::TraySettings;
pub use upower::{LinuxPower, PowerChanges, PowerDaemon, PowerReading};
