//! The `RecentSources` conformance suite (`tests/conformance/`, docs/LINUX.md section 6) on
//! `LinuxRecent` in the desktop lane: CI's stage (`tests/it/recent_sources/conformance.rs`) run
//! again on Ubuntu 26.04, over the `recently-used.xbel` of a data folder of the stage's own, with
//! its thumbnails from the session's thumbnailer once the session has one.
//!
//! The list is still the stage's own: its `Session` names that folder alone for data, and the
//! session's own list is left alone. The session has no app that records openings through GTK's
//! recent manager, so the stage records each opening as it does: the file's bookmark keeps its
//! place in the file, is added the first time, and takes the opening's time and app each time,
//! written whole. So it checks `LinuxRecent`'s reading of a list on the lane's image, not the real
//! service: how a session's list is found and what GTK writes there wait for an app on the lane
//! that records its openings. The folder goes when the stage drops, a panicking test's included.
//!
//! The thumbnails come from the session's thumbnailer, whatever owns
//! `org.freedesktop.thumbnails.Thumbnailer1`, when the session bus has it or can start it
//! (`ListActivatableNames`), as a connection of the test's own asks. The `Session` then takes the
//! session's own cache home, `$XDG_CACHE_HOME`, which `session.sh` makes fresh, and where a
//! thumbnailer the bus starts writes, as it starts with the bus's environment. To keep a thumbnail
//! the stage writes a PNG picture of the size asked at the opened file's path, has the thumbnailer
//! `Queue` its `normal` thumbnail, which fits 128 pixels, more than the suite's edge, waits for
//! `Ready` naming the file, and answers the size of the thumbnail it wrote. The file's URI is
//! `file://` and its path as it is: the stage's paths hold ASCII letters, digits and `-._/` alone,
//! which `GLib`'s URIs and `LinuxRecent`'s keep, so it names the thumbnail `LinuxRecent` looks
//! for, where a URI written otherwise would name another and break a case, not leave it
//! unchecked. The wait has no timer of its own: the `linux-session` profile's slow timeout ends one
//! that never ends. The stage removes each thumbnail file the thumbnailer wrote for it when it
//! drops, a panicking test's included: the files new in the cache's size folders after a wait,
//! which are the stage's, since the profile runs one test at a time.
//!
//! The four cases that need a thumbnail kept expect it kept where the bus names a thumbnailer and
//! unchecked from that step where it names none, as on the lane today, which installs none; each
//! says which on its standard error, which nextest shows for a passing test only with
//! `--success-output`. So where the bus names a thumbnailer that fails, the step fails and the
//! case is never left unchecked: with its `Error`, with the bus's answer where its start fails at
//! once, and with zbus's timeout at [`CALL_TIMEOUT`] where its start hangs. The lane's would be
//! tumbler, XFCE's thumbnailer, which writes the same freedesktop cache with `Thumb::URI` and
//! `Thumb::MTime`, but its `Thumb::MTime` holds the microseconds after the seconds, which the
//! standard's whole seconds and `GLib`'s check, which `LinuxRecent` keeps, refuse: with tumbler
//! the four, each of which reads a thumbnail back, break there, finding none, until
//! `LinuxRecent` reads that form too (WP10's record, Surprises). GNOME 50 makes its thumbnails
//! with its own thumbnail factory, inside its apps and through no service of the bus, and the
//! factory, not the thumbnailer program it runs, adds those keys, so the cache as GNOME writes it
//! stays for the attended desktop. Nor can the stage hold a read, which needs a hung mount, and
//! the runner allows no mount of the stage's making.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use eileen_apps_linux::{LinuxRecent, RecentlyUsed, Session, ThumbnailCache};
use eileen_contracts::ids::{Date, WallTime};
use eileen_dbus_linux::session_bus_within;
use eileen_dbus_linux::testing::next_message;
use image::{ImageFormat, Rgb, RgbImage};
use zbus::fdo::DBusProxy;
use zbus::message::Type;
use zbus::names::{BusName, MemberName};
use zbus::{MatchRule, Message, MessageStream};

