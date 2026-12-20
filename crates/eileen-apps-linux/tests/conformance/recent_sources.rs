//! The conformance suite of `RecentSources` (BUILD.md section 3.4; docs/LINUX.md section 6): one
//! case per rule of the trait's docs and of its `RecentItem`'s, of section 3.4's for a method that
//! reads a file another machine may hold, and of `PlatformError`'s docs where they say which error
//! a case takes, each named after its rule and citing its source, generic over the trait and run
//! on a [`RecentStage`], the place it runs in. It names no type of any one OS and takes and gives
//! plain data, so it moves to `eileen-platform` unchanged, for every implementation to run.
//!
//! A case ends at the first step that breaks its rule or that its stage lacks, or at a call to a
//! method that the stage says its implementation does not serve yet, when that call answers
//! `Unavailable`. It waits only for what it or its stage caused, with no timer of its own: an item
//! that never reaches a sink holds the case until the test harness's timeout. `thumbnail` takes
//! no deadline yet, though section 3.4 gives it the caller's (CS13 in docs/wp/WP10-linux.md), so
//! its deadline cases keep the implementation's own.

use std::sync::mpsc::{Receiver, sync_channel};

use eileen_contracts::ids::{Personal, WallTime};
use eileen_platform::{PlatformError, RecentItem, RecentSources, RgbaImage, Subscription};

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

    /// The shell keeps a thumbnail of the file the stage opened, as its thumbnailer makes one of a
    /// picture `width` by `height` pixels; answers the thumbnail's width and height, which keep the
    /// picture's shape and, for the shapes a case asks for, are larger than [`EDGE`].
    fn keeps_a_thumbnail(
        &mut self,
        opened: &Opened,
        width: u32,
        height: u32,
    ) -> Result<(u32, u32), Lacks>;

    /// Its user deletes the file the stage opened, which leaves the record of the opening, and
    /// the shell's thumbnail of the file where it keeps one, as a desktop does.
    fn deletes(&mut self, opened: &Opened) -> Result<(), Lacks>;

    /// Every read of the stage's files and of the shell's thumbnails stops answering, as reads a
    /// hung network or FUSE mount holds, until [`Self::releases_the_reads`] or the stage drops.
    fn holds_the_reads(&mut self) -> Result<(), Lacks>;

    /// The held reads answer, and so does every read after them.
    fn releases_the_reads(&mut self) -> Result<(), Lacks>;

    /// Why the implementation does not serve `method`, named as the trait names it, yet: it then
    /// answers `Unavailable`, and a case that calls it is unchecked from there. `None` when it
    /// serves it.
    fn unserved(&self, method: &str) -> Option<Lacks>;
}

/// The files a case opens, in order, each with the app that opens it.
const FILES: [(&str, &str); 3] =
    [("notes.txt", "Text Editor"), ("budget.ods", "Spreadsheet"), ("beach.png", "Image Viewer")];

/// The picture whose thumbnail a case asks the shell to keep, besides `beach.png`, with its app.
const PORTRAIT: (&str, &str) = ("portrait.png", "Image Viewer");

/// The edge a case asks a thumbnail to fit.
const EDGE: u32 = 96;

/// The edges a case asks a thumbnail to fit, from a pixel to more than any the shell keeps.
const EDGES: [u32; 3] = [1, EDGE, 4096];

/// The shape of a picture whose thumbnail a case asks the shell to keep, wider than tall and
/// larger than [`EDGE`] on its longer side.
const WIDE: (u32, u32) = (256, 144);

/// The same, taller than wide.
const TALL: (u32, u32) = (150, 200);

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
/// whose thumbnail the shell keeps has one at each edge asked, from a pixel to more than the
/// shell's own, and it fits that edge. An edge of 0 fits no pixel, so it has no thumbnail with
/// one, and an implementation may refuse it as "An argument the implementation cannot use"
/// (`PlatformError::Invalid`).
pub fn thumbnail_fits_edge_px_on_its_longer_side<S: RecentStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let [_, _, picture] = FILES;
        let (_, item, kept) = with_a_thumbnail(stage, picture, WIDE)?;
        for edge in EDGES {
            let (width, height) = found(stage, &item, edge, kept)?;
            check(width.max(height) <= edge && width.min(height) > 0, || {
                format!("a thumbnail of {width}x{height} for an edge of {edge}")
            })?;
        }
        let none = thumbnail(stage, &item, 0)?;
        let fits = match &none {
            Ok(Some(image)) => image.width().max(image.height()) == 0,
            Ok(None) | Err(PlatformError::Invalid { .. }) => true,
            Err(_) => false,
        };
        check(fits, || format!("an edge of 0 answered {}", shown(&none)))
    })
}

