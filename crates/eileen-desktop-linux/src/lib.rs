//! The desktop process's platform implementations on Linux, as `eileen-desktop-win`'s on Windows
//! (BUILD.md sections 2.6 and 3.4; docs/LINUX.md sections 3 and 4): so far, AT-SPI2 and idle time.
//!
//! # Owns
//!
//! - [`Atspi`], Eileen's own client of the accessibility bus on zbus (the `atspi` crate is not
//!   pinned): the registry's applications, each object's name, role, states and interfaces
//!   ([`Accessible`]), its children and text, and a bounded walk of its tree ([`Walk`]).
//! - [`accessibility_bus`] (`org.a11y.Bus`) with [`CALL_TIMEOUT`], [`toolkit_accessibility`]
//!   (`IsEnabled`), and AT-SPI's tables: [`Role`], [`State`], [`StateSet`] and [`Interfaces`].
//! - [`LinuxInput`]: `Input` on the bridge, so far its `user_idle_ms`, from GNOME's idle monitor.
//!
//! # Does not own
//!
//! - The traits (`eileen-platform`, WP0), and so far their implementations but `Input`'s idle
//!   time: `Grounding`, `Automation`, `TextInsertion`, `Capture` and `SystemVolume` come next.
//! - D-Bus plumbing ([`DbusError`], re-exported, the buses, the bridge): `eileen-dbus-linux`'s.
//! - The desktop server's tools and safety rules (`eileen-desktop`, WP5).
//!
//! # Invariants
//!
//! - Linux only: `cfg(target_os = "linux")`, an empty library elsewhere.
//! - It never reads the text of a field it knows to hide it (BUILD.md 2.6). [`Atspi::text`] refuses
//!   role `password text` before any `Text` call, and a field that displays a mask, or nothing,
//!   before `GetText` (`password_text_is_refused_without_asking_for_it`, `hidden_text_is_refused`).
//! - It writes nothing: not `IsEnabled`, which would turn on every Qt, Chromium and Firefox
//!   tree (2.6 keeps Chromium out of accessibility mode too), and no app's state. Its proxies
//!   declare no setter (test `toolkit_accessibility_is_read_and_never_written`).
//! - Every app text is sanitized (`eileen_contracts::desktop::sanitize`) and bounded, and errors
//!   never carry it, nor an error name an app chose. A role, a state or an interface means only
//!   what this crate's tables say.
//! - Every call is bounded by its connection's call timeout, and so is the connect, its handshake
//!   and `Hello` included, and a walk by its `TreeLimits` and its budget, checked between reads:
//!   `eileen-dbus-linux`'s deadline model, with no timer of its own around a call (tests
//!   `each_call_is_bounded_by_the_call_timeout`, the walk's and the connect's).
//! - Unix sockets only: `eileen_dbus_linux::bus_at_within` refuses any other accessibility bus
//!   address before connecting, so the launcher's answer never makes zbus start a program or
//!   reach the network (test `an_address_that_is_not_a_unix_socket_is_refused`).
//!
//! # Boundaries
//!
//! - Called by the desktop process's composition root on Linux, which does not compose it yet.
//! - May depend on `eileen-platform` (`TreeLimits`, `Input`), `eileen-contracts` (`sanitize`,
//!   `Untrusted`), `eileen-dbus-linux` (the bridge), `zbus` and `tokio` (`join!`, `Instant`);
//!   BUILD.md 3.1 allows `eileen-stdx` and `eileen-trace` too. Wire types: none of its own.
//!
//! # Testing
//!
//! - Fast command: `cargo nextest run -p eileen-desktop-linux`.
//! - Layers: unit tests of the state and interface sets; integration tests in `tests/it/` with a
//!   fake launcher on one private bus, a fake registry and apps on a second, each object counting
//!   its calls, and a fake idle monitor for [`LinuxInput`]. A walk's budget passes in paused time,
//!   a slow fake's wait the one timer; real-time waits are short call timeouts and deadlines.
//! - A bug here starts as a tree that misses what is on screen, a walk that runs long, or a
//!   read of a field Eileen must not read.
//!
//! # Traps
//!
//! - Qt, Chromium and Electron, and Firefox put their trees on the bus only while `IsEnabled` is
//!   on or a screen reader runs; GTK apps always do. A listing without them means both are off.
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

#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]

mod atspi;
mod input;

pub use atspi::{
    Accessible, Atspi, CALL_TIMEOUT, Interfaces, ObjectRef, Role, State, StateSet, Walk, WalkNode,
    accessibility_bus, toolkit_accessibility,
};
pub use eileen_dbus_linux::DbusError;
pub use input::LinuxInput;