use super::judged;
use super::recent_suite::{self as suite, Opened, RecentStage};
use super::verdict::{Lacks, Verdict};

/// What the stage lacks, as the cases' verdicts name it.
const NO_THUMBNAILER: &str = "a thumbnailer on the session bus: it has no \
                              org.freedesktop.thumbnails.Thumbnailer1 and can start none";
const NO_HOLD: &str = "a read the stage can hold: only a hung mount holds a thumbnail's reads, \
                       and the runner allows no mount of the stage's making";

/// The thumbnailer's name, its object and its interface (the freedesktop thumbnail management
/// D-Bus specification).
const THUMBNAILER: &str = "org.freedesktop.thumbnails.Thumbnailer1";
const THUMBNAILER_PATH: &str = "/org/freedesktop/thumbnails/Thumbnailer1";

/// The size the stage asks the thumbnailer for: `normal`, whose thumbnails fit 128 pixels, more
/// than the suite's edge, so the suite's shapes keep a thumbnail larger than that edge.
const FLAVOR: &str = "normal";

/// The thumbnail standard's size folders, in one of which a thumbnailer writes each thumbnail.
const FLAVORS: [&str; 4] = ["normal", "large", "x-large", "xx-large"];

/// The bound of each call to the session bus, zbus's own: the session bus gives a service it
/// starts 120 s (`service_start_timeout` in its `session.conf`), so a thumbnailer whose start
/// hangs fails the step here, with zbus's timeout, the test's first call to it ending the test
/// within the profile's 60 s. Only a start that fails at once fails it with the bus's answer.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// One file's bookmark: its path, its app, and the openings it was added and last opened at.
struct Bookmark {
    path: String,
    app: String,
    added: i64,
    opened: i64,
}

/// `LinuxRecent` over the list of the stage's data folder, which holds the two folders its files
/// are opened in, and over the session's thumbnail cache, where the session's thumbnailer writes,
/// or, where the session has none, the empty cache of the stage's cache folder, inside the data
/// folder.
struct InTheSession {
    recent: LinuxRecent,
    home: PathBuf,
    bookmarks: Vec<Bookmark>,
    openings: i64,
    /// The session's thumbnailer, and the cache it writes in.
    thumbnailer: Option<(Thumbnailer, PathBuf)>,
    /// The thumbnail files the thumbnailer wrote for the stage.
    thumbnails: Vec<PathBuf>,
}

impl InTheSession {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let home = std::env::temp_dir().join(format!("eileen-recent-{}-{n}", std::process::id()));
        for folder in ["Documents", "Downloads"] {
            fs::create_dir_all(home.join(folder)).unwrap();
        }
        let thumbnailer = Thumbnailer::of_the_session();
        let cache_home = if thumbnailer.is_some() {
            Session::from_env().cache_home.unwrap()
        } else {
            home.join("cache")
        };
        let session = Session {
            data_home: Some(home.clone()),
            cache_home: Some(cache_home.clone()),
            data_dirs: vec![home.clone()],
            locales: Vec::new(),
            desktops: Vec::new(),
            path: Vec::new(),
        };
        let recent = LinuxRecent::new(RecentlyUsed::for_session(&session).unwrap())
            .with_thumbnails(ThumbnailCache::for_session(&session).unwrap());
        let thumbnailer =
            thumbnailer.map(|thumbnailer| (thumbnailer, cache_home.join("thumbnails")));
        Self {
            recent,
            home,
            bookmarks: Vec::new(),
            openings: 0,
            thumbnailer,
            thumbnails: Vec::new(),
        }
    }

    /// What a case that needs a thumbnail kept is to find: kept where the session has a
    /// thumbnailer, else unchecked from that step. Says which on standard error.
    fn expected_with_thumbnails(&self) -> Verdict {
        if self.thumbnailer.is_some() {
            eprintln!("the session's {THUMBNAILER} makes the stage's thumbnails");
            Verdict::Kept
        } else {
            eprintln!("the session has no {THUMBNAILER}, so the stage keeps no thumbnail");
            Verdict::Unchecked(NO_THUMBNAILER)
        }
    }

    /// Writes every bookmark to the list, in their order.
    fn write(&self) {
        let mut file = String::from(concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xbel version=\"1.0\" ",
            "xmlns:bookmark=\"http://www.freedesktop.org/standards/desktop-bookmarks\">\n",
        ));
        for mark in &self.bookmarks {
            let (added, opened) = (stamp(mark.added), stamp(mark.opened));
            write!(
                file,
                "<bookmark href=\"file://{}\" added=\"{added}\" modified=\"{opened}\" \
                 visited=\"{opened}\">\n  <info><metadata owner=\"http://freedesktop.org\">\
                 <bookmark:applications>\n    <bookmark:application name=\"{}\" \
                 exec=\"app %u\" modified=\"{opened}\" count=\"1\"/>\n  \
                 </bookmark:applications></metadata></info>\n</bookmark>\n",
                mark.path, mark.app
            )
            .unwrap();
        }
        file.push_str("</xbel>\n");
        fs::write(self.home.join("recently-used.xbel"), file).unwrap();
    }
}

