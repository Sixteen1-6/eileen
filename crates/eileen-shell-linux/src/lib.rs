//! The core process's platform implementations on Linux, as `eileen-shell-win`'s on Windows
//! (BUILD.md sections 2.5, 2.16, 3.3.3 and 3.4; decision D86; docs/LINUX.md sections 4 and 5).
//!
//! # Owns
//!
//! - `MachineProbe` for [`LinuxMachineProbe`]: the processor and its core classes, memory totals,
//!   GPUs and NPUs, the data folder's volume ([`default_data_dir`]), the OS, power and monitors,
//!   read under a [`SysRoot`] within the caller's deadline; the load; changes ([`MachineChanges`])
//!   from the power facts over D-Bus ([`LinuxPower`], [`PowerChanges`]) and the kernel's uevents;
//!   the zone's offsets from `/etc/localtime` ([`zone`]); `SystemMemory` for [`LinuxSystemMemory`]:
//!   available memory, commit headroom, major faults and the largest process outside Eileen's tree.
//! - `PathProbe` for [`LinuxPathProbe`]: paths as Linux writes them, walked from `/` under the
//!   mount rules of `mountinfo`, a file's names, a desktop entry's target and a file type's
//!   default application under [`XdgFolders`] (the trait's docs say Windows' forms of each).
//! - `ShellHost` for [`LinuxShell`], `SecretStore` for [`LinuxSecretStore`] (the Secret Service)
//!   and their clients: the XDG autostart entry ([`set_run_at_sign_in`]), logind's lock state
//!   ([`SessionLock`]), keeping the session awake ([`LinuxPowerRequest`]), toasts ([`Notifier`],
//!   [`NotificationEvents`]), the portal's shortcuts ([`ShortcutsSession`], [`ShortcutEvents`],
//!   [`trigger_of_chord`]), GNOME's idle monitor's activity, the tray ([`TraySettings`]);
//!   `eileen run`'s shell [`component()`]: toasts, and the mute hotkey's and tray's mutes;
//!   [`LinuxPlatform`], the root's pieces on one [`Bridge`].
//!
//! # Does not own
//!
//! - The traits (`eileen-platform`, WP0) and the facts' shapes (`eileen-contracts::machine`).
//! - The plan that reads the facts (`eileen_core::fit`, WP1); the runtime's sampler and path
//!   classifier (WP2); the build guard's memory readings (WP0); the audio endpoints.
//! - `eileen-dbus-linux`'s D-Bus plumbing and file reads ([`DbusError`], [`Bridge`] re-exported).
//!
//! # Invariants
//!
//! - Linux only: `cfg(target_os = "linux")`, an empty library elsewhere, as `-win` crates are.
//! - It changes nothing it is not asked to: it writes only Eileen's autostart entry, asks the
//!   session to lock only in [`SessionLock::lock_workstation`], keeps it awake no longer than a
//!   [`LinuxPowerRequest`] and the connections it was given, shows a toast only in
//!   [`Notifier::notify`], binds shortcuts only in [`ShortcutsSession::bind`], shows the tray only
//!   from `set_tray` and changes secrets only in `LinuxSecretStore`'s `set` and `delete`. It starts
//!   no process itself (a call may let the bus start a service), never needs elevation, and the
//!   path probe walks with `O_PATH` and reads regular files alone.
//! - An unreadable fact is named in `degraded`, left at its unknown value, never a real zero. No
//!   entry or error holds a user's or a fixture's path, only the fixed system file it names.
//! - It never reads a serial-number file, user names or accounts, and never keeps the machine's
//!   name (the path probe compares hosts with it) or a unit's id: of NVIDIA's information file
//!   only the `Model` line is kept, and PCI ids are used to look names up, not kept. Over D-Bus
//!   each property is read alone, never with `GetAll`, so no device's serial number is fetched.
//!
//! # Boundaries
//!
//! - May depend on `eileen-platform`, `eileen-contracts` (the facts, `Toast`, `WallTime`, the
//!   `Component` port), `eileen-dbus-linux` (D-Bus, `Bridge`, `bounded`, `keyfile`), `eileen-stdx`
//!   (the clock, named threads), `zbus`, `tokio` (deadlines, holder tasks, component channels),
//!   `rustix` (`statvfs`, open flags, `openat2`, `statx`, `readlinkat`, uevent sockets), `secrecy`,
//!   `thiserror`, `tracing`. Only Linux's composition root and `fuzz/` use it. No wire types.
//!
//! # Testing
//!
//! - Fast command: `cargo nextest run -p eileen-shell-linux`.
//! - Layers: unit and property tests of each parser and rule (zone files in `tests/fixtures/`); the
//!   fuzz targets of `fuzz_entry`, whose seed corpora replay as tests; nine fixture machines (WP0's
//!   three), live tests of this machine, and the autostart entry, zone and path probe (recorded
//!   `mountinfo`, XDG folders) over real trees a guard removes. D-Bus clients run in paused time on
//!   fakes on `eileen-dbus-linux`'s private bus (`private-bus`, tests only), and [`LinuxShell`],
//!   its `ShellHost` suite (also on the fake), `watch`, [`LinuxSecretStore`] and [`component()`] on
//!   a bridge to it; the desktop lane runs the first three on real buses, the facts within 200 ms.
//! - A bug here starts as a machine panel line or spoken hour the PC does not explain, a call the
//!   desktop does not honour, or a path classified under a name the kernel does not give it.
//!
//! # Traps
//!
//! - Each module's doc keeps its traps (`host`'s for `ShellHost`, `paths`'s for `PathProbe`).
//!
//! # Logs and tracing
//!
//! - Warnings only: why `watch` reports no display changes, or no more, and `watch_input` no
//!   activity. A keep-awake holder that missed and a refused path's reason belong in a span first.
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
mod displays;
mod error;
#[doc(hidden)]
pub mod fuzz_entry;
mod host;
mod keep_awake;
mod kit;
mod load;
mod machine_changes;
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
mod secret_store;
mod secrets;
mod session_lock;
mod shortcuts;
mod tray;
mod uevent;
mod upower;
pub mod zone;

