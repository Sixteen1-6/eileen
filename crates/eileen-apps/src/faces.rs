//! Face geometry for `apps_image` (BUILD.md section 2.7, "Face and sharpness", and the Fusion
//! route of "The benchmark's edit"): picking one face by position, the crop shown for
//! confirmation, and tracking the confirmed face across the stills one `export_stills` call
//! wrote, with the frames between stills interpolated.
//!
//! Detection (`YuNet` through `ort`) and image files are elsewhere; this module sees only boxes,
//! so it is pure and exact: integer arithmetic throughout, ties broken by input order.

use eileen_contracts::desktop::Rect;
use eileen_contracts::tools::apps::{FrameBox, Position};

/// The least overlap, as intersection over union, for a detection to continue a track: 3/10.
const MIN_IOU: (u128, u128) = (3, 10);
/// Without enough overlap, a detection continues a track when its centre moved at most this
/// share of the previous box's larger side, in percent: stills are a few frames apart.
const MAX_JUMP_PCT: i64 = 100;
/// A detection continues a track only when its area is within this factor of the previous box.
const MAX_AREA_FACTOR: u128 = 2;
/// Consecutive stills a track may miss before it counts as lost.
pub const MAX_MISSED_STILLS: usize = 2;
/// The most frames one track covers: ten minutes at 30 frames a second.
pub const MAX_TRACK_FRAMES: u64 = 18_000;

/// The faces found on one still.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StillFaces {
    /// The still's frame on the timeline.
    pub frame: u64,
    /// The faces, in the detector's order.
    pub faces: Vec<Rect>,
}

/// A track: one box per frame from the first still to the last still where the face was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// The boxes, one per frame, in frame order.
    pub boxes: Vec<FrameBox>,
    /// The frame of the first still where the face stayed lost past [`MAX_MISSED_STILLS`], if
    /// it was; the boxes stop at the last still before it where the face was found.
    pub lost_at: Option<u64>,
}

/// Why a track could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TrackError {
    /// No stills.
    #[error("no stills to track the face across")]
    NoStills,
    /// The starting box is empty.
    #[error("the starting box has no area")]
    EmptyStart,
    /// The stills are not in strictly increasing frame order.
    #[error("the stills are not in increasing frame order at frame {frame}")]
    Unordered {
        /// The first frame out of order.
        frame: u64,
    },
    /// The stills span more frames than [`MAX_TRACK_FRAMES`].
    #[error("the stills span {frames} frames, over the {MAX_TRACK_FRAMES}-frame cap")]
    TooLong {
        /// The span.
        frames: u64,
    },
}

/// The face at `which` among `faces` on a frame `width` by `height` pixels, or `None` when
/// there is no face. Left and right are the image's, as the user sees it on screen; ties go to
/// the face listed first.
#[must_use]
pub fn pick(faces: &[Rect], which: Position, width: u32, height: u32) -> Option<Rect> {
    let faces = faces.iter().copied().filter(|face| area(*face) > 0);
    match which {
        Position::Left => faces.min_by_key(|face| centre2(*face).0),
        Position::Right => {
            faces.reduce(|best, face| if centre2(face).0 > centre2(best).0 { face } else { best })
        }
        Position::Top => faces.min_by_key(|face| centre2(*face).1),
        Position::Bottom => {
            faces.reduce(|best, face| if centre2(face).1 > centre2(best).1 { face } else { best })
        }
        Position::Largest => {
            faces.reduce(|best, face| if area(face) > area(best) { face } else { best })
        }
        Position::Center => {
            let middle = (i128::from(width), i128::from(height));
            faces.min_by_key(|face| {
                let (x, y) = centre2(*face);
                (i128::from(x) - middle.0).pow(2) + (i128::from(y) - middle.1).pow(2)
            })
        }
    }
}

/// The crop shown when Eileen asks "This face, on the right?": the face grown by `margin_pct`
/// of its size on every side and kept inside the frame. `None` when the face lies outside the
/// frame or has no area.
#[must_use]
pub fn crop_box(face: Rect, margin_pct: u32, width: u32, height: u32) -> Option<Rect> {
    if area(face) == 0 {
        return None;
    }
    let grow_x = i64::from(face.w) * i64::from(margin_pct) / 100;
    let grow_y = i64::from(face.h) * i64::from(margin_pct) / 100;
    let left = (i64::from(face.x) - grow_x).max(0);
    let top = (i64::from(face.y) - grow_y).max(0);
    let right = (i64::from(face.x) + i64::from(face.w) + grow_x).min(i64::from(width));
    let bottom = (i64::from(face.y) + i64::from(face.h) + grow_y).min(i64::from(height));
    rect_from_edges(left, top, right, bottom)
}

