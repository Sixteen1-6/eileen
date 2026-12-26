//! Where monitors and windows are (BUILD.md section 2.6, on `DesktopState` and on DPI and
//! coordinates; the `Snap` and `Monitor` targets of section 3.3.9): the ordinals the user says
//! ("screen two"), the monitor a window is on, and the rectangle a snap gives a window.
//!
//! Everything is in physical virtual-screen pixels, negative coordinates included.
//!
//! Ordinals are Eileen's own. They run left to right from 1, and from the top where one monitor
//! stands above another, which takes a tenth of the narrower one, so a monitor that is nudged a
//! few pixels keeps its number. They never follow the order the system lists monitors in. A
//! monitor that goes to sleep leaves the others their numbers: each keeps the one remembered for
//! its device path as long as the monitors stand in the same order and none is new. The caller
//! remembers them while it runs. After a restart they are given afresh, which gives the same
//! monitors in the same places the same numbers, and one that is gone for good leaves no gap. The
//! device path is the monitor's interface path (`\\?\DISPLAY#...`), because Windows can give a short
//! name such as `\\.\DISPLAY1` to another monitor.
//!
//! A window is on the monitor its frame overlaps most, or the nearest one when it overlaps none.
//! A snap fills a part of the monitor's work area (the area without the taskbar): a side or a
//! quarter at half the area's width or height unless the call asks for another share, with a
//! zone on the far side and its opposite at the remaining share tiling the area exactly; or the
//! centre, at the size the window has to the eye unless the call names a share. A window can
//! refuse the size, because its size is fixed or its smallest size is larger than the zone, and
//! would then hang over the edge of the screen: [`align`] says where it belongs instead. The
//! rectangle is the frame the user sees; turning it into the rectangle `SetWindowPos` takes, with
//! its invisible borders, is the backend's.
//!
//! A move goes where the call says, or to the nearest place where the user can still take hold of
//! the window ([`within_reach`]).

use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::desktop::{Monitor, Rect};
use eileen_contracts::tools::desktop::SnapZone;

/// The share of the work area a side or quarter snap takes when the call names none, percent.
pub const DEFAULT_FRACTION_PCT: u8 = 50;

/// The ordinal remembered for each monitor's device path.
pub type Ordinals = BTreeMap<String, u8>;

/// How much of a window's top the user needs to take hold of it, a width and a height on a screen
/// with this DPI. The buttons at one end of a title bar take some 140 of the width on Windows, and
/// half of that on a Mac.
const GRIP: (u32, u32) = (200, 30);
const GRIP_DPI: u16 = 96;

/// Why a snap has no rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SnapError {
    /// The share is not between 1 and 100 percent.
    #[error("a snap takes 1 to 100 percent of the monitor, not {0}")]
    Fraction(u8),
    /// The work area has no size, or runs past the coordinate space.
    #[error("the monitor's work area is empty or out of range")]
    BadWorkArea,
    /// No monitor has the ordinal.
    #[error("there is no screen {0}")]
    NoMonitor(u8),
    /// The window's own monitor is not known.
    #[error("the window is on no known monitor")]
    NoWindowMonitor,
}

/// The monitors with their ordinals set, in ordinal order, and the map to remember, which holds
/// on to the monitors that are away. The remembered ordinals stay when every monitor has one and
/// they still run in order; else new ones are given. At most 255 monitors are kept, since an
/// ordinal is a byte.
#[must_use]
pub fn with_ordinals(
    mut monitors: Vec<Monitor>,
    remembered: &Ordinals,
) -> (Vec<Monitor>, Ordinals) {
    monitors.sort_by(|a, b| {
        (a.rect.x, a.rect.y, &a.device_path).cmp(&(b.rect.x, b.rect.y, &b.device_path))
    });
    let mut seen = BTreeSet::new();
    monitors.retain(|monitor| seen.insert(monitor.device_path.clone()));
    monitors.truncate(usize::from(u8::MAX));
    let mut monitors = in_order(monitors);
    let kept: Option<Vec<u8>> =
        monitors.iter().map(|monitor| remembered.get(&monitor.device_path).copied()).collect();
    let ordinals = kept
        .filter(|kept| kept.is_sorted_by(|a, b| a < b))
        .unwrap_or_else(|| (1..=u8::MAX).take(monitors.len()).collect());
    let mut map = remembered.clone();
    for (monitor, ordinal) in monitors.iter_mut().zip(ordinals) {
        monitor.ordinal = ordinal;
        map.insert(monitor.device_path.clone(), ordinal);
    }
    (monitors, map)
}

