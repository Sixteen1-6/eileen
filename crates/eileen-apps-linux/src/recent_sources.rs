//! [`LinuxRecent`]: `eileen-platform`'s `RecentSources` over `recently-used.xbel` and the
//! thumbnail cache. `recent` is [`RecentlyUsed::recent`], whose doc gives the rules, read with
//! std file reads on a thread of its own (`eileen_dbus_linux::bounded`'s rules): no bus, so no
//! bridge. `watch` is the `recent` module's watch, started on such a thread too, since it sets its
//! inotify watches and reads the list before it answers. `thumbnail` is the `thumbnail` module's
//! lookup, on such a thread too. Each of the three runs one at a time (`bounded::OneRead`), so a
//! read that a hung mount holds keeps one thread of its kind however often it is asked. A
//! [`FileError`](crate::FileError) becomes its `PlatformError` twin, each [`RecentItem`] the
//! trait's, and a thumbnail the trait's `RgbaImage`.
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
use eileen_dbus_linux::DEFAULT_DEADLINE;
use eileen_dbus_linux::bounded::OneRead;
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
///
/// Each of the three runs one read at a time, and a clone shares them: a call made while
/// another call's read of its kind runs waits for that read within the same bound, then reads
/// anew. A read that a hung mount holds so keeps one thread of its kind however many calls come,
/// each of them answered `DeadlineExceeded` until it ends, and the first call after it ends is
/// served. Calls of one kind that overlap take turns, a thumbnail for each of many items too.
#[derive(Debug, Clone)]
pub struct LinuxRecent {
    list: RecentlyUsed,
    thumbnails: Option<ThumbnailCache>,
    reads: Reads,
    /// Each call's bound, [`DEFAULT_DEADLINE`]: the module's tests shorten it.
    deadline: Deadline,
}

impl LinuxRecent {
    /// The recent files of `list`, with no thumbnails: in the apps process, the session's,
    /// [`RecentlyUsed::for_session`].
    #[must_use]
    pub fn new(list: RecentlyUsed) -> Self {
        Self { list, thumbnails: None, reads: Reads::new(), deadline: DEFAULT_DEADLINE }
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
        let items = self.reads.list(self.deadline, move || list.recent(limit))?;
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
        self.reads.start(self.deadline, move || list.watch(roots, sink))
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
        let found = self.reads.find(self.deadline, move || cache.find(&path, edge_px))?;
        found
            .map(|image| RgbaImage::new(image.width(), image.height(), image.into_raw()))
            .transpose()
    }
}

/// [`LinuxRecent`]'s reads, each kind one at a time on named threads of its own, each call
/// within its deadline. A clone shares them.
#[derive(Debug, Clone)]
struct Reads {
    /// `recent`'s reads of the list.
    list: OneRead,
    /// `watch`'s starts.
    starts: OneRead,
    /// `thumbnail`'s lookups.
    thumbnails: OneRead,
}

impl Reads {
    /// No read running of any kind.
    fn new() -> Self {
        Self {
            list: OneRead::new("eileen-rc-list"),
            starts: OneRead::new("eileen-rc-start"),
            thumbnails: OneRead::new("eileen-rc-thumb"),
        }
    }

    /// Runs `listing`, a read of the list, and answers what it answers, waiting at most
    /// `deadline`: past it `DeadlineExceeded` naming the recent files, and the read is left to
    /// its thread.
    fn list(
        &self,
        deadline: Deadline,
        listing: impl FnOnce() -> Result<Vec<RecentItem>, FileError> + Send + 'static,
    ) -> Result<Vec<RecentItem>, PlatformError> {
        Ok(self.list.within(RECENT, deadline, listing)??)
    }

    /// Runs `starting`, a watch's start, and answers what it answers, waiting at most
    /// `deadline`: past it `DeadlineExceeded` naming the watch, and the subscription a start
    /// that ends later answers finds no one waiting, so it drops and ends its watch.
    fn start(
        &self,
        deadline: Deadline,
        starting: impl FnOnce() -> Result<Subscription, FileError> + Send + 'static,
    ) -> Result<Subscription, PlatformError> {
        Ok(self.starts.within(WATCHING, deadline, starting)??)
    }