/// Follows the face that starts at `start` on the first still across `stills`, and fills the
/// frames between the stills where it was found by linear interpolation.
///
/// On each later still the detection overlapping the last box most (at least 3/10 by
/// intersection over union) continues the track; failing that, the nearest whose centre moved
/// at most the last box's larger side and whose area is within a factor of two. A face
/// missing from more than [`MAX_MISSED_STILLS`] stills in a row ends the track there, and
/// `lost_at` says where.
pub fn track(start: Rect, stills: &[StillFaces]) -> Result<Track, TrackError> {
    let first = stills.first().ok_or(TrackError::NoStills)?;
    if area(start) == 0 {
        return Err(TrackError::EmptyStart);
    }
    for pair in stills.windows(2) {
        if let [before, after] = pair
            && after.frame <= before.frame
        {
            return Err(TrackError::Unordered { frame: after.frame });
        }
    }
    let span = stills.last().map_or(0, |last| last.frame - first.frame).saturating_add(1);
    if span > MAX_TRACK_FRAMES {
        return Err(TrackError::TooLong { frames: span });
    }
    let mut keys = vec![FrameBox { frame: first.frame, rect: start }];
    let mut missed = 0;
    let mut lost_at = None;
    for still in stills.iter().skip(1) {
        let last = keys.last().map_or(start, |key| key.rect);
        if let Some(found) = follow(last, &still.faces) {
            keys.push(FrameBox { frame: still.frame, rect: found });
            missed = 0;
        } else {
            missed += 1;
            if missed > MAX_MISSED_STILLS {
                lost_at = Some(still.frame);
                break;
            }
        }
    }
    Ok(Track { boxes: interpolate(&keys), lost_at })
}

/// The detection among `faces` that continues a track whose last box was `last`.
fn follow(last: Rect, faces: &[Rect]) -> Option<Rect> {
    let overlapping = faces
        .iter()
        .copied()
        .filter(|face| {
            let (inter, union) = overlap(last, *face);
            inter * MIN_IOU.1 >= union * MIN_IOU.0 && inter > 0
        })
        .reduce(|best, face| {
            let (bi, bu) = overlap(last, best);
            let (fi, fu) = overlap(last, face);
            if fi.saturating_mul(bu) > bi.saturating_mul(fu) { face } else { best }
        });
    overlapping.or_else(|| {
        let reach = i128::from(last.w.max(last.h)) * i128::from(MAX_JUMP_PCT) / 100 * 2;
        faces
            .iter()
            .copied()
            .filter(|face| {
                let (small, big) = (area(last).min(area(*face)), area(last).max(area(*face)));
                small > 0 && big <= small * MAX_AREA_FACTOR && jump2(last, *face) <= reach * reach
            })
            .min_by_key(|face| jump2(last, *face))
    })
}

/// One box per frame from the first key to the last, the key boxes as they are and the rest
/// linearly between their neighbours, rounded to the nearest pixel.
fn interpolate(keys: &[FrameBox]) -> Vec<FrameBox> {
    let mut boxes: Vec<FrameBox> = keys.first().copied().into_iter().collect();
    for pair in keys.windows(2) {
        let [from, to] = pair else { continue };
        let steps = i64::try_from(to.frame - from.frame).unwrap_or(i64::MAX);
        for step in 1..=steps {
            let at = |a: i64, b: i64| a + round_div((b - a) * step, steps);
            let left = at(i64::from(from.rect.x), i64::from(to.rect.x));
            let top = at(i64::from(from.rect.y), i64::from(to.rect.y));
            let w = at(i64::from(from.rect.w), i64::from(to.rect.w));
            let h = at(i64::from(from.rect.h), i64::from(to.rect.h));
            let rect = rect_from_edges(left, top, left + w, top + h).unwrap_or(to.rect);
            boxes.push(FrameBox { frame: from.frame + step.unsigned_abs(), rect });
        }
    }
    boxes
}

/// `n / d` rounded to the nearest integer, halves up; `d` is positive.
const fn round_div(n: i64, d: i64) -> i64 {
    (2 * n + d).div_euclid(2 * d)
}

