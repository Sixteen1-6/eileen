//! The desktop process's platform implementations on Linux, as `eileen-desktop-win`'s on Windows
//! (BUILD.md sections 2.6 and 3.4; docs/LINUX.md sections 3 and 4): `Grounding` and idle time.
//!
//! # Owns
//!
//! - [`LinuxDesktop`], with [`LinuxDesktopSettings`]: `Grounding` on the bridge, from each app's
//!   windows ([`window_id`] is their `hwnd`), the focus and its selection; the rest `Unavailable`.
//! - [`Atspi`], Eileen's own client of the accessibility bus on zbus (no `atspi` crate is pinned):
//!   the registry's apps and their processes, each object's name, role, states and interfaces
//!   ([`Accessible`]), children, text, selection, box and automation id, and a bounded walk
//!   ([`Walk`]); [`accessibility_bus`] with [`CALL_TIMEOUT`], and [`toolkit_accessibility`].
//!   Tables: [`Role`], [`State`], [`StateSet`], [`Interfaces`].
//! - [`LinuxInput`] serves `Input::user_idle_ms` from GNOME, counting virtual devices too.
//!
//! # Does not own
//!
//! - The traits (`eileen-platform`, WP0). `Automation`, `TextInsertion`, the rest of `Input`,
//!   `Capture`, `SystemVolume` and `Grounding::subscribe`, on AT-SPI's events, come next.
//! - D-Bus plumbing ([`DbusError`], re-exported, the buses, the bridge): `eileen-dbus-linux`'s.
//! - The desktop server's tools and safety rules (`eileen-desktop`, WP5).
//!
//! # Invariants
//!
//! - Linux only: `cfg(target_os = "linux")`, an empty library elsewhere.
//! - It never reads the text of a field it knows to hide it (BUILD.md 2.6): [`Atspi::text`] and
//!   [`Atspi::selection`] refuse role `password text` before any `Text` call, and one that displays
//!   a mask, or nothing, before its text (the tests whose names hold `password` or `hid`).
//! - It writes nothing: not `IsEnabled`, which would turn on every Qt, Chromium and Firefox tree
//!   (2.6), nor any app's state (test `toolkit_accessibility_is_read_and_never_written`).
//! - Every app text is sanitized and bounded, and no error carries it or an error name an app
//!   chose. Roles, states and interfaces mean what this crate's tables say; a class is a role name.
//! - A window's pid is the one the bus's daemon gives for its app's connection. Its process name
//!   is kept only when clean, and marks it Eileen's only when read from the executable (test
//!   `a_window_names_its_apps_own_process`).
//! - Every call is bounded: on the accessibility bus by its connection's call timeout, the
//!   connect's handshake and `Hello` too; a walk by its `TreeLimits` and its budget, checked
//!   between reads; and a trait call by its deadline on the bridge (`eileen-dbus-linux`'s model).
//!   The one timer ends what `is_password` asks at half the time left: an answer cut off is true.
//! - Unix sockets only (`bus_at_within`): no launcher's answer runs a program or leaves the PC.
//!
//! # Boundaries
//!
//! - For the future desktop composition root. May depend on `eileen-platform`, `eileen-contracts`,
//!   `eileen-dbus-linux`, `zbus`, `tokio` (3.1 adds `eileen-stdx`, `eileen-trace`); no wire types.
//!
//! # Testing
//!
//! - Fast command: `cargo nextest run -p eileen-desktop-linux`.
//! - Layers: unit tests of the tables, the window id and process names; integration tests in
//!   `tests/it/` of the client, `LinuxInput` with a fake idle monitor and `Grounding` on
//!   two private buses, one app in its own process, started by `eileen-supervisor`. The walk's
//!   tests run in paused time; `Grounding`'s real deadlines and call timeouts are 100 ms to 1.6 s.
//! - A bug starts as a list or tree that misses what is on screen, a slow call or a forbidden read.
//!
//! # Traps
//!
//! - Qt, Chromium and Electron, and Firefox put their trees on the bus only while `IsEnabled` is
//!   on or a screen reader runs; GTK apps always do. A listing without them means both are off.
//! - `ChildCount` can be wrong, and `GetChildren` on a big table makes the app build every child:
//!   such an object is read child by child by index, and only as far as the room goes.
//! - libatspi gives a new app 15 s, then 800 ms; [`CALL_TIMEOUT`] is 800 ms from an app's start.
//! - Each grounding call reconnects to the accessibility bus. A listing reads apps in turn:
//!   each that does not answer spends a call timeout and leaves the front window unknown.
//! - [`accessibility_bus`] waits for the launcher's answer, then up to a call timeout to connect.
//! - A process name is a hint: `comm`, the fallback, is the process's own choice, and a Flatpak
//!   app reaches the bus through an `xdg-dbus-proxy` of its own, whose pid and name it gets.
//! - Wayland tells a GTK window nothing of being minimized: only a toolkit's `ICONIFIED` says so.
//! - Only Firefox's and Chromium's English names mark a private window, and a class is `frame` or
//!   `dialog`: BUILD.md 2.6's and 2.10's private-window rules and 2.6's terminal tier need more.
//! - A second at-spi-bus-launcher on the session's runtime folder and display takes the live bus.
//! - nextest runs each test whose path holds `::desktop::` alone: no module here is so named.
//!
//! # Logs and tracing
//!
//! - None yet. A span should first mark an app left out.
//!
//! # Do not change without a decision record
//!
//! - [`CALL_TIMEOUT`], the walk's bounds and [`FOCUS_LIMITS`] (BUILD.md section 2.1, rule 2), the
//!   password rule, and [`window_id`]'s hash, which every process must compute alike.

#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]

mod adapter;
mod atspi;
mod element;
mod grounding;
mod input;
mod toplevel;

pub use adapter::{FOCUS_LIMITS, LinuxDesktop, LinuxDesktopSettings};
pub use atspi::{
    Accessible, Atspi, CALL_TIMEOUT, Interfaces, ObjectRef, Role, State, StateSet, Walk, WalkNode,
    accessibility_bus, toolkit_accessibility,
};
pub use eileen_dbus_linux::DbusError;
pub use input::LinuxInput;
pub use toplevel::{KnownWindow, window_id};