/// `thumbnail`: "The shell's thumbnail of `item`, at most `edge_px` on its longer side." The edge
/// bounds the longer side alone, so the answer is the shell's thumbnail scaled to fit, its shape
/// kept to the pixel, neither squared, stretched nor turned: for a thumbnail wider than tall, and
/// for one taller than wide.
pub fn thumbnail_keeps_the_shape_of_the_shells_thumbnail<S: RecentStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let [_, _, wide] = FILES;
        for (picture, shape) in [(wide, WIDE), (PORTRAIT, TALL)] {
            let (_, item, kept) = with_a_thumbnail(stage, picture, shape)?;
            let (width, height) = found(stage, &item, EDGE, kept)?;
            check(same_shape(kept, (width, height)), || {
                let (kept_width, kept_height) = kept;
                format!(
                    "a thumbnail of {width}x{height} for an edge of {EDGE}, where the shell keeps \
                     {kept_width}x{kept_height}"
                )
            })?;
        }
        Ok(())
    })
}

/// `thumbnail` answers `Option<RgbaImage>`: the shell's thumbnail of `item`, and none for a file
/// the shell keeps no thumbnail of, such as a recent file no thumbnailer has made one of.
pub fn thumbnail_of_a_file_the_shell_keeps_none_of_is_none<S: RecentStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let item = plain_file(stage)?;
        let answer = thumbnail(stage, &item, EDGE)?;
        check(matches!(answer, Ok(None)), || {
            let path = item.path.get();
            format!(
                "thumbnail of {path}, of which the shell keeps none, answered {}",
                shown(&answer)
            )
        })
    })
}

/// `thumbnail` of an item that names no file of the user's: a path where no file ever was, and a
/// recent file deleted since `recent` listed it, whose thumbnail the shell still keeps, as the
/// case finds before the file goes. The trait's doc does not say what such an item answers (CS14
/// in docs/wp/WP10-linux.md). None, as `Option<RgbaImage>` gives for an item without a thumbnail,
/// and `PlatformError::NotFound`, "the window, element, app or file is gone or never existed",
/// both fit it, so the case takes either; a thumbnail of a file that is not there, or any other
/// answer, breaks it.
pub fn thumbnail_of_an_item_naming_no_file_is_none_or_not_found<S: RecentStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let [folder, _] = stage.folders();
        let path = Personal::new(format!("{folder}/never-opened.png"));
        let never = RecentItem { path, app: None, kind: None, opened_at: WallTime(0) };
        no_file(stage, &never, "where no file ever was")?;
        let [_, _, picture] = FILES;
        let (opened, item, kept) = with_a_thumbnail(stage, picture, WIDE)?;
        found(stage, &item, EDGE, kept)?;
        stage.deletes(&opened)?;
        no_file(stage, &item, "deleted since it was listed, its thumbnail kept")
    })
}

/// Section 3.4: `thumbnail` "Reads the file or the thumbnail cache, both possibly on another
/// machine", so it takes the caller's `Deadline` and answers within it. The trait's method takes
/// none yet (CS13), so the deadline is the implementation's own: with nothing held, it answers,
/// for a file the shell keeps no thumbnail of and for one whose thumbnail it keeps.
pub fn thumbnail_answers_within_its_deadline<S: RecentStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let plain = plain_file(stage)?;
        thumbnail(stage, &plain, EDGE)?.map_err(failed("thumbnail of a file without one"))?;
        let [_, _, picture] = FILES;
        let (_, item, kept) = with_a_thumbnail(stage, picture, WIDE)?;
        found(stage, &item, EDGE, kept).map(drop)
    })
}

/// Section 3.4: the implementation enforces the deadline on a helper thread, "which it abandons
/// past the deadline to answer `PlatformError::DeadlineExceeded`", and the deadline "bounds the
/// caller's wait, not the abandoned work". With every read held, `thumbnail` answers that, at the
/// implementation's own deadline (CS13); once the reads answer again, so does it.
pub fn thumbnail_held_past_its_deadline_is_deadline_exceeded<S: RecentStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let item = plain_file(stage)?;
        stage.holds_the_reads()?;
        let held = thumbnail(stage, &item, EDGE)?;
        check(matches!(held, Err(PlatformError::DeadlineExceeded { .. })), || {
            format!("thumbnail, its reads held past its deadline, answered {}", shown(&held))
        })?;
        stage.releases_the_reads()?;
        let again = thumbnail(stage, &item, EDGE)?;
        again.map(drop).map_err(failed("thumbnail once the reads answered"))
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