/// A box from its edges, or `None` when it would be empty or not fit the contract's types.
fn rect_from_edges(left: i64, top: i64, right: i64, bottom: i64) -> Option<Rect> {
    let rect = Rect {
        x: i32::try_from(left).ok()?,
        y: i32::try_from(top).ok()?,
        w: u32::try_from(right - left).ok()?,
        h: u32::try_from(bottom - top).ok()?,
    };
    (area(rect) > 0).then_some(rect)
}

/// A box's area in pixels.
fn area(rect: Rect) -> u128 {
    u128::from(rect.w) * u128::from(rect.h)
}

/// Twice a box's centre, so it stays an integer.
fn centre2(rect: Rect) -> (i64, i64) {
    (2 * i64::from(rect.x) + i64::from(rect.w), 2 * i64::from(rect.y) + i64::from(rect.h))
}

/// The squared distance between twice the two centres, in `i128` so no box can overflow it.
fn jump2(a: Rect, b: Rect) -> i128 {
    let ((ax, ay), (bx, by)) = (centre2(a), centre2(b));
    (i128::from(ax) - i128::from(bx)).pow(2) + (i128::from(ay) - i128::from(by)).pow(2)
}

/// The intersection and union areas of two boxes.
fn overlap(a: Rect, b: Rect) -> (u128, u128) {
    let span = |a0: i32, a_len: u32, b0: i32, b_len: u32| {
        let start = i64::from(a0).max(i64::from(b0));
        let end = (i64::from(a0) + i64::from(a_len)).min(i64::from(b0) + i64::from(b_len));
        u128::try_from(end - start).unwrap_or(0)
    };
    let inter = span(a.x, a.w, b.x, b.w) * span(a.y, a.h, b.y, b.h);
    (inter, area(a) + area(b) - inter)
}

#[cfg(test)]
mod tests {
    use eileen_contracts::desktop::Rect;
    use eileen_contracts::tools::apps::{FrameBox, Position};

    use super::{MAX_TRACK_FRAMES, StillFaces, TrackError, crop_box, pick, track};

    const fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    fn still(frame: u64, faces: &[Rect]) -> StillFaces {
        StillFaces { frame, faces: faces.to_vec() }
    }

    #[test]
    fn faces_are_picked_by_position() {
        let (left, right, small_mid) =
            (rect(100, 300, 200, 200), rect(1500, 270, 220, 240), rect(900, 100, 60, 60));
        let faces = [right, small_mid, left];
        assert_eq!(pick(&faces, Position::Left, 1920, 1080), Some(left));
        assert_eq!(pick(&faces, Position::Right, 1920, 1080), Some(right));
        assert_eq!(pick(&faces, Position::Center, 1920, 1080), Some(small_mid));
        assert_eq!(pick(&faces, Position::Top, 1920, 1080), Some(small_mid));
        assert_eq!(pick(&faces, Position::Bottom, 1920, 1080), Some(left));
        assert_eq!(pick(&faces, Position::Largest, 1920, 1080), Some(right));
        assert_eq!(pick(&[], Position::Left, 1920, 1080), None);
        assert_eq!(pick(&[rect(0, 0, 0, 10)], Position::Largest, 1920, 1080), None, "no area");
        let twins = [rect(10, 10, 50, 50), rect(10, 10, 50, 50)];
        assert_eq!(pick(&twins, Position::Right, 100, 100), Some(twins[0]), "ties go to the first");
    }

    #[test]
    fn crops_grow_by_the_margin_and_stay_in_the_frame() {
        assert_eq!(
            crop_box(rect(800, 400, 200, 100), 50, 1920, 1080),
            Some(rect(700, 350, 400, 200))
        );
        assert_eq!(
            crop_box(rect(10, 1000, 200, 100), 50, 1920, 1080),
            Some(rect(0, 950, 310, 130)),
            "clamped"
        );
        assert_eq!(crop_box(rect(-500, 10, 100, 100), 0, 1920, 1080), None, "outside the frame");
        assert_eq!(crop_box(rect(10, 10, 0, 100), 50, 1920, 1080), None, "no area");
    }