impl Drop for InTheSession {
    fn drop(&mut self) {
        for thumbnail in &self.thumbnails {
            let _ignored = fs::remove_file(thumbnail);
        }
        let _ignored = fs::remove_dir_all(&self.home);
    }
}

impl RecentStage for InTheSession {
    type Recent = LinuxRecent;

    fn recent(&self) -> &LinuxRecent {
        &self.recent
    }

    fn folders(&self) -> [String; 2] {
        ["Documents", "Downloads"].map(|folder| self.home.join(folder).to_str().unwrap().to_owned())
    }

    fn opens(&mut self, folder: &str, name: &str, app: &str) -> Result<Opened, Lacks> {
        self.openings += 1;
        let path = format!("{folder}/{name}");
        fs::write(&path, "a fixture document").unwrap();
        let opened = self.openings;
        if let Some(mark) = self.bookmarks.iter_mut().find(|mark| mark.path == path) {
            (mark.app, mark.opened) = (app.to_owned(), opened);
        } else {
            let mark = Bookmark { path: path.clone(), app: app.to_owned(), added: opened, opened };
            self.bookmarks.push(mark);
        }
        self.write();
        Ok(Opened { path, app: Some(app.to_owned()), at: at(opened) })
    }

    fn keeps_a_thumbnail(
        &mut self,
        opened: &Opened,
        width: u32,
        height: u32,
    ) -> Result<(u32, u32), Lacks> {
        let (thumbnailer, cache) = self.thumbnailer.as_ref().ok_or(Lacks(NO_THUMBNAILER))?;
        let picture = RgbImage::from_pixel(width, height, Rgb([40, 120, 200]));
        picture.save_with_format(&opened.path, ImageFormat::Png).unwrap();
        let before = cached(cache);
        thumbnailer.make(&uri(&opened.path));
        let made: Vec<PathBuf> = cached(cache).difference(&before).cloned().collect();
        self.thumbnails.extend(made.iter().cloned());
        let folder = cache.join(FLAVOR);
        let ours: Vec<&PathBuf> =
            made.iter().filter(|file| file.parent() == Some(&folder)).collect();
        let [thumbnail] = ours[..] else {
            panic!(
                "the thumbnailer wrote {made:?} for {}, not one {FLAVOR} thumbnail",
                opened.path
            );
        };
        Ok(image::image_dimensions(thumbnail).unwrap())
    }

    fn deletes(&mut self, opened: &Opened) -> Result<(), Lacks> {
        fs::remove_file(&opened.path).unwrap();
        Ok(())
    }