pub use autostart::{SIGN_IN_ARGUMENTS, default_autostart_dir, set_run_at_sign_in};
pub use component::{COMPONENT_STOP_WAIT, ShellConfig, component};
pub use disk::{Volume, read_volume};
pub use eileen_dbus_linux::{Bridge, DbusError};
pub use error::{AutostartError, ReadError};
pub use host::{
    ACTIVITY_PAUSE, BoundHotkey, CONSENT_WAIT, LinuxShell, LinuxShellEvent, LinuxShellSettings,
    MUTE_HOTKEY, MUTE_ITEM, PRESS_GAP, RELEASE_WAIT, SETTLE, ShortcutId, ShortcutNames, mute_input,
};
pub use keep_awake::{DesktopHolder, LinuxPowerRequest};
pub use kit::LinuxPlatform;
pub use machine_changes::MachineChanges;
pub use notifications::{
    NotificationCapabilities, NotificationCloseReason, NotificationEvent, NotificationEvents,
    NotificationId, NotificationServer, NotificationServerInfo, Notifier, NotifierSettings,
};
pub use paths::{LinuxPathProbe, XdgFolders};
pub use pressure::{LinuxSystemMemory, MIN_RATE_INTERVAL_MS};
pub use probe::{LinuxMachineProbe, default_data_dir};
pub use root::SysRoot;
pub use secret_store::{LinuxSecretStore, SecretSettings};
pub use session_lock::SessionLock;
pub use shortcuts::{
    BoundShortcut, Shortcut, ShortcutEvent, ShortcutEvents, ShortcutsSession, trigger_of_chord,
    trigger_of_key,
};
pub use tray::TraySettings;
pub use upower::{LinuxPower, PowerChanges, PowerDaemon, PowerReading};