    #[test]
    fn a_moving_face_is_followed_and_interpolated() {
        let start = rect(100, 100, 80, 80);
        let other = rect(1200, 120, 90, 90);
        let stills = [
            still(0, &[other, start]),
            still(4, &[other, rect(140, 104, 80, 80)]),
            still(8, &[rect(180, 108, 84, 84), other]),
        ];
        let track = track(start, &stills).unwrap();
        assert_eq!(track.lost_at, None);
        let frames: Vec<u64> = track.boxes.iter().map(|b| b.frame).collect();
        assert_eq!(frames, (0..=8).collect::<Vec<_>>());
        assert_eq!(track.boxes[2], FrameBox { frame: 2, rect: rect(120, 102, 80, 80) });
        assert_eq!(track.boxes[4].rect, rect(140, 104, 80, 80), "key boxes stay as found");
        assert_eq!(track.boxes[6].rect, rect(160, 106, 82, 82));
        assert!(track.boxes.iter().all(|b| b.rect.x < 1000), "never jumps to the other face");
    }

    #[test]
    fn a_fast_face_without_overlap_is_followed_by_distance() {
        let start = rect(100, 100, 100, 100);
        let moved = rect(190, 100, 100, 100);
        let jumped = rect(285, 100, 100, 100);
        let followed =
            track(start, &[still(0, &[start]), still(1, &[moved]), still(2, &[jumped])]).unwrap();
        assert_eq!(followed.boxes.last().unwrap().rect, jumped, "nearly its width in one still");
        let too_far = rect(400, 100, 100, 100);
        let grown = rect(240, 100, 300, 300);
        let lost = track(
            start,
            &[
                still(0, &[start]),
                still(1, &[too_far, grown]),
                still(2, &[]),
                still(3, &[]),
                still(9, &[]),
            ],
        )
        .unwrap();
        assert_eq!((lost.boxes.len(), lost.lost_at), (1, Some(3)), "too far, too big, then gone");
    }

    #[test]
    fn a_face_missing_briefly_is_bridged() {
        let start = rect(100, 100, 80, 80);
        let stills = [
            still(0, &[start]),
            still(4, &[]),
            still(8, &[]),
            still(12, &[rect(112, 100, 80, 80)]),
        ];
        let track = track(start, &stills).unwrap();
        assert_eq!((track.boxes.len(), track.lost_at), (13, None));
        assert_eq!(track.boxes[6].rect, rect(106, 100, 80, 80));
    }

    #[test]
    fn bad_inputs_are_refused() {
        let start = rect(0, 0, 10, 10);
        assert_eq!(track(start, &[]), Err(TrackError::NoStills));
        assert_eq!(track(rect(0, 0, 0, 10), &[still(0, &[])]), Err(TrackError::EmptyStart));
        assert_eq!(
            track(start, &[still(5, &[]), still(5, &[])]),
            Err(TrackError::Unordered { frame: 5 })
        );
        let long = [still(0, &[start]), still(MAX_TRACK_FRAMES, &[start])];
        assert_eq!(track(start, &long), Err(TrackError::TooLong { frames: MAX_TRACK_FRAMES + 1 }));
        let one = track(start, &[still(7, &[])]).unwrap();
        assert_eq!(one.boxes, [FrameBox { frame: 7, rect: start }], "one still keeps the start");
    }

    #[test]
    fn boxes_at_the_limits_of_the_types_do_not_overflow() {
        let far = Rect { x: i32::MAX, y: i32::MAX, w: u32::MAX, h: u32::MAX };
        let near = Rect { x: i32::MIN, y: i32::MIN, w: u32::MAX, h: u32::MAX };
        assert_eq!(pick(&[far, near], Position::Center, u32::MAX, u32::MAX), Some(far));
        let stills = [
            StillFaces { frame: 0, faces: vec![far] },
            StillFaces { frame: 1, faces: vec![near, far] },
        ];
        let followed = track(near, &stills).unwrap();
        assert!(followed.boxes.len() <= 2);
        let span =
            [StillFaces { frame: 0, faces: vec![] }, StillFaces { frame: u64::MAX, faces: vec![] }];
        assert_eq!(track(near, &span), Err(TrackError::TooLong { frames: u64::MAX }));
    }

    #[test]
    fn interpolation_rounds_halves_up_in_both_directions() {
        let start = rect(0, 0, 10, 10);
        let right = track(start, &[still(0, &[start]), still(2, &[rect(1, 0, 10, 10)])]).unwrap();
        assert_eq!(right.boxes[1].rect.x, 1, "0.5 rounds up");
        let left = track(start, &[still(0, &[start]), still(2, &[rect(-1, 0, 10, 10)])]).unwrap();
        assert_eq!(left.boxes[1].rect.x, 0, "-0.5 rounds up too");
    }
}