    fn holds_the_reads(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_HOLD))
    }

    fn releases_the_reads(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_HOLD))
    }

    fn unserved(&self, _method: &str) -> Option<Lacks> {
        None
    }
}

/// The session's thumbnailer, reached through a session connection of the test's own on a
/// runtime of its own.
struct Thumbnailer {
    runtime: tokio::runtime::Runtime,
    /// `None` only while it drops.
    session: Option<zbus::Connection>,
}

impl Thumbnailer {
    /// The session's thumbnailer: `None` when the session bus has no [`THUMBNAILER`] and can
    /// start none.
    fn of_the_session() -> Option<Self> {
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
        let runtime = runtime.unwrap();
        let session = Some(runtime.block_on(session_bus_within(CALL_TIMEOUT)).unwrap());
        let thumbnailer = Self { runtime, session };
        let there = thumbnailer.run(|session| async move {
            let bus = DBusProxy::new(&session).await.unwrap();
            let owned = bus.name_has_owner(BusName::try_from(THUMBNAILER).unwrap()).await.unwrap();
            let startable = bus.list_activatable_names().await.unwrap();
            owned || startable.iter().any(|name| name.as_str() == THUMBNAILER)
        });
        there.then_some(thumbnailer)
    }

    /// Runs `work` on the test's own connection, inside its runtime.
    fn run<T, F: Future<Output = T>>(&self, work: impl FnOnce(zbus::Connection) -> F) -> T {
        self.runtime.block_on(work(self.session.clone().unwrap()))
    }

    /// Has the thumbnailer make the [`FLAVOR`] thumbnail of the PNG picture at `uri`, and waits
    /// for `Ready` naming it. Its `Error` for the request, or the request's end with neither,
    /// fails the step, as does the bus's error for the call or zbus's timeout.
    fn make(&self, uri: &str) {
        self.run(|session| async move {
            let rule = MatchRule::builder()
                .msg_type(Type::Signal)
                .sender(THUMBNAILER)
                .path(THUMBNAILER_PATH)
                .interface(THUMBNAILER)
                .build()
                .unwrap();
            // Before the call, so that no signal of the request comes before the stream.
            let mut signals = MessageStream::for_match_rule(rule, &session, None).await.unwrap();
            let request = (vec![uri], vec!["image/png"], FLAVOR, "default", 0_u32);
            let reply = session
                .call_method(
                    Some(THUMBNAILER),
                    THUMBNAILER_PATH,
                    Some(THUMBNAILER),
                    "Queue",
                    &request,
                )
                .await
                .unwrap();
            let handle: u32 = reply.body().deserialize().unwrap();
            while !ready(&next_message(&mut signals).await, handle, uri) {}
        });
    }
}

impl Drop for Thumbnailer {
    fn drop(&mut self) {
        // The connection ends inside its runtime's context.
        if let Some(session) = self.session.take() {
            let _context = self.runtime.enter();
            drop(session);
        }
    }
}

/// Whether the thumbnailer's `signal` says that the thumbnail of `uri`, which the request
/// `handle` asked for, is ready. Fails the step on its `Error` for the request, naming its
/// message, and on the request's `Finished` before then.
fn ready(signal: &Message, handle: u32, uri: &str) -> bool {
    let header = signal.header();
    let body = signal.body();
    match header.member().map(MemberName::as_str) {
        Some("Ready") => {
            let (_handle, uris): (u32, Vec<String>) = body.deserialize().unwrap();
            uris.iter().any(|ready| ready == uri)
        }
        Some("Error") => {
            let (failed, uris, code, message): (u32, Vec<String>, i32, String) =
                body.deserialize().unwrap();
            let ours = failed == handle || uris.iter().any(|failed| failed == uri);
            assert!(!ours, "the thumbnailer's Error {code} for {uri}: {message}");
            false
        }
        Some("Finished") => {
            let finished: u32 = body.deserialize().unwrap();
            assert_ne!(finished, handle, "the thumbnailer finished {uri} with no Ready or Error");
            false
        }
        _ => false,
    }
}

