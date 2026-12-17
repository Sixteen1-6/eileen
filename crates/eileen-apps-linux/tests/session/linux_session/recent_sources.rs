//! The `RecentSources` conformance suite (`tests/conformance/`, docs/LINUX.md section 6) on
//! `LinuxRecent` in the desktop lane: CI's stage (`tests/it/recent_sources/conformance.rs`) run
//! again on Ubuntu 26.04, over the `recently-used.xbel` of a data folder of the stage's own. No
//! input of the session's reaches it: its `Session` names that folder alone, and the session's own
//! list is left alone. The session has no app that records openings through GTK's recent manager,
//! so the stage records each opening as it does: the file's bookmark keeps its place in the file,
//! is added the first time, and takes the opening's time and app each time, written whole. So it
//! checks `LinuxRecent`'s reading of a list on the lane's image, not the real service: how a
//! session's list is found and what GTK writes there wait for an app on the lane that records its
//! openings. The folder goes when the stage drops, a panicking test's included.
//!
//! Its thumbnail cache, in the stage's cache folder, stays empty: a thumbnail there would have to
//! be one GNOME's thumbnailer made, and the lane runs no program that writes the cache (no file
//! manager such as Nautilus, nor tumbler, among `linux-desktop.yml`'s packages). A thumbnailer
//! alone does not: `gdk-pixbuf-thumbnailer` writes a picture without the `Thumb::URI` and
//! `Thumb::MTime` that GNOME's thumbnail factory adds when it saves one there. So the thumbnail
//! cases that need a thumbnail kept are unchecked here from that step, and those that need none
//! run against the lane's file systems. Nor can the stage hold a read, which needs a hung mount,
//! and the runner allows no mount of the stage's making.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use eileen_apps_linux::{LinuxRecent, RecentlyUsed, Session, ThumbnailCache};
use eileen_contracts::ids::{Date, WallTime};

use super::judged;
use super::recent_suite::{self as suite, Opened, RecentStage};
use super::verdict::{Lacks, Verdict};

/// What the stage lacks, as the cases' verdicts name it.
const NO_THUMBNAILER: &str = "a thumbnail GNOME's thumbnailer made: the lane runs no program \
                              that writes the freedesktop cache";
const NO_HOLD: &str = "a read the stage can hold: only a hung mount holds a thumbnail's reads, \
                       and the runner allows no mount of the stage's making";

/// One file's bookmark: its path, its app, and the openings it was added and last opened at.
struct Bookmark {
    path: String,
    app: String,
    added: i64,
    opened: i64,
}

/// `LinuxRecent` over the list of the stage's data folder, which holds the two folders its files
/// are opened in, and over the empty thumbnail cache of its cache folder, inside the data folder.
struct InTheSession {
    recent: LinuxRecent,
    home: PathBuf,
    bookmarks: Vec<Bookmark>,
    openings: i64,
}

impl InTheSession {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let home = std::env::temp_dir().join(format!("eileen-recent-{}-{n}", std::process::id()));
        for folder in ["Documents", "Downloads"] {
            fs::create_dir_all(home.join(folder)).unwrap();
        }
        let session = Session {
            data_home: Some(home.clone()),
            cache_home: Some(home.join("cache")),
            data_dirs: vec![home.clone()],
            locales: Vec::new(),
            desktops: Vec::new(),
            path: Vec::new(),
        };
        let recent = LinuxRecent::new(RecentlyUsed::for_session(&session).unwrap())
            .with_thumbnails(ThumbnailCache::for_session(&session).unwrap());
        Self { recent, home, bookmarks: Vec::new(), openings: 0 }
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

    fn keeps_a_thumbnail(&mut self, _: &Opened, _: u32, _: u32) -> Result<(u32, u32), Lacks> {
        Err(Lacks(NO_THUMBNAILER))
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
    let found = suite::thumbnail_fits_edge_px_on_its_longer_side(&mut InTheSession::new());
    judged(&found, &Verdict::Unchecked(NO_THUMBNAILER));
}

#[test]
fn thumbnail_keeps_the_shape_of_the_shells_thumbnail() {
    let found = suite::thumbnail_keeps_the_shape_of_the_shells_thumbnail(&mut InTheSession::new());
    judged(&found, &Verdict::Unchecked(NO_THUMBNAILER));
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
    let found = suite::thumbnail_of_an_item_naming_no_file_is_none_or_not_found(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_THUMBNAILER));
}

#[test]
fn thumbnail_answers_within_its_deadline() {
    let found = suite::thumbnail_answers_within_its_deadline(&mut InTheSession::new());
    judged(&found, &Verdict::Unchecked(NO_THUMBNAILER));
}

#[test]
fn thumbnail_held_past_its_deadline_is_deadline_exceeded() {
    let mut stage = InTheSession::new();
    let found = suite::thumbnail_held_past_its_deadline_is_deadline_exceeded(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_HOLD));
}
