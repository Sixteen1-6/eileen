//! The core process's platform implementations on Linux, as `eileen-shell-win`'s on Windows
//! (BUILD.md sections 2.5, 2.16, 3.3.3 and 3.4; docs/LINUX.md section 4).
//!
//! # Owns
//!
//! - The machine's facts and load on Linux: the processor and its core classes, memory totals, GPUs
//!   and NPUs, the data folder's volume ([`default_data_dir`]), the OS, power and monitors, read
//!   under a [`SysRoot`] in the shapes of [`facts`] until `eileen-contracts::machine` exists; the
//!   power facts over D-Bus from `UPower` and power-profiles-daemon ([`LinuxPower`]) with a stream
//!   of their changes ([`PowerChanges`]), which [`LinuxMachineProbe`] does not use yet; and the
//!   local time zone's offsets from UTC, from the `TZif` file `/etc/localtime` ([`zone`]).
//! - `eileen-platform`'s `SystemMemory` for [`LinuxSystemMemory`], sampling memory into
//!   `eileen_contracts::jobs::MemoryPressure`: available memory, commit headroom under Linux's
//!   overcommit policy, the major-fault paging rate and the largest process outside Eileen's tree.
//! - `ShellHost` for [`LinuxShell`], whose D-Bus calls run on `eileen-dbus-linux`'s `Bridge`, and
//!   the trait's clients: the XDG autostart entry ([`set_run_at_sign_in`]), the lock state over
//!   logind ([`SessionLock`]), keeping the session awake ([`LinuxPowerRequest`]), toasts
//!   ([`Notifier`], [`NotificationEvents`]), global shortcuts from the `GlobalShortcuts` portal
//!   ([`ShortcutsSession`], [`ShortcutEvents`], [`trigger_of_chord`]) and the tray's item and
//!   menu ([`TraySettings`]); and the shell's [`component`] for `eileen run`, which shows toasts.
//!
//! # Does not own
//!
//! - The traits (`eileen-platform`, WP0) and the facts' final home, `eileen-contracts::machine`,
//!   for which `MachineProbe`'s implementation waits and which [`facts`] will then re-export.
//! - The plan that reads the facts (`eileen_core::fit`, WP1); the runtime's sampler (WP2); the
//!   build guard's own memory readings (WP0); the audio endpoints and execution providers.
//! - D-Bus plumbing: [`DbusError`] (re-exported), the buses and the bridge, name owners, the
//!   portal `Request` and its answered `Close`, and the stream helpers are `eileen-dbus-linux`'s.
//!
//! # Invariants
//!
//! - Linux only: the crate is `cfg(target_os = "linux")` and compiles to an empty library
//!   elsewhere, as the `-win` crates do off Windows.
//! - It changes nothing it is not asked to: it writes only Eileen's autostart entry, asks the
//!   session to lock only in [`SessionLock::lock_workstation`], keeps it awake no longer than a
//!   [`LinuxPowerRequest`] and the connections it was given, shows a toast only in
//!   [`Notifier::notify`], binds shortcuts only in [`ShortcutsSession::bind`] and shows the tray
//!   only from `set_tray`. It starts no process itself (a call may let the bus start a service)
//!   and never needs elevation.
//! - An unreadable fact is named in `degraded`, left at its unknown value, never a real zero. No
//!   entry or error holds a user's or a fixture's path, only the fixed system file it names.
//! - It never reads a serial-number file, the machine's name, user names or accounts, and keeps no
//!   unit's id: only NVIDIA's `Model` line, and PCI ids only to look names up. Over D-Bus each
//!   property is read alone, never with `GetAll`, so no device's serial number is fetched.
//!
//! # Boundaries
//!
//! - May depend on `eileen-platform`, `eileen-contracts` (text wrappers, `Toast`, `WallTime`, the
//!   `Component` port), `eileen-dbus-linux` (the D-Bus helpers, the bridge), `eileen-stdx` (the
//!   clock, named threads), `zbus`, `tokio`, `rustix` (`statvfs`, open flags) and `thiserror`.
//!   Only Linux's composition root and the fuzz workspace may use it. No wire types.
//!
//! # Testing
//!
//! - Fast command: `cargo nextest run -p eileen-shell-linux`.
//! - Layers: unit tests of each parser over the kernel's text formats and tzdata's zone files
//!   (`tests/fixtures/zoneinfo/`, as glibc reads them), and property tests of the CPU lists, the
//!   busy share, the MB conversion, the `os-release` quotes, the hotkey chords and the zone files;
//!   the fuzz targets of `fuzz_entry`, whose seed corpora replay as tests; six fixture machines in
//!   `tests/fixtures/`, live tests of this machine, and files in folders a guard removes. D-Bus
//!   clients run against fakes on `eileen-dbus-linux`'s private bus (feature `private-bus`, tests
//!   only), their deadlines in tokio's paused time, and [`LinuxShell`] and [`component`] on them
//!   over `Bridge::on_private_bus`, and the clients and the shell on real buses (`tests/session/`).
//! - A bug here starts as a machine panel line or a spoken hour that does not match the PC, a plan
//!   class its memory does not explain, or a call the desktop does not honour.
//!
//! # Traps
//!
//! - Each module's doc keeps its traps, `host`'s for the trait calls; D-Bus's are in its crate.
//!
//! # Logs and tracing
//!
//! - None yet: the file reads are short, and neither the clients, the trait implementations nor
//!   the component log. A keep-awake holder that missed is the first thing for a span (`host`).
//!
//! # Do not change without a decision record
//!
//! - Which source each fact comes from (docs/LINUX.md section 4) and how the core classes are
//!   numbered (higher means faster, as Windows' efficiency classes are).

#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]

mod adapters;
mod autostart;
mod component;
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
pub use component::{COMPONENT_STOP_WAIT, ShellConfig, component};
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
