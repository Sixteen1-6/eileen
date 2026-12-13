//! The `RecentSources` conformance suite on `eileen-platform`'s `FakeRecentSources`. The fake puts
//! each file a test opens first in its list and hands it to every watch; it keeps one item per
//! opening, hands it to a watch whatever its roots, and keeps no thumbnail, so the cases that need
//! those are broken or unchecked here, each a finding for WP0 (CS6).

use eileen_contracts::ids::{Personal, WallTime};
use eileen_platform::{FakeRecentSources, RecentItem};

use super::recent_suite::{self as suite, Opened, RecentStage};
use super::verdict::{Lacks, Verdict};

/// What the fake lacks, as the cases' verdicts name it.
const NO_THUMBNAIL: &str = "a thumbnail the shell keeps: FakeRecentSources answers None (CS6)";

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

    fn thumbnail_kept(&mut self, _opened: &Opened) -> Result<(u32, u32), Lacks> {
        Err(Lacks(NO_THUMBNAIL))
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
    assert!(
        matches!(verdict, Verdict::Broken(_)),
        "the fake breaks this rule until WP0 changes it: {verdict:?}"
    );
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
    assert!(
        matches!(verdict, Verdict::Broken(_)),
        "the fake breaks this rule until WP0 changes it: {verdict:?}"
    );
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
