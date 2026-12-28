//! The desktop process's platform implementations on Linux, as `eileen-desktop-win`'s on Windows
//! (BUILD.md 2.6 and 3.4; docs/LINUX.md 3 and 4): windows, what is in them, and idle time.
//!
//! # Owns
//!
//! - [`LinuxDesktop`]: `Grounding`'s windows, focus and marked text, and `Automation`'s reads. The
//!   rest of the two, `WindowControl` and `SystemVolume` refuse, each method saying why.
//! - [`LinuxInput`]: `Input` on the bridge, so far its `user_idle_ms`, from GNOME's idle monitor.
//! - [`Atspi`], Eileen's own client of the accessibility bus ([`accessibility_bus`]) on zbus: the
//!   apps and their processes, each object ([`Accessible`], [`handle_of`]), its children and text,
//!   a bounded [`Walk`], AT-SPI's tables ([`Role`], [`State`], [`Interfaces`]).
//!
//! # Does not own
//!
//! - The traits (`eileen-platform`, WP0). `TextInsertion` and `Capture` are not implemented.
//! - D-Bus plumbing ([`DbusError`], re-exported, the buses, the bridge): `eileen-dbus-linux`'s.
//! - The desktop server's tools and safety rules (`eileen-desktop`, WP5).
//!
//! # Invariants
//!
//! - Linux only: `cfg(target_os = "linux")`, an empty library elsewhere.
//! - It never tells a text, marked or not, that its field hides or does not say it displays (BUILD.md
//!   2.6, [`Atspi::is_password`]). GTK 4 can put that in any name or title, others in a combo box's or
//!   a field's: these need a proof (`src/atspi/element.rs`, `a_gtk_name_is_told_only_with_a_proof`).
//! - It writes nothing: not `IsEnabled`, which would turn on every Qt, Chromium and Firefox
//!   tree (2.6 keeps Chromium out of accessibility mode too), and no app's state. Its proxies
//!   declare no setter (test `toolkit_accessibility_is_read_and_never_written`).
//! - Every app text is sanitized (`eileen_contracts::desktop::sanitize`) and bounded, and errors
//!   never carry it, nor an error name an app chose. A role, a state or an interface means only
//!   what this crate's tables say.
//! - What nobody knows is not told as known: a window's place, that it is not private
//!   (`src/browsers.rs`), that it closed or is in front while an app is silent (`src/known.rs`),
//!   that nothing has the focus, that a tree is whole, or what an unknown action does.
//! - Every call is bounded by its connection's call timeout, and so is the connect, its handshake
//!   and `Hello` included, and a walk by its `TreeLimits` and its budget, checked between reads.
//!   A listing asks its apps side by side, all of them within one call timeout.
//! - Unix sockets only: `eileen_dbus_linux::bus_at_within` refuses any other accessibility bus
//!   address before connecting, so the launcher's answer never makes zbus start a program or
//!   reach the network (test `an_address_that_is_not_a_unix_socket_is_refused`).
//!
//! # Boundaries
//!
//! - Called by the desktop process's composition root (`eileen-desktop`'s `backend`, [`system`]).
//! - May depend on `eileen-platform`, `eileen-contracts`, `eileen-dbus-linux`, `zbus` and `tokio`;
//!   BUILD.md 3.1 allows `eileen-stdx` and `eileen-trace` too. Wire types: none of its own.
//!
//! # Testing
//!
//! - Fast command: `cargo nextest run -p eileen-desktop-linux`.
//! - Layers: unit tests of the tables, names and ids; in `tests/it/` a fake launcher on one
//!   private bus, a fake registry and apps on a second, some in a process with a name of its own,
//!   and a fake idle monitor. Real waits are call timeouts and deadlines, 1.6 s at most.
//! - A bug starts as a list or tree that misses what is on screen, a slow call or a forbidden read.
//!
//! # Traps
//!
//! - Qt, Chromium and Electron, and Firefox put their trees on the bus only while `IsEnabled` is
//!   on or a screen reader runs; GTK apps always do. A listing without them means both are off.
//! - An app that hangs costs each listing a call timeout, and leaves no window in front.
//! - `ChildCount` can be wrong, and `GetChildren` on a big table makes the app build every
//!   child: an object that manages its descendants, or has more children than there is room
//!   for, is read child by child by index, and only as far as the room goes.
//! - libatspi waits up to 15 s on an app it first saw less than 15 s ago, and 800 ms only after;
//!   [`CALL_TIMEOUT`] is 800 ms from the start, so a read just after an app starts can time out.
//! - [`accessibility_bus`] waits for the launcher's answer, then up to a call timeout to connect.
//! - [`LinuxInput`] reads GNOME's idle monitor alone, which counts virtual devices' input too.
//! - A second at-spi-bus-launcher started with the session's `XDG_RUNTIME_DIR` and `DISPLAY`
//!   takes over the live bus's socket path and display property, which cuts the desktop's apps
//!   off from it: a test that runs a real launcher gives it a folder and a display of its own.
//! - nextest runs every test whose path holds `::desktop::` one at a time (`.config/nextest.toml`,
//!   for the Windows desktop's tests): no module here is named `desktop`.
//!
//! # Logs and tracing
//!
//! - None yet: spans join with the trait implementations, named from `eileen_trace::names`.
//!
//! # Do not change without a decision record
//!
//! - [`CALL_TIMEOUT`] and the walk's bounds (BUILD.md section 2.1, rule 2), and the password rule.
//! - How a window's id is made (`src/known.rs`): every process has to find the same one.

#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]

mod adapter;
mod atspi;
mod automation;
mod browsers;
mod controls;
mod grounding;
mod handle;
mod input;
mod known;
mod process;
mod refusals;
mod toplevel;

pub use adapter::{LinuxDesktop, LinuxDesktopSettings, system};
pub use atspi::{
    Accessible, Atspi, CALL_TIMEOUT, Element, Interfaces, ObjectRef, Role, State, StateSet, Walk,
    WalkNode, accessibility_bus, toolkit_accessibility,
};
pub use eileen_dbus_linux::DbusError;
pub use handle::{handle_of, object_of};
pub use input::LinuxInput;
