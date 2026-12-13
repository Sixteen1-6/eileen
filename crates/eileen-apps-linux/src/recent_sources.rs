//! [`LinuxRecent`]: `eileen-platform`'s `RecentSources` over `recently-used.xbel`. `recent` is
//! [`RecentlyUsed::recent`], whose doc gives the rules, read with std file reads on a thread of
//! its own (the `bounded` module's rules): no bus, so no bridge. `watch` is the `recent` module's
//! watch, started on such a thread too, since it sets its inotify watches and reads the list
//! before it answers. A [`FileError`](crate::FileError) becomes its `PlatformError` twin, and
//! each [`RecentItem`] the trait's.
//!
//! The trait's item keeps the app's name as a plain `String`, so the `Untrusted` mark the crate's
//! item gives it, as another app wrote it, ends here. The name is sanitized first
//! (`eileen_contracts::desktop::sanitize`, kept to [`APP_NAME_CHARS`] characters, as the MPRIS
//! readers keep a player's text), which removes the bidirectional and invisible formatting
//! characters and every control character but line breaks and tabs. A name is one line, so each
//! run of whitespace, those breaks and tabs included, then becomes one space, and the ends are
//! trimmed: what leaves holds no control, bidirectional or invisible formatting character, and a
//! name left empty is no name.

use std::path::PathBuf;

use eileen_contracts::desktop::sanitize;
use eileen_platform::{self as platform, PlatformError, RecentSources, RgbaImage, Subscription};

use crate::bounded;
use crate::recent::WATCHING;
use crate::{RecentItem, RecentlyUsed};

/// How many characters of an app's name are kept.
const APP_NAME_CHARS: usize = 512;

/// What `recent` names when its read passes its deadline.
const RECENT: &str = "recent files";
/// What `thumbnail` names as unavailable.
const THUMBNAIL: &str = "a recent file's thumbnail";

/// The user's recent files: `RecentSources` on Linux, from one [`RecentlyUsed`] list.
///
/// - `recent` is [`RecentlyUsed::recent`]: newest first, each path once, a missing file
///   holding none. The trait gives no deadline, and a data folder on a network mount whose
///   server hangs can hold the read, so it runs on a thread of its own: past
///   `eileen_dbus_linux::DEFAULT_DEADLINE`, as a D-Bus call would be, the call answers
///   `DeadlineExceeded` naming the recent files and leaves the read to its thread.
/// - `watch` calls the sink, on a thread of the watch's own, with each item the list gains under
///   `roots`, or holds at a newer time, as GTK or KIO adds the files apps open or save: the
///   `recent` module's watch, whose doc gives the rules. Its start, which sets the inotify
///   watches and reads the list, has the same bound as `recent`, and past it the call answers
///   `DeadlineExceeded` naming the watch; a start that ends later drops its subscription, which
///   ends the watch. Dropping the subscription ends it too.
/// - `thumbnail` is `Unavailable` until phase L2 reads the freedesktop thumbnail cache.
#[derive(Debug, Clone)]
pub struct LinuxRecent {
    list: RecentlyUsed,
}

impl LinuxRecent {
    /// The recent files of `list`: in the apps process, the session's,
    /// [`RecentlyUsed::for_session`].
    #[must_use]
    pub const fn new(list: RecentlyUsed) -> Self {
        Self { list }
    }
}

impl RecentSources for LinuxRecent {
    fn recent(&self, limit: usize) -> Result<Vec<platform::RecentItem>, PlatformError> {
        let list = self.list.clone();
        let items = bounded::read(RECENT, None, move || list.recent(limit))??;
        Ok(items.into_iter().map(to_platform).collect())
    }

    fn watch(
        &self,
        roots: &[String],
        sink: Box<dyn Fn(platform::RecentItem) + Send + Sync>,
    ) -> Result<Subscription, PlatformError> {
        let list = self.list.clone();
        let roots = roots.iter().map(PathBuf::from).collect();
        let sink = move |item| sink(to_platform(item));
        Ok(bounded::read(WATCHING, None, move || list.watch(roots, sink))??)
    }

    /// `Unavailable` until phase L2 reads the thumbnail cache.
    fn thumbnail(
        &self,
        _item: &platform::RecentItem,
        _edge_px: u32,
    ) -> Result<Option<RgbaImage>, PlatformError> {
        Err(PlatformError::Unavailable { what: THUMBNAIL })
    }
}

/// The trait's item, field for field, with the app's name sanitized, on one line and unwrapped.
fn to_platform(item: RecentItem) -> platform::RecentItem {
    let app = item.app.and_then(|app| one_line(sanitize(app.get(), APP_NAME_CHARS).get()));
    platform::RecentItem { path: item.path, app, kind: item.kind, opened_at: item.opened_at }
}

/// `name` on one line: each run of whitespace one space, the ends trimmed; `None` when nothing
/// is left.
fn one_line(name: &str) -> Option<String> {
    let line = name.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then_some(line)
}