/// The stage opens `picture` in its first folder with its app, and the shell keeps a thumbnail of
/// it, of a picture of `shape`; answers the opening, the item `recent` lists for it and the
/// thumbnail's size.
fn with_a_thumbnail<S: RecentStage>(
    stage: &mut S,
    (name, app): (&str, &str),
    (width, height): (u32, u32),
) -> Result<(Opened, RecentItem, (u32, u32)), Verdict> {
    let [folder, _] = stage.folders();
    let opened = stage.opens(&folder, name, app)?;
    let kept = stage.keeps_a_thumbnail(&opened, width, height)?;
    let item = listed(stage, &opened)?;
    Ok((opened, item, kept))
}

/// The stage opens the first of [`FILES`] in its first folder, and the shell keeps no thumbnail
/// of it; answers the item `recent` lists for it.
fn plain_file<S: RecentStage>(stage: &mut S) -> Result<RecentItem, Verdict> {
    let [folder, _] = stage.folders();
    let [(name, app), ..] = FILES;
    let opened = stage.opens(&folder, name, app)?;
    listed(stage, &opened)
}

/// The item `recent` lists for `opened`: none breaks the rule.
fn listed<S: RecentStage>(stage: &S, opened: &Opened) -> Result<RecentItem, Verdict> {
    let listed = stage.recent().recent(usize::MAX).map_err(failed("recent"))?;
    let item = listed.into_iter().find(|item| *item.path.get() == opened.path);
    item.ok_or_else(|| Verdict::Broken(format!("{opened:?} is not listed")))
}

/// `thumbnail`'s answer for `item` at `edge`, unless the stage says the implementation does not
/// serve it yet and it answers `Unavailable`: the case is then unchecked from there, naming why.
fn thumbnail<S: RecentStage>(
    stage: &S,
    item: &RecentItem,
    edge: u32,
) -> Result<Result<Option<RgbaImage>, PlatformError>, Verdict> {
    let answer = stage.recent().thumbnail(item, edge);
    match (stage.unserved("thumbnail"), &answer) {
        (Some(lacks), Err(PlatformError::Unavailable { .. })) => Err(lacks.into()),
        _ => Ok(answer),
    }
}

/// The width and height of `item`'s thumbnail for an edge of `edge`, where the shell keeps one of
/// `kept`'s size: no thumbnail, or an error, breaks the rule.
fn found<S: RecentStage>(
    stage: &S,
    item: &RecentItem,
    edge: u32,
    (width, height): (u32, u32),
) -> Result<(u32, u32), Verdict> {
    let image = thumbnail(stage, item, edge)?.map_err(failed("thumbnail"))?;
    let image = image.ok_or_else(|| {
        Verdict::Broken(format!(
            "no thumbnail for an edge of {edge}, where the shell keeps {width}x{height}"
        ))
    })?;
    Ok((image.width(), image.height()))
}

/// Whether a thumbnail of `found`'s size has the shape of the shell's, of `kept`'s: a pixel or more
/// each way, and its side along the shell's shorter side within a pixel of that side scaled as the
/// shell's longer side was, so it is neither squared, stretched nor turned.
fn same_shape(kept: (u32, u32), found: (u32, u32)) -> bool {
    let ((long, short), (found_long, found_short)) =
        if kept.0 >= kept.1 { (kept, found) } else { ((kept.1, kept.0), (found.1, found.0)) };
    let off = (u64::from(found_short) * u64::from(long))
        .abs_diff(u64::from(short) * u64::from(found_long));
    found_long.min(found_short) > 0 && off <= u64::from(long)
}

/// A step that holds when `thumbnail`, for `item`, which names no file (`what` says how), answers
/// none or `NotFound`.
fn no_file<S: RecentStage>(stage: &S, item: &RecentItem, what: &str) -> Result<(), Verdict> {
    let answer = thumbnail(stage, item, EDGE)?;
    check(matches!(answer, Ok(None) | Err(PlatformError::NotFound { .. })), || {
        format!("thumbnail of {}, {what}, answered {}", item.path.get(), shown(&answer))
    })
}

/// `thumbnail`'s answer in a few words: a thumbnail by its size, not its pixels.
fn shown(answer: &Result<Option<RgbaImage>, PlatformError>) -> String {
    match answer {
        Ok(Some(image)) => format!("a thumbnail of {}x{}", image.width(), image.height()),
        Ok(None) => "none".to_owned(),
        Err(error) => format!("{error:?}"),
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
