//! [`LinuxRecent`]: `eileen-platform`'s `RecentSources` over `recently-used.xbel` and the
//! thumbnail cache. `recent` is [`RecentlyUsed::recent`], whose doc gives the rules, read with
//! std file reads on a thread of its own (`eileen_dbus_linux::bounded`'s rules): no bus, so no
//! bridge. `watch` is the `recent` module's watch, started on such a thread too, since it sets its
//! inotify watches and reads the list before it answers. `thumbnail` is the `thumbnail` module's
//! lookup, on such a thread too. A [`FileError`](crate::FileError) becomes its `PlatformError`
//! twin, each [`RecentItem`] the trait's, and a thumbnail the trait's `RgbaImage`.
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
use eileen_dbus_linux::{DEFAULT_DEADLINE, bounded};
use eileen_platform::{
    self as platform, Deadline, PlatformError, RecentSources, RgbaImage, Subscription,
};

use crate::recent::WATCHING;
use crate::thumbnail::THUMBNAIL;
use crate::{FileError, RecentItem, RecentlyUsed, ThumbnailCache};

/// How many characters of an app's name are kept.
const APP_NAME_CHARS: usize = 512;

/// What `recent` names when its read passes its deadline.
const RECENT: &str = "recent files";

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
/// - `thumbnail` is the [`ThumbnailCache`]'s thumbnail of the item's path, given by
///   [`Self::with_thumbnails`], at most `edge_px` pixels on its longer side, `None` when the cache
///   holds no valid one: the `thumbnail` module's doc gives the rules. Its reads have the same
///   bound as `recent`, and past it the call answers `DeadlineExceeded` naming the thumbnail.
///   Without a cache, as in a session with no cache folder, it answers `Unavailable`.
#[derive(Debug, Clone)]
pub struct LinuxRecent {
    list: RecentlyUsed,
    thumbnails: Option<ThumbnailCache>,
}

impl LinuxRecent {
    /// The recent files of `list`, with no thumbnails: in the apps process, the session's,
    /// [`RecentlyUsed::for_session`].
    #[must_use]
    pub const fn new(list: RecentlyUsed) -> Self {
        Self { list, thumbnails: None }
    }

    /// The same, with the thumbnails in `cache`: in the apps process, the session's,
    /// [`ThumbnailCache::for_session`].
    #[must_use]
    pub fn with_thumbnails(self, cache: ThumbnailCache) -> Self {
        Self { thumbnails: Some(cache), ..self }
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
        start(DEFAULT_DEADLINE, move || list.watch(roots, sink))
    }

    /// `Unavailable` without a thumbnail cache.
    fn thumbnail(
        &self,
        item: &platform::RecentItem,
        edge_px: u32,
    ) -> Result<Option<RgbaImage>, PlatformError> {
        let cache =
            self.thumbnails.clone().ok_or(PlatformError::Unavailable { what: THUMBNAIL })?;
        let path = item.path.get().clone();
        let found = find(DEFAULT_DEADLINE, move || cache.find(&path, edge_px))?;
        found
            .map(|image| RgbaImage::new(image.width(), image.height(), image.into_raw()))
            .transpose()
    }
}

/// Runs `finding`, a thumbnail's lookup, on a thread of its own and answers what it answers,
/// waiting at most `deadline`: past it `DeadlineExceeded` naming the thumbnail, and the lookup
/// is left to its thread.
fn find(
    deadline: Deadline,
    finding: impl FnOnce() -> Result<Option<image::RgbaImage>, FileError> + Send + 'static,
) -> Result<Option<image::RgbaImage>, PlatformError> {
    Ok(bounded::within(THUMBNAIL, deadline, None, finding)??)
}

/// Runs `starting`, a watch's start, on a thread of its own and answers what it answers, waiting
/// at most `deadline`: past it `DeadlineExceeded` naming the watch, and the subscription a start
/// that ends later answers finds no one waiting, so it drops and ends its watch.
fn start(
    deadline: Deadline,
    starting: impl FnOnce() -> Result<Subscription, FileError> + Send + 'static,
) -> Result<Subscription, PlatformError> {
    Ok(bounded::within(WATCHING, deadline, None, starting)??)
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use eileen_platform::{Deadline, PlatformError, Subscription};

    use super::{find, start};
    use crate::FileError;

    /// How long a held start waits for its release, and a test for what a start does at once.
    /// Only a broken start takes that long, so that it fails rather than hangs.
    const WAIT: Duration = Duration::from_secs(10);

    #[test]
    fn a_start_held_past_its_deadline_answers_deadline_exceeded_and_its_late_watch_ends() {
        let (release, released) = mpsc::sync_channel::<()>(0);
        let (ended, end) = mpsc::sync_channel(1);
        let held = start(Deadline::after(Duration::from_millis(20)), move || {
            let _released = released.recv_timeout(WAIT);
            Ok(Subscription::new(move || {
                let _ignored = ended.send(());
            }))
        });
        assert_eq!(
            held.err(),
            Some(PlatformError::DeadlineExceeded { call: "watching recent files" }),
            "held, as on a data folder whose mount hangs"
        );
        drop(release);
        assert_eq!(end.recv_timeout(WAIT), Ok(()), "the start went on, and its watch was ended");
    }

    #[test]
    fn a_start_that_fails_answers_its_error() {
        let refused = FileError::Refused { what: "watching recent files", reason: "not readable" };
        assert_eq!(
            start(Deadline::after(WAIT), move || Err(refused)).err(),
            Some(PlatformError::Refused { what: "watching recent files", reason: "not readable" }),
            "the start's own error, as the trait's"
        );
    }

    #[test]
    fn a_thumbnail_held_past_its_deadline_answers_deadline_exceeded() {
        let (release, released) = mpsc::sync_channel::<()>(0);
        let (ended, end) = mpsc::sync_channel(1);
        let held = find(Deadline::after(Duration::from_millis(20)), move || {
            let _released = released.recv_timeout(WAIT);
            let _ignored = ended.send(());
            Ok(None)
        });
        assert_eq!(
            held.err(),
            Some(PlatformError::DeadlineExceeded { call: "a recent file's thumbnail" }),
            "held, as on a cache folder whose mount hangs"
        );
        drop(release);
        assert_eq!(end.recv_timeout(WAIT), Ok(()), "the lookup went on, on its own thread");
    }

    #[test]
    fn a_thumbnail_that_fails_answers_its_error() {
        let invalid = FileError::Invalid { what: "a thumbnail", detail: "an edge of 0".to_owned() };
        assert_eq!(
            find(Deadline::after(WAIT), move || Err(invalid)).err(),
            Some(PlatformError::Invalid { what: "a thumbnail", detail: "an edge of 0".to_owned() }),
            "the lookup's own error, as the trait's"
        );
    }
}