/// Puts monitors that are sorted from the left in the order of their ordinals: the first is the
/// leftmost of those that none of the others comes before.
fn in_order(mut monitors: Vec<Monitor>) -> Vec<Monitor> {
    let mut ordered = Vec::with_capacity(monitors.len());
    while !monitors.is_empty() {
        let first = monitors.iter().position(|monitor| {
            monitors.iter().all(|other| {
                other.device_path == monitor.device_path || !comes_before(other.rect, monitor.rect)
            })
        });
        // Three monitors can each come before the next in a ring; then the leftmost is first.
        ordered.push(monitors.remove(first.unwrap_or(0)));
    }
    ordered
}

/// Whether a monitor comes before another: the upper one when a tenth of the narrower one or more
/// is above or below the other, else the left one.
fn comes_before(a: Rect, b: Rect) -> bool {
    let shared = span_overlap(a.x, a.w, b.x, b.w);
    if shared * 10 >= u64::from(a.w.min(b.w)) { a.y < b.y } else { a.x < b.x }
}

/// The ordinal of the monitor a frame overlaps most, of the lower ordinal between two with the
/// same share, or of the nearest monitor when the frame overlaps none; `None` when there are no
/// monitors. The monitors carry the ordinals [`with_ordinals`] gave them. An empty frame counts
/// as its corner pixel. A minimized window's frame is parked off every monitor, so the caller
/// passes its restored rectangle.
#[must_use]
pub fn monitor_of(frame: Rect, monitors: &[Monitor]) -> Option<u8> {
    let frame = Rect { w: frame.w.max(1), h: frame.h.max(1), ..frame };
    let overlapping = monitors
        .iter()
        .map(|monitor| (overlap(frame, monitor.rect), monitor))
        .filter(|(area, _)| *area > 0)
        .max_by(|(a, m), (b, n)| a.cmp(b).then(n.ordinal.cmp(&m.ordinal)));
    if let Some((_, monitor)) = overlapping {
        return Some(monitor.ordinal);
    }
    monitors
        .iter()
        .min_by_key(|monitor| (distance(frame, monitor.rect), monitor.ordinal))
        .map(|monitor| monitor.ordinal)
}

/// The frame with a size that a window can have: the user can take hold of it, and it is no larger
/// than all screens together.
#[must_use]
pub fn sized(frame: Rect, monitors: &[Monitor]) -> Rect {
    let on = monitor_of(frame, monitors);
    let Some(monitor) = monitors.iter().find(|monitor| Some(monitor.ordinal) == on) else {
        return frame;
    };
    let (w, h) = grip(monitor);
    let width = span(monitors.iter().map(|monitor| (monitor.rect.x, monitor.rect.w)));
    let height = span(monitors.iter().map(|monitor| (monitor.rect.y, monitor.rect.h)));
    Rect { w: frame.w.min(width).max(w), h: frame.h.min(height).max(h), ..frame }
}

/// Where a window of this size goes that is to go to this place: there, or to the nearest one where
/// the user can take hold of it. Enough of its top shows then in the free area of a screen, so no
/// menu bar and no taskbar covers it.
#[must_use]
pub fn within_reach(frame: Rect, monitors: &[Monitor]) -> Rect {
    let nearest = |monitor: &Monitor| {
        let (work, (w, h)) = (monitor.work_rect, grip(monitor));
        let (w, h) = (frame.w.min(w), frame.h.min(h));
        let x = showing(frame.x, w, frame.w - w, (work.x, work.w));
        let y = showing(frame.y, h, 0, (work.y, work.h));
        Rect { x, y, ..frame }
    };
    let corner = |frame: Rect| Rect { w: 0, h: 0, ..frame };
    let far = |to: &Rect| distance(corner(*to), corner(frame));
    monitors.iter().map(nearest).min_by_key(far).unwrap_or(frame)
}

/// The start nearest to this one at which `part` of a length shows in the span. Up to `spare` of it
/// may lie before the span.
fn showing(start: i32, part: u32, spare: u32, (from, length): (i32, u32)) -> i32 {
    let first = i64::from(from) - i64::from(spare);
    let last = i64::from(from) + i64::from(length) - i64::from(part);
    i32::try_from(i64::from(start).min(last).max(first)).unwrap_or(start)
}

/// What the user needs of a window's top on this screen.
fn grip(monitor: &Monitor) -> (u32, u32) {
    let on = |length| scaled(length, GRIP_DPI, monitor.dpi);
    (on(GRIP.0), on(GRIP.1))
}

/// How far these lengths reach together, from the start of the first to the end of the last.
fn span(lengths: impl Iterator<Item = (i32, u32)> + Clone) -> u32 {
    let start = lengths.clone().map(|(start, _)| i64::from(start)).min();
    let end = lengths.map(|(start, length)| i64::from(start) + i64::from(length)).max();
    let span = end.zip(start).map_or(0, |(end, start)| end - start);
    u32::try_from(span).unwrap_or(u32::MAX)
}