/// The `file:` URI of `path`, as `GLib` and `LinuxRecent` write it: `file://` and the path as it
/// is, since the stage's paths hold ASCII letters, digits and `-._/` alone, which both keep.
fn uri(path: &str) -> String {
    let kept = path.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-._/".contains(&byte));
    assert!(kept, "{path} holds a byte a file URI escapes");
    format!("file://{path}")
}

/// Every file in the size folders of the thumbnail cache `cache`.
fn cached(cache: &Path) -> BTreeSet<PathBuf> {
    let folders = FLAVORS.iter().filter_map(|flavor| fs::read_dir(cache.join(flavor)).ok());
    folders.flatten().map(|entry| entry.unwrap().path()).collect()
}

/// The time of the `n`th opening, as the list writes it: a second after the one before, from
/// 2026-10-21T08:00:00Z.
fn stamp(n: i64) -> String {
    format!("2026-10-21T08:{:02}:{:02}Z", n / 60, n % 60)
}

/// The time of the `n`th opening, as the trait gives it.
fn at(n: i64) -> WallTime {
    let days = "2026-10-21".parse::<Date>().unwrap().days_since_epoch();
    WallTime((days * 86_400 + 8 * 3_600 + n) * 1_000_000)
}

#[test]
fn recent_lists_the_files_opened_newest_first() {
    let found = suite::recent_lists_the_files_opened_newest_first(&mut InTheSession::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn recent_keeps_the_newest_limit_items() {
    let found = suite::recent_keeps_the_newest_limit_items(&mut InTheSession::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn recent_lists_a_file_opened_again_once_at_its_last_opening() {
    let mut stage = InTheSession::new();
    let found = suite::recent_lists_a_file_opened_again_once_at_its_last_opening(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn watch_calls_the_sink_for_a_file_opened_under_its_roots() {
    let found =
        suite::watch_calls_the_sink_for_a_file_opened_under_its_roots(&mut InTheSession::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn watch_leaves_out_a_file_opened_outside_its_roots() {
    let found = suite::watch_leaves_out_a_file_opened_outside_its_roots(&mut InTheSession::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn dropping_the_watch_ends_its_calls() {
    let found = suite::dropping_the_watch_ends_its_calls(&mut InTheSession::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn thumbnail_fits_edge_px_on_its_longer_side() {
    let mut stage = InTheSession::new();
    let expected = stage.expected_with_thumbnails();
    let found = suite::thumbnail_fits_edge_px_on_its_longer_side(&mut stage);
    judged(&found, &expected);
}

#[test]
fn thumbnail_keeps_the_shape_of_the_shells_thumbnail() {
    let mut stage = InTheSession::new();
    let expected = stage.expected_with_thumbnails();
    let found = suite::thumbnail_keeps_the_shape_of_the_shells_thumbnail(&mut stage);
    judged(&found, &expected);
}

#[test]
fn thumbnail_of_a_file_the_shell_keeps_none_of_is_none() {
    let found =
        suite::thumbnail_of_a_file_the_shell_keeps_none_of_is_none(&mut InTheSession::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn thumbnail_of_an_item_naming_no_file_is_none_or_not_found() {
    let mut stage = InTheSession::new();
    let expected = stage.expected_with_thumbnails();
    let found = suite::thumbnail_of_an_item_naming_no_file_is_none_or_not_found(&mut stage);
    judged(&found, &expected);
}

#[test]
fn thumbnail_answers_within_its_deadline() {
    let mut stage = InTheSession::new();
    let expected = stage.expected_with_thumbnails();
    let found = suite::thumbnail_answers_within_its_deadline(&mut stage);
    judged(&found, &expected);
}

#[test]
fn thumbnail_held_past_its_deadline_is_deadline_exceeded() {
    let mut stage = InTheSession::new();
    let found = suite::thumbnail_held_past_its_deadline_is_deadline_exceeded(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_HOLD));
}
