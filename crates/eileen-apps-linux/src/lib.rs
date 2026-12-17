//! The apps process's platform implementations on Linux: what `eileen-apps-win` does on Windows
//! (BUILD.md section 3.4; docs/LINUX.md section 4), on XDG files and the desktop's D-Bus services.
//!
//! # Owns
//!
//! - `eileen-platform`'s `Apps` for [`LinuxApps`], a thin adapter like the other two trait
//!   implementations, over the index of desktop entries (the XDG Desktop Entry Specification 1.5):
//!   which entries the menu shows, the data folders' precedence, desktop file IDs and which apps
//!   are packaged; and over [`Opener`]: opening through the `OpenURI` portal, and D-Bus activation
//!   for the entry that [`entry_for`] finds from the trait's `AppEntry`.
//! - `RecentSources` for [`LinuxRecent`], over `recently-used.xbel` (the Desktop Bookmark
//!   Specification 0.8.5), watched with inotify, and the thumbnail cache ([`ThumbnailCache`], the
//!   Thumbnail Managing Standard 0.9.0). [`RecentItem`] keeps app names `Untrusted`.
//! - `MediaSessions` for [`LinuxMedia`], over [`MprisSessions`] (which bus names are players, their
//!   properties as `MediaState`s, each `MediaAction`'s call) and [`MprisWatch`]'s rules: which
//!   signals read a player again, folded into one read per player, and `Gone` when a player loses
//!   its name.
//!
//! # Does not own
//!
//! - The traits (`eileen-platform`, WP0), whose types [`AppEntry`], [`AppKind`], [`RecentItem`] and
//!   [`FileError`] mirror, but for the app's name, for the adapters to convert; the D-Bus plumbing,
//!   the bridge and the desktop entry parser (`eileen-dbus-linux`'s, [`DbusError`] re-exported).
//! - Launching apps that are not D-Bus activatable, and opening files with packaged apps: they need
//!   `eileen_supervisor::user_launch` and its Linux process model (docs/LINUX.md section 5).
//! - Ranking recent files, and the media history: the recent-work index (BUILD.md section 2.7).
//! - Matching a spoken name to an app (the app-name scorer, WP5).
//!
//! # Invariants
//!
//! - Linux only: `cfg(target_os = "linux")`, an empty library elsewhere, as `-win` crates are.
//! - It starts apps only through the desktop, never as its children: the portal starts the default
//!   app, and D-Bus activation has the bus start the app (BUILD.md section 2.1). Clippy's
//!   disallowed methods keep `Command` out. It calls a media player only through the unique name
//!   that owns it, so no call starts one; a test pins a missing player as `NotFound`.
//! - The first data folder holding a desktop file ID decides it, as the specification orders them:
//!   `XDG_DATA_HOME`, read once into [`Session`] for the recent files too, then `XDG_DATA_DIRS`.
//! - Another app's text is sanitized: a media player's, `Untrusted`, in the MPRIS readers, and a
//!   recent file's app name where [`LinuxRecent`] unwraps it, each within 512 characters, and the
//!   index's app names within 256 (the `app_name` module's rule).
//! - An error holds only I/O kinds, error names and fixed descriptions, which the tests check.
//!
//! # Boundaries
//!
//! - May depend on `eileen-platform` (the traits), `eileen-contracts` (the `ids` types, `FileKind`
//!   and the media types), `eileen-dbus-linux` (the D-Bus helpers and the bridge), `eileen-stdx`
//!   (threads), `zbus`, `tokio`, `rustix` (open flags, inotify), `quick-xml` (the bookmarks) and
//!   `image` (thumbnails). Only the apps process's composition root on Linux may depend on it.
//!
//! # Testing
//!
//! - Fast command: `cargo nextest run -p eileen-apps-linux`.
//! - Layers: unit and property tests for the formats, file URIs, app names and MPRIS calls; the two
//!   fuzz targets' corpora ([`fuzz_entry`]; `desktop_entry`: the parser, then the index) as
//!   tests; integration tests over `tests/fixtures/`, the live session, fakes on the private bus;
//!   the three traits' suites (`tests/conformance/`) on fakes, fake services and `tests/session/`.
//!
//! # Traps
//!
//! - A user's `Hidden=true` copy removes an app, and a user's `NoDisplay=true` copy keeps it out of
//!   the menu: both decide the ID, so lower folders' copies stay hidden. A file that is not a valid
//!   application entry (another `Type`, no `Name` once cleaned, no `Exec`) does not decide its ID.
//! - `XDG_DATA_DIRS` usually lists Flatpak's and Snap's exports through the login profile; a
//!   runtime started without that profile would miss those apps, so the index adds them.
//! - `GLib` refuses a whole bookmark file over a bad date or a repeated `href`; the reader skips
//!   that bookmark, and lists a path once at its newest time, as it does when two URIs name it.
//!   A `private` bookmark is hidden from every app that did not register it, Eileen included.
//! - A hung mount may keep for good the thread a file read, check or watch runs on, its own or a
//!   pool's. The recent files' watch calls its sink on its thread: one that blocks holds its reads.
//! - The D-Bus traps (unpolled streams, signals sent before subscribing) are `eileen-dbus-linux`'s.
//!   An [`MprisWatch`] has them; [`LinuxMedia`] runs it as a task on the bridge, which keeps them.
//!   Its `subscribe` sink runs on the bridge's one thread: a sink that blocks stalls every call.
//!
//! # Logs and tracing
//!
//! - None yet: spans, whose names `eileen-trace` lists, join around the trait calls and the watch.
//!
//! # Do not change without a decision record
//!
//! - The precedence and masking rules, which are the specification's.

#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]

mod app_name;
mod apps;
mod entry;
mod error;
#[doc(hidden)]
pub mod fuzz_entry;
mod index;
mod media;
mod mpris;
mod open;
mod recent;
mod recent_sources;
mod thumbnail;

pub use apps::LinuxApps;
pub use eileen_dbus_linux::DbusError;
pub use entry::DesktopEntry;
pub use error::FileError;
pub use index::{AppEntry, AppKind, Session, entry_for, index};
pub use media::LinuxMedia;
pub use mpris::{MprisEvent, MprisSessions, MprisWatch};
pub use open::{OpenError, Opener};
pub use recent::{RecentItem, RecentlyUsed};
pub use recent_sources::LinuxRecent;
pub use thumbnail::ThumbnailCache;