/// The rectangle a snap gives a window with this frame: on the named monitor, or on the
/// window's own when none is named. The centre without a share keeps the size the window has to
/// the eye, so its pixels follow the two monitors' DPI, cut to the work area. A share so small that
/// the user could not take hold of the window gives it as much as they need for that.
///
/// # Errors
///
/// A share outside 1 to 100 percent, an ordinal no monitor has, a window on no known monitor,
/// or a work area that is empty or runs past the coordinate space.
pub fn snap(
    frame: Rect,
    monitors: &[Monitor],
    monitor: Option<u8>,
    zone: SnapZone,
    fraction_pct: Option<u8>,
) -> Result<Rect, SnapError> {
    let own = monitor_of(frame, monitors).ok_or(SnapError::NoWindowMonitor)?;
    let numbered = |ordinal| {
        let found = monitors.iter().find(|candidate| candidate.ordinal == ordinal);
        found.ok_or(SnapError::NoMonitor(ordinal))
    };
    let (own, target) = (numbered(own)?, numbered(monitor.unwrap_or(own))?);
    let work = target.work_rect;
    let rect = match (zone, fraction_pct) {
        (SnapZone::Center, None) => {
            check_work_area(work)?;
            let w = scaled(frame.w, own.dpi, target.dpi).clamp(1, work.w);
            let h = scaled(frame.h, own.dpi, target.dpi).clamp(1, work.h);
            Rect { x: middle(work.x, work.w, w), y: middle(work.y, work.h, h), w, h }
        }
        _ => zone_rect(work, zone, fraction_pct.unwrap_or(DEFAULT_FRACTION_PCT))?,
    };
    let (w, h) = grip(target);
    let large_enough = Rect { w: rect.w.max(w.min(work.w)), h: rect.h.max(h.min(work.h)), ..rect };
    Ok(align(rect, large_enough, work))
}

/// A zone of a work area at a share of its width or height (both for a quarter or the centre).
/// A zone on the right or at the bottom takes what the opposite zone at the remaining share
/// leaves, so the two tile the area without a gap or an overlap.
///
/// # Errors
///
/// A share outside 1 to 100 percent, or a work area that is empty or runs past the coordinate
/// space.
pub fn zone_rect(work: Rect, zone: SnapZone, fraction_pct: u8) -> Result<Rect, SnapError> {
    if !(1..=100).contains(&fraction_pct) {
        return Err(SnapError::Fraction(fraction_pct));
    }
    check_work_area(work)?;
    let near_w = near(work.w, fraction_pct);
    let far_w = far(work.w, fraction_pct);
    let near_h = near(work.h, fraction_pct);
    let far_h = far(work.h, fraction_pct);
    let (w, h) = match zone {
        SnapZone::Left => (near_w, work.h),
        SnapZone::Right => (far_w, work.h),
        SnapZone::Top => (work.w, near_h),
        SnapZone::Bottom => (work.w, far_h),
        SnapZone::TopLeft | SnapZone::Center => (near_w, near_h),
        SnapZone::TopRight => (far_w, near_h),
        SnapZone::BottomLeft => (near_w, far_h),
        SnapZone::BottomRight => (far_w, far_h),
    };
    let left = work.x;
    let right = end(work.x, work.w, w);
    let top = work.y;
    let bottom = end(work.y, work.h, h);
    let (x, y) = match zone {
        SnapZone::Left | SnapZone::Top | SnapZone::TopLeft => (left, top),
        SnapZone::Right | SnapZone::TopRight => (right, top),
        SnapZone::Bottom | SnapZone::BottomLeft => (left, bottom),
        SnapZone::BottomRight => (right, bottom),
        SnapZone::Center => (middle(work.x, work.w, w), middle(work.y, work.h, h)),
    };
    Ok(Rect { x, y, w, h })
}

/// Where a window belongs that did not take the size a snap gave it. `asked` is the rectangle the
/// snap gave and `taken` the frame the window has now, whose size it keeps. It stands against the
/// edges its zone shares with the work area, in the middle between two of them or with none, and
/// inside the work area. One that is larger than the work area keeps its top left corner there.
#[must_use]
pub fn align(asked: Rect, taken: Rect, work: Rect) -> Rect {
    Rect {
        x: aligned((asked.x, asked.w), taken.w, (work.x, work.w)),
        y: aligned((asked.y, asked.h), taken.h, (work.y, work.h)),
        ..taken
    }
}