    /// Runs `finding`, a thumbnail's lookup, and answers what it answers, waiting at most
    /// `deadline`: past it `DeadlineExceeded` naming the thumbnail, and the lookup is left to
    /// its thread.
    fn find(
        &self,
        deadline: Deadline,
        finding: impl FnOnce() -> Result<Option<image::RgbaImage>, FileError> + Send + 'static,
    ) -> Result<Option<image::RgbaImage>, PlatformError> {
        Ok(self.thumbnails.within(THUMBNAIL, deadline, finding)??)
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use eileen_contracts::ids::{Personal, WallTime};
    use eileen_dbus_linux::bounded::OneRead;
    use eileen_platform::{
        self as platform, Deadline, PlatformError, RecentSources as _, Subscription,
    };

    use super::{LinuxRecent, Reads};
    use crate::{FileError, RecentlyUsed, ThumbnailCache};

    /// How long a held read waits for its release, and a test for what a read does at once.
    /// Only a broken read takes that long, so that it fails rather than hangs.
    const WAIT: Duration = Duration::from_secs(10);
    /// The deadline of a held read: it passes whatever its length.
    const SHORT: Deadline = Deadline::after(Duration::from_millis(20));
    /// The deadline of a call beside a held read: a call that waited for that read would pass it
    /// before [`WAIT`] ends the hold.
    const BESIDE: Deadline = Deadline::after(Duration::from_secs(5));

    #[test]
    fn a_start_held_past_its_deadline_answers_deadline_exceeded_and_its_late_watch_ends() {
        let (release, released) = mpsc::sync_channel::<()>(0);
        let (ended, end) = mpsc::sync_channel(1);
        let held = Reads::new().start(SHORT, move || {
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
            Reads::new().start(Deadline::after(WAIT), move || Err(refused)).err(),
            Some(PlatformError::Refused { what: "watching recent files", reason: "not readable" }),
            "the start's own error, as the trait's"
        );
    }

    #[test]
    fn a_thumbnail_held_past_its_deadline_answers_deadline_exceeded() {
        let (release, released) = mpsc::sync_channel::<()>(0);
        let (ended, end) = mpsc::sync_channel(1);
        let held = Reads::new().find(SHORT, move || {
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
            Reads::new().find(Deadline::after(WAIT), move || Err(invalid)).err(),
            Some(PlatformError::Invalid { what: "a thumbnail", detail: "an edge of 0".to_owned() }),
            "the lookup's own error, as the trait's"
        );
    }

    /// What a read under test does before its answer: count itself, say it started, and wait
    /// for its release.
    type Hold = Box<dyn FnOnce() + Send>;

    /// Reads held until [`Self::release`], and how many of them started.
    struct Holds {
        started: Arc<AtomicU32>,
        to_test: mpsc::SyncSender<()>,
        from_read: mpsc::Receiver<()>,
        release: Option<mpsc::SyncSender<()>>,
        released: Arc<Mutex<mpsc::Receiver<()>>>,
    }

    impl Holds {
        fn new() -> Self {
            // Room for every read that could start, so none waits to report it.
            let (to_test, from_read) = mpsc::sync_channel(8);
            let (release, released) = mpsc::sync_channel(0);
            let released = Arc::new(Mutex::new(released));
            Self { started: Arc::default(), to_test, from_read, release: Some(release), released }
        }

        /// A hold for one read, which waits until the release (at most [`WAIT`]).
        fn hold(&self) -> Hold {
            let (started, to_test, released) =
                (Arc::clone(&self.started), self.to_test.clone(), Arc::clone(&self.released));
            Box::new(move || {
                started.fetch_add(1, Ordering::SeqCst);
                let _ignored = to_test.try_send(());
                let _released = released.lock().map(|released| released.recv_timeout(WAIT));
            })
        }

        /// Waits until a read has started, however late its thread runs.
        fn until_one_starts(&self) {
            assert_eq!(self.from_read.recv_timeout(WAIT), Ok(()), "a read started");
        }

        /// How many reads have started.
        fn started(&self) -> u32 {
            self.started.load(Ordering::SeqCst)
        }

        /// Releases every read held, and every read held from now on at once.
        fn release(&mut self) {
            self.release = None;
        }
    }

    /// Holds a read of one kind, which `calling` makes within a deadline around a hold, then
    /// makes four more calls of that kind while it is held: each answers `DeadlineExceeded`
    /// naming `call`, and none starts a read. Once the held read is released and returns, the
    /// next call is served by a read of its own.
    fn one_thread_while_held<T>(
        call: &'static str,
        calling: impl Fn(Deadline, Hold) -> Result<T, PlatformError>,
    ) {
        let mut holds = Holds::new();
        let held = Some(PlatformError::DeadlineExceeded { call });
        assert_eq!(calling(SHORT, holds.hold()).err(), held, "the first call, held");
        holds.until_one_starts();
        for later in 1..=4 {
            assert_eq!(calling(SHORT, holds.hold()).err(), held, "later call {later}, held too");
        }
        assert_eq!(holds.started(), 1, "one thread, the held read's, which the others waited on");
        holds.release();
        assert!(calling(Deadline::after(WAIT), holds.hold()).is_ok(), "the next call, served");
        assert_eq!(holds.started(), 2, "by a read of its own, once the held one returned");
    }

    #[test]
    fn a_held_read_of_the_list_keeps_one_thread_and_the_next_call_is_served() {
        let reads = Reads::new();
        one_thread_while_held("recent files", |deadline, hold| {
            reads.list(deadline, move || {
                hold();
                Ok(Vec::new())
            })
        });
    }

    #[test]
    fn a_held_start_keeps_one_thread_and_the_next_call_is_served() {
        let reads = Reads::new();
        one_thread_while_held("watching recent files", |deadline, hold| {
            reads.start(deadline, move || {
                hold();
                Ok(Subscription::new(|| ()))
            })
        });
    }

    #[test]
    fn a_held_thumbnail_keeps_one_thread_and_the_next_call_is_served() {
        let reads = Reads::new();
        one_thread_while_held("a recent file's thumbnail", |deadline, hold| {
            reads.find(deadline, move || {
                hold();
                Ok(None)
            })
        });
    }

    #[test]
    fn each_kind_is_held_apart_and_a_clone_shares_its_reads() {
        let reads = Reads::new();
        let mut holds = Holds::new();
        let listing = |reads: &Reads, deadline, hold: Hold| {
            reads.list(deadline, move || {
                hold();
                Ok(Vec::new())
            })
        };
        let held = Err(PlatformError::DeadlineExceeded { call: "recent files" });
        assert_eq!(listing(&reads, SHORT, holds.hold()), held, "the list's read, held");
        holds.until_one_starts();
        let started = reads.start(BESIDE, || Ok(Subscription::new(|| ())));
        assert!(started.is_ok(), "a start, beside it: {:?}", started.err());
        assert_eq!(reads.find(BESIDE, || Ok(None)), Ok(None), "a thumbnail, beside it");
        let clone = reads.clone();
        assert_eq!(listing(&clone, SHORT, holds.hold()), held, "a clone's read of the list waits");
        assert_eq!(holds.started(), 1, "and starts none");
        holds.release();
        let next = listing(&clone, Deadline::after(WAIT), holds.hold());
        assert_eq!(next, Ok(Vec::new()), "then the clone reads anew");
        let first = listing(&reads, Deadline::after(WAIT), holds.hold());
        assert_eq!(first, Ok(Vec::new()), "and so does the first");
    }

    /// A scratch folder for a [`LinuxRecent`]'s list and thumbnail cache, removed when it drops,
    /// a failed test included. Neither is made, so a read of either answers at once: a missing
    /// list holds no file, a missing cache no thumbnail.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("eileen-rc-{}-{n}", std::process::id()));
            let _ignored = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        /// The recent files of the folder, with its thumbnails, each call bound by `deadline`.
        fn recent(&self, deadline: Deadline) -> LinuxRecent {
            let list = RecentlyUsed::at(self.0.join("recently-used.xbel"));
            let cache = ThumbnailCache::at(self.0.join("thumbnails"));
            LinuxRecent { deadline, ..LinuxRecent::new(list).with_thumbnails(cache) }
        }

        /// An item for `thumbnail`, a file the folder does not hold.
        fn item(&self) -> platform::RecentItem {
            let path = self.0.join("gone.png").into_os_string().into_string().unwrap();
            platform::RecentItem {
                path: Personal::new(path),
                app: None,
                kind: None,
                opened_at: WallTime(0),
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ignored = fs::remove_dir_all(&self.0);
        }
    }

    /// Holds a read of the kind that `kind` picks from a [`LinuxRecent`]'s reads, then makes four
    /// calls of that kind through `calling`, the trait's method, two on the `LinuxRecent` and two
    /// on a clone: each answers `DeadlineExceeded` naming `call`, so none started a read of its
    /// own, which over the scratch folder would answer at once. Once the held read is released,
    /// the next call, on a clone with a longer bound, is served.
    fn one_thread_through_the_trait<T>(
        call: &'static str,
        kind: fn(&Reads) -> &OneRead,
        calling: impl Fn(&LinuxRecent) -> Result<T, PlatformError>,
    ) {
        let scratch = Scratch::new();
        let recent = scratch.recent(SHORT);
        let mut holds = Holds::new();
        let held = kind(&recent.reads).within("a held read", SHORT, holds.hold());
        let late = PlatformError::DeadlineExceeded { call: "a held read" };
        assert_eq!(held, Err(late), "held, as on a folder whose mount hangs");
        holds.until_one_starts();
        let clone = recent.clone();
        for (n, on) in [&recent, &clone, &recent, &clone].into_iter().enumerate() {
            let answer = calling(on).err();
            assert_eq!(answer, Some(PlatformError::DeadlineExceeded { call }), "call {n}, held");
        }
        assert_eq!(holds.started(), 1, "one thread, the held read's, which the calls waited on");
        holds.release();
        let served = LinuxRecent { deadline: Deadline::after(WAIT), ..clone };
        let next = calling(&served);
        assert!(next.is_ok(), "the next call, served: {:?}", next.err());
    }

    #[test]
    fn a_held_read_of_the_list_keeps_recent_on_one_thread() {
        one_thread_through_the_trait(
            "recent files",
            |reads| &reads.list,
            |recent| recent.recent(5),
        );
    }

    #[test]
    fn a_held_start_keeps_watch_on_one_thread() {
        one_thread_through_the_trait(
            "watching recent files",
            |reads| &reads.starts,
            |recent| recent.watch(&[], Box::new(|_item| ())),
        );
    }

    #[test]
    fn a_held_lookup_keeps_thumbnail_on_one_thread() {
        let scratch = Scratch::new();
        let item = scratch.item();
        one_thread_through_the_trait(
            "a recent file's thumbnail",
            |reads| &reads.thumbnails,
            |recent| recent.thumbnail(&item, 128),
        );
    }
}
