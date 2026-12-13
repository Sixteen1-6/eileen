//! The `RecentSources` conformance suite (`tests/conformance/`, docs/LINUX.md section 6) on
//! `LinuxRecent` over a `recently-used.xbel` the stage writes in a folder of its own. An opening
//! is recorded as GTK's recent manager records one: the file's bookmark keeps its place in the
//! file, is added the first time, and takes the opening's time and app each time, written whole.

use std::fmt::Write as _;
use std::fs;

use eileen_apps_linux::{LinuxRecent, RecentlyUsed};
use eileen_contracts::ids::{Date, WallTime};

use crate::conformance::recent_suite::{self as suite, Opened, RecentStage};
use crate::conformance::verdict::{Lacks, Verdict};
use crate::open::Scratch;

/// What `LinuxRecent` does not serve yet, and what the stage lacks, as the cases' verdicts name
/// it.
const WATCH: &str = "watch: LinuxRecent answers Unavailable until phase L2 watches the file with \
                     inotify";
const THUMBNAIL: &str = "thumbnail: LinuxRecent answers Unavailable until phase L2 reads the \
                         freedesktop thumbnail cache";
const NO_CACHE: &str = "a thumbnail in the freedesktop cache: the stage writes none";

/// One file's bookmark: its path, its app, and the openings it was added and last opened at.
struct Bookmark {
    path: String,
    app: String,
    added: i64,
    opened: i64,
}

/// `LinuxRecent` over the bookmark file of a folder of the stage's own, which holds the two
/// folders its files are opened in.
struct OnBookmarkFile {
    recent: LinuxRecent,
    scratch: Scratch,
    bookmarks: Vec<Bookmark>,
    openings: i64,
}

impl OnBookmarkFile {
    fn new() -> Self {
        let scratch = Scratch::new();
        for folder in ["Documents", "Downloads"] {
            fs::create_dir_all(scratch.path().join(folder)).unwrap();
        }
        let list = RecentlyUsed::at(scratch.path().join("recently-used.xbel"));
        Self { recent: LinuxRecent::new(list), scratch, bookmarks: Vec::new(), openings: 0 }
    }

    /// Writes every bookmark to the file, in their order.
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
        fs::write(self.scratch.path().join("recently-used.xbel"), file).unwrap();
    }
}

impl RecentStage for OnBookmarkFile {
    type Recent = LinuxRecent;

    fn recent(&self) -> &LinuxRecent {
        &self.recent
    }

    fn folders(&self) -> [String; 2] {
        ["Documents", "Downloads"]
            .map(|folder| self.scratch.path().join(folder).to_str().unwrap().to_owned())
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

    fn thumbnail_kept(&mut self, _opened: &Opened) -> Result<(u32, u32), Lacks> {
        Err(Lacks(NO_CACHE))
    }

    fn unserved(&self, method: &str) -> Option<Lacks> {
        match method {
            "watch" => Some(Lacks(WATCH)),
            "thumbnail" => Some(Lacks(THUMBNAIL)),
            _ => None,
        }
    }
}

/// The time of the `n`th opening, as the file writes it: a second after the one before, from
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
    let verdict = suite::recent_lists_the_files_opened_newest_first(&mut OnBookmarkFile::new());
    assert_eq!(verdict, Verdict::Kept, "newest first, each with its app and its last opening");
}

#[test]
fn recent_keeps_the_newest_limit_items() {
    let verdict = suite::recent_keeps_the_newest_limit_items(&mut OnBookmarkFile::new());
    assert_eq!(verdict, Verdict::Kept, "the limit cuts the sorted list");
}

#[test]
fn recent_lists_a_file_opened_again_once_at_its_last_opening() {
    let mut stage = OnBookmarkFile::new();
    let verdict = suite::recent_lists_a_file_opened_again_once_at_its_last_opening(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "one bookmark per file, at its newest time");
}

#[test]
fn watch_calls_the_sink_for_a_file_opened_under_its_roots() {
    let verdict =
        suite::watch_calls_the_sink_for_a_file_opened_under_its_roots(&mut OnBookmarkFile::new());
    assert_eq!(verdict, Verdict::Unchecked(WATCH), "Unavailable until phase L2");
}

#[test]
fn watch_leaves_out_a_file_opened_outside_its_roots() {
    let verdict =
        suite::watch_leaves_out_a_file_opened_outside_its_roots(&mut OnBookmarkFile::new());
    assert_eq!(verdict, Verdict::Unchecked(WATCH), "Unavailable until phase L2");
}

#[test]
fn dropping_the_watch_ends_its_calls() {
    let verdict = suite::dropping_the_watch_ends_its_calls(&mut OnBookmarkFile::new());
    assert_eq!(verdict, Verdict::Unchecked(WATCH), "Unavailable until phase L2");
}

#[test]
fn thumbnail_fits_edge_px_on_its_longer_side() {
    let verdict = suite::thumbnail_fits_edge_px_on_its_longer_side(&mut OnBookmarkFile::new());
    assert_eq!(verdict, Verdict::Unchecked(THUMBNAIL), "Unavailable until phase L2");
}
