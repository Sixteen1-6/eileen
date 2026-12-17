//! The conformance suite of `RecentSources` (BUILD.md section 3.4; docs/LINUX.md section 6): one
//! case per rule of the trait's docs and of its `RecentItem`'s, each named after its rule and
//! citing its source, generic over the trait and run on a [`RecentStage`], the place it runs in.
//! It names no type of any one OS and takes and gives plain data, so it moves to `eileen-platform`
//! unchanged, for every implementation to run.
//!
//! A case ends at the first step that breaks its rule or that its stage lacks, or at a call to a
//! method that the stage says its implementation does not serve yet, when that call answers
//! `Unavailable`. It waits only for what it or its stage caused, with no timer of its own: an item
//! that never reaches a sink holds the case until the test harness's timeout.

use std::sync::mpsc::{Receiver, sync_channel};

use eileen_contracts::ids::WallTime;
use eileen_platform::{PlatformError, RecentItem, RecentSources, Subscription};

use super::verdict::{Lacks, Verdict, check, failed, verdict};

/// A file its user opened, as the stage recorded the opening: what the trait should report of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    /// Its path.
    pub path: String,
    /// The app that opened it.
    pub app: Option<String>,
    /// When.
    pub at: WallTime,
}

/// Where a case runs: the implementation, and the files around it, which the stage opens as their
/// user would, with the OS recording each opening.
pub trait RecentStage {
    /// The implementation under test.
    type Recent: RecentSources;

    /// The implementation.
    fn recent(&self) -> &Self::Recent;

    /// Two folders the stage opens files in, neither inside the other.
    fn folders(&self) -> [String; 2];

    /// Its user opens the file `name` in `folder` with the app `app`, later than every opening
    /// before; answers the opening as the OS recorded it. A file opened again keeps the newest.
    fn opens(&mut self, folder: &str, name: &str, app: &str) -> Result<Opened, Lacks>;

    /// The width and height of the thumbnail the shell keeps of a file the stage opened, which a
    /// stage that keeps one makes larger than any edge a case asks for.
    fn thumbnail_kept(&mut self, opened: &Opened) -> Result<(u32, u32), Lacks>;

    /// Why the implementation does not serve `method`, named as the trait names it, yet: it then
    /// answers `Unavailable`, and a case that calls it is unchecked from there. `None` when it
    /// serves it.
    fn unserved(&self, method: &str) -> Option<Lacks>;
}

/// The files a case opens, in order, each with the app that opens it.
const FILES: [(&str, &str); 3] =
    [("notes.txt", "Text Editor"), ("budget.ods", "Spreadsheet"), ("beach.png", "Image Viewer")];

/// The edge a case asks a thumbnail to fit.
const EDGE: u32 = 96;

/// How many items a case's sink keeps unread, at most: far more than any case causes.
const SINK_BOUND: usize = 64;

/// `recent`: "The most recent `limit` items, newest first", each with what `RecentItem`'s fields
/// say: "Its path", "The app that opened it, when known" and "When it was last opened".
pub fn recent_lists_the_files_opened_newest_first<S: RecentStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let opened = opened_files(stage)?;
        let listed = stage.recent().recent(usize::MAX).map_err(failed("recent"))?;
        let ours = among(&listed, &opened);
        let newest_first: Vec<Opened> = opened.iter().rev().cloned().collect();
        check(ours == newest_first, || format!("listed {ours:?}, not {newest_first:?}"))
    })
}

/// `recent`, the limit: "The most recent `limit` items" are the first `limit` of the whole list,
/// and no item it leaves out was opened later than one it keeps.
pub fn recent_keeps_the_newest_limit_items<S: RecentStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let opened = opened_files(stage)?;
        let all = stage.recent().recent(usize::MAX).map_err(failed("recent"))?;
        let ours = among(&all, &opened).len();
        check(ours == opened.len(), || {
            format!("{ours} of the {} files opened listed", FILES.len())
        })?;
        for limit in [0, 1, 2] {
            let kept = stage.recent().recent(limit).map_err(failed("recent"))?;
            let newest = all.get(..limit).unwrap_or_default();
            check(kept == newest, || format!("a limit of {limit} kept {kept:?}, not {newest:?}"))?;
            let oldest_kept = kept.iter().map(|item| item.opened_at).min();
            let left_out = all.get(limit..).unwrap_or_default();
            let later =
                left_out.iter().find(|item| oldest_kept.is_some_and(|at| item.opened_at > at));
            check(later.is_none(), || {
                format!("a limit of {limit} left out {later:?}, opened after what it kept")
            })?;
        }
        Ok(())
    })
}

/// `RecentItem::opened_at`: "When it was last opened." A file opened again is listed once, at its
/// last opening, ahead of a file opened between the two.
pub fn recent_lists_a_file_opened_again_once_at_its_last_opening<S: RecentStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let [folder, _] = stage.folders();
        let [(first, app), (second, other), _] = FILES;
        let earlier = stage.opens(&folder, first, app)?;
        let between = stage.opens(&folder, second, other)?;
        let again = stage.opens(&folder, first, app)?;
        let listed = stage.recent().recent(usize::MAX).map_err(failed("recent"))?;
        let ours = among(&listed, &[earlier, between.clone()]);
        let expected = [again, between];
        check(ours == expected, || format!("listed {ours:?}, not {expected:?}"))
    })
}

