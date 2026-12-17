//! The `RecentSources` conformance suite on `eileen-platform`'s `FakeRecentSources`. The fake puts
//! each file a test opens first in its list and hands it to every watch; it keeps one item per
//! opening, hands it to a watch whatever its roots, and keeps no thumbnail, so the cases that need
//! those are broken or unchecked here, each a finding for WP0 (CS6). It knows no files, only the
//! items it is given, so no file of its can be deleted, and keeps no simulated time, so no read
//! of its can pass a deadline (CS13).

use eileen_contracts::ids::{Personal, WallTime};
use eileen_platform::{FakeRecentSources, RecentItem};

use super::broken_at;
use super::recent_suite::{self as suite, Opened, RecentStage};
use super::verdict::{Lacks, Verdict};

/// What the fake lacks, as the cases' verdicts name it.
const NO_THUMBNAIL: &str = "a thumbnail the shell keeps: FakeRecentSources answers None (CS6)";
const NO_FILES: &str =
    "a file its user deletes: FakeRecentSources knows only the items it is given";
const NO_CLOCK: &str = "a read held past its deadline: FakeRecentSources keeps no simulated time, \
                        and its thumbnail takes no deadline (CS13)";

/// When the stage's first file is opened; each later one is opened a second later.
const FIRST_OPENING: WallTime = WallTime(1_792_656_000_000_000);

/// `FakeRecentSources`, with how many files have been opened on it.
#[derive(Debug, Default)]
struct OnTheFake {
    recent: FakeRecentSources,
    openings: i64,
}

impl RecentStage for OnTheFake {
    type Recent = FakeRecentSources;

    fn recent(&self) -> &FakeRecentSources {
        &self.recent
    }

    fn folders(&self) -> [String; 2] {
        ["/home/sam/Documents".to_owned(), "/home/sam/Downloads".to_owned()]
    }

    fn opens(&mut self, folder: &str, name: &str, app: &str) -> Result<Opened, Lacks> {
        self.openings += 1;
        let opened = Opened {
            path: format!("{folder}/{name}"),
            app: Some(app.to_owned()),
            at: WallTime(FIRST_OPENING.0 + self.openings * 1_000_000),
        };
        self.recent.open(RecentItem {
            path: Personal::new(opened.path.clone()),
            app: opened.app.clone(),
            kind: None,
            opened_at: opened.at,
        });
        Ok(opened)
    }

    fn keeps_a_thumbnail(&mut self, _: &Opened, _: u32, _: u32) -> Result<(u32, u32), Lacks> {
        Err(Lacks(NO_THUMBNAIL))
    }

    fn deletes(&mut self, _opened: &Opened) -> Result<(), Lacks> {
        Err(Lacks(NO_FILES))
    }

    fn holds_the_reads(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_CLOCK))
    }

    fn releases_the_reads(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_CLOCK))
    }

    fn unserved(&self, _method: &str) -> Option<Lacks> {
        None
    }
}

#[test]
fn recent_lists_the_files_opened_newest_first() {
    let verdict = suite::recent_lists_the_files_opened_newest_first(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake puts each file it opens first");
}

#[test]
fn recent_keeps_the_newest_limit_items() {
    let verdict = suite::recent_keeps_the_newest_limit_items(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake takes the first items");
}

#[test]
fn recent_lists_a_file_opened_again_once_at_its_last_opening() {
    let mut stage = OnTheFake::default();
    let verdict = suite::recent_lists_a_file_opened_again_once_at_its_last_opening(&mut stage);
    // FIXME(CS6): FakeRecentSources keeps an item per opening, so a file opened twice is listed
    // twice, the second time at an opening that is not its last. The rule is
    // `RecentItem::opened_at`'s doc, "When it was last opened" (docs/wp/WP10-linux.md, Findings
    // for other packages).
    broken_at(&verdict, "listed [");
}

#[test]
fn watch_calls_the_sink_for_a_file_opened_under_its_roots() {
    let verdict =
        suite::watch_calls_the_sink_for_a_file_opened_under_its_roots(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake hands each file it opens to its watches");
}

#[test]
fn watch_leaves_out_a_file_opened_outside_its_roots() {
    let verdict =
        suite::watch_leaves_out_a_file_opened_outside_its_roots(&mut OnTheFake::default());
    // FIXME(CS6): FakeRecentSources::watch ignores its roots and hands every file to the sink.
    // The rule is `RecentSources::watch`'s doc, "every file opened or saved under `roots`".
    broken_at(&verdict, "the sink took ");
}

#[test]
fn dropping_the_watch_ends_its_calls() {
    let verdict = suite::dropping_the_watch_ends_its_calls(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake forgets a sink whose subscription dropped");
}

#[test]
fn thumbnail_fits_edge_px_on_its_longer_side() {
    let verdict = suite::thumbnail_fits_edge_px_on_its_longer_side(&mut OnTheFake::default());
    // FIXME(CS6): the fake answers None for every item, and a test cannot give it a thumbnail.
    assert_eq!(verdict, Verdict::Unchecked(NO_THUMBNAIL), "no thumbnail to check");
}

#[test]
fn thumbnail_keeps_the_shape_of_the_shells_thumbnail() {
    let mut stage = OnTheFake::default();
    let verdict = suite::thumbnail_keeps_the_shape_of_the_shells_thumbnail(&mut stage);
    // FIXME(CS6): as above.
    assert_eq!(verdict, Verdict::Unchecked(NO_THUMBNAIL), "no thumbnail to check");
}

#[test]
fn thumbnail_of_a_file_the_shell_keeps_none_of_is_none() {
    let mut stage = OnTheFake::default();
    let verdict = suite::thumbnail_of_a_file_the_shell_keeps_none_of_is_none(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the fake answers None for every item");
}

#[test]
fn thumbnail_of_an_item_naming_no_file_is_none_or_not_found() {
    let mut stage = OnTheFake::default();
    let verdict = suite::thumbnail_of_an_item_naming_no_file_is_none_or_not_found(&mut stage);
    // FIXME(CS6): judged for a path where no file ever was, then unchecked where the shell would
    // keep the thumbnail of a file deleted since.
    assert_eq!(verdict, Verdict::Unchecked(NO_THUMBNAIL), "none for the path, then no thumbnail");
}

#[test]
fn thumbnail_answers_within_its_deadline() {
    let verdict = suite::thumbnail_answers_within_its_deadline(&mut OnTheFake::default());
    // FIXME(CS6): judged for a file without a thumbnail, then unchecked at one with a thumbnail.
    assert_eq!(verdict, Verdict::Unchecked(NO_THUMBNAIL), "an answer, then no thumbnail");
}

#[test]
fn thumbnail_held_past_its_deadline_is_deadline_exceeded() {
    let mut stage = OnTheFake::default();
    let verdict = suite::thumbnail_held_past_its_deadline_is_deadline_exceeded(&mut stage);
    // FIXME(CS13): the fake keeps no simulated time, so nothing it reads can pass a deadline,
    // which section 3.4 asks of the fakes of the methods that read files.
    assert_eq!(verdict, Verdict::Unchecked(NO_CLOCK), "no read to hold");
}