/// Where a length starts on one axis, from the start and length of the zone and the work area.
fn aligned(asked: (i32, u32), taken: u32, work: (i32, u32)) -> i32 {
    let end = |(start, length): (i32, u32)| i64::from(start) + i64::from(length);
    let spare = i64::from(asked.1) - i64::from(taken);
    let into_zone = match (asked.0 == work.0, end(asked) == end(work)) {
        (true, false) => 0,
        (false, true) => spare,
        (true, true) | (false, false) => spare / 2,
    };
    let start = (i64::from(asked.0) + into_zone).min(end(work) - i64::from(taken));
    i32::try_from(start.max(i64::from(work.0))).unwrap_or(work.0)
}

/// A work area with a size that ends inside the coordinate space, so no offset in it overflows.
fn check_work_area(work: Rect) -> Result<(), SnapError> {
    let fits = |start: i32, span: u32| i64::from(start) + i64::from(span) <= i64::from(i32::MAX);
    if work.w == 0 || work.h == 0 || !fits(work.x, work.w) || !fits(work.y, work.h) {
        return Err(SnapError::BadWorkArea);
    }
    Ok(())
}

/// A length on a monitor of another DPI that looks as long, rounded half up; the same length when
/// a DPI is not known.
fn scaled(length: u32, from_dpi: u16, to_dpi: u16) -> u32 {
    let from = u64::from(from_dpi);
    if from == 0 || to_dpi == 0 {
        return length;
    }
    u32::try_from((u64::from(length) * u64::from(to_dpi) + from / 2) / from).unwrap_or(u32::MAX)
}

/// A share of a length, rounded half up.
fn rounded(length: u32, pct: u8) -> u32 {
    let scaled = (u64::from(length) * u64::from(pct) + 50) / 100;
    u32::try_from(scaled).unwrap_or(length)
}

/// The near zone's length: the share, at least one pixel.
fn near(length: u32, pct: u8) -> u32 {
    rounded(length, pct).max(1)
}

/// The far zone's length: what the near zone at the remaining share leaves, at least one pixel.
fn far(length: u32, pct: u8) -> u32 {
    length.saturating_sub(rounded(length, 100 - pct)).max(1)
}

/// Where a part of `part` pixels starts so that it ends where the span does.
fn end(start: i32, span: u32, part: u32) -> i32 {
    offset(start, span.saturating_sub(part))
}

/// Where a part of `part` pixels starts so that it sits in the middle of the span, any odd
/// pixel going to the right or below.
fn middle(start: i32, span: u32, part: u32) -> i32 {
    offset(start, span.saturating_sub(part) / 2)
}

/// `start + by`, which [`check_work_area`] keeps inside the coordinate space.
fn offset(start: i32, by: u32) -> i32 {
    let moved = i64::from(start) + i64::from(by);
    i32::try_from(moved).unwrap_or(i32::MAX)
}

/// The area two rectangles share, in square pixels.
fn overlap(a: Rect, b: Rect) -> u64 {
    common(a, b).map_or(0, |both| u64::from(both.w) * u64::from(both.h))
}

/// The rectangle that two share, when it has an area.
pub(crate) fn common(a: Rect, b: Rect) -> Option<Rect> {
    let length = |a: i32, a_len: u32, b: i32, b_len: u32| {
        u32::try_from(span_overlap(a, a_len, b, b_len)).ok().filter(|length| *length > 0)
    };
    let (w, h) = (length(a.x, a.w, b.x, b.w)?, length(a.y, a.h, b.y, b.h)?);
    Some(Rect { x: a.x.max(b.x), y: a.y.max(b.y), w, h })
}

/// The length two spans share.
fn span_overlap(a: i32, a_len: u32, b: i32, b_len: u32) -> u64 {
    let start = i64::from(a).max(i64::from(b));
    let stop = (i64::from(a) + i64::from(a_len)).min(i64::from(b) + i64::from(b_len));
    u64::try_from(stop - start).unwrap_or(0)
}

/// The squared distance between two rectangles that do not overlap: zero along an axis where
/// their spans meet.
fn distance(a: Rect, b: Rect) -> u64 {
    let dx = span_gap(a.x, a.w, b.x, b.w);
    let dy = span_gap(a.y, a.h, b.y, b.h);
    dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
}

/// The gap between two spans, zero when they touch or overlap.
fn span_gap(a: i32, a_len: u32, b: i32, b_len: u32) -> u64 {
    let a_end = i64::from(a) + i64::from(a_len);
    let b_end = i64::from(b) + i64::from(b_len);
    let gap = (i64::from(b) - a_end).max(i64::from(a) - b_end);
    u64::try_from(gap).unwrap_or(0)
}

#[cfg(test)]
mod tests;