/// `watch`: "Calls `sink` for every file opened or saved under `roots`." A file opened in a root
/// reaches the sink.
pub fn watch_calls_the_sink_for_a_file_opened_under_its_roots<S: RecentStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let [inside, _] = stage.folders();
        let (_watch, items) = watched(stage, &inside)?;
        let opened = stage.opens(&inside, "draft.txt", "Text Editor")?;
        awaited(&items, &opened.path).map(drop)
    })
}

/// `watch`, the roots: a file opened outside every root does not reach the sink, which by the time
/// a file opened in a root after it arrives has not had it.
pub fn watch_leaves_out_a_file_opened_outside_its_roots<S: RecentStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let [inside, outside] = stage.folders();
        let (_watch, items) = watched(stage, &inside)?;
        let away = stage.opens(&outside, "elsewhere.txt", "Text Editor")?;
        let near = stage.opens(&inside, "draft.txt", "Text Editor")?;
        let before = awaited(&items, &near.path)?;
        check(before.iter().all(|item| *item.path.get() != away.path), || {
            format!("the sink took {}, opened outside its roots", away.path)
        })
    })
}

/// `Subscription`: "dropping it unsubscribes". A file opened after the drop reaches a watch still
/// there, and the one that dropped has not had it.
pub fn dropping_the_watch_ends_its_calls<S: RecentStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let [inside, _] = stage.folders();
        let (dropped, gone) = watched(stage, &inside)?;
        let (_kept, items) = watched(stage, &inside)?;
        drop(dropped);
        let opened = stage.opens(&inside, "draft.txt", "Text Editor")?;
        awaited(&items, &opened.path)?;
        let late: Vec<RecentItem> =
            gone.try_iter().filter(|item| *item.path.get() == opened.path).collect();
        check(late.is_empty(), || format!("the dropped watch's sink still took {late:?}"))
    })
}

/// `thumbnail`: "The shell's thumbnail of `item`, at most `edge_px` on its longer side." A file
/// whose thumbnail the shell keeps, larger than the edge asked, has one that fits it.
pub fn thumbnail_fits_edge_px_on_its_longer_side<S: RecentStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let [folder, _] = stage.folders();
        let [_, _, (image, app)] = FILES;
        let opened = stage.opens(&folder, image, app)?;
        let listed = stage.recent().recent(usize::MAX).map_err(failed("recent"))?;
        let found = listed.iter().find(|item| *item.path.get() == opened.path);
        let item = found.ok_or_else(|| Verdict::Broken(format!("{opened:?} is not listed")))?;
        let unserved = stage.unserved("thumbnail");
        let thumbnail = served(stage.recent().thumbnail(item, EDGE), "thumbnail", unserved)?;
        let kept = stage.thumbnail_kept(&opened)?;
        let Some(thumbnail) = thumbnail else {
            return Err(Verdict::Broken(format!("no thumbnail, where the shell keeps {kept:?}")));
        };
        let (width, height) = (thumbnail.width(), thumbnail.height());
        check(width.max(height) <= EDGE && width.min(height) > 0, || {
            format!("a thumbnail of {width}x{height} for an edge of {EDGE}")
        })
    })
}

/// The stage opens each of [`FILES`] in its first folder, in order; answers the openings.
fn opened_files<S: RecentStage>(stage: &mut S) -> Result<Vec<Opened>, Verdict> {
    let [folder, _] = stage.folders();
    let mut opened = Vec::new();
    for (name, app) in FILES {
        opened.push(stage.opens(&folder, name, app)?);
    }
    Ok(opened)
}

/// The items of `listed` whose paths are among those of `opened`, in the listed order, as
/// openings.
fn among(listed: &[RecentItem], opened: &[Opened]) -> Vec<Opened> {
    listed
        .iter()
        .filter(|item| opened.iter().any(|file| file.path == *item.path.get()))
        .map(|item| Opened {
            path: item.path.get().clone(),
            app: item.app.clone(),
            at: item.opened_at,
        })
        .collect()
}

/// A watch of `root`, and where its sink sends each item.
fn watched<S: RecentStage>(
    stage: &S,
    root: &str,
) -> Result<(Subscription, Receiver<RecentItem>), Verdict> {
    let (sender, items) = sync_channel(SINK_BOUND);
    let sink = Box::new(move |item| {
        // A full channel drops the item: no case causes that many.
        let _ignored = sender.try_send(item);
    });
    let watch = stage.recent().watch(&[root.to_owned()], sink);
    Ok((served(watch, "watch", stage.unserved("watch"))?, items))
}

/// Waits for an item with the path `path`; answers the items that came before it.
fn awaited(items: &Receiver<RecentItem>, path: &str) -> Result<Vec<RecentItem>, Verdict> {
    let mut before = Vec::new();
    loop {
        let Ok(item) = items.recv() else {
            return Err(Verdict::Broken(format!("the sink was dropped before {path} reached it")));
        };
        if *item.path.get() == path {
            return Ok(before);
        }
        before.push(item);
    }
}

/// What a call's answer means where the implementation may not serve the method yet: when the
/// stage says so (`unserved`) and the answer is `Unavailable`, the case is unchecked from there,
/// naming why; any other error breaks the rule.
fn served<T>(
    answer: Result<T, PlatformError>,
    call: &'static str,
    unserved: Option<Lacks>,
) -> Result<T, Verdict> {
    answer.map_err(|error| match (unserved, &error) {
        (Some(lacks), PlatformError::Unavailable { .. }) => lacks.into(),
        _ => failed(call)(error),
    })
}
