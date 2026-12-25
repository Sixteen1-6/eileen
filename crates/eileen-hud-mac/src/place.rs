//! Where a frame is on the display. The frame counts the display's pixels from its upper left corner,
//! and the system its points from the lower left one.

use eileen_platform::hud::{Point, Rect, Screen};

use crate::ffi::{Area, Display};

impl Display {
    /// What the layout has to know of it.
    pub(crate) fn screen(&self) -> Screen {
        let Area { x, y, w, h } = self.free;
        let size = |points: f64| whole(points * self.scale).unsigned_abs();
        let work_area = Rect {
            x: whole(x * self.scale),
            y: whole((self.whole.h - y - h) * self.scale),
            w: size(w),
            h: size(h),
        };
        let dpi_pct = u16::try_from(whole(self.scale * 100.0)).unwrap_or(100);
        Screen { work_area, dpi_pct }
    }

    /// The rectangle widened to whole points, which a window has to be at.
    pub(crate) fn whole_points(&self, rect: &Rect) -> Rect {
        let point = i64::from(whole(self.scale.ceil()).max(1));
        let out = |start: i32, length: u32| {
            let (start, end) = (i64::from(start), i64::from(start) + i64::from(length));
            let first = start.div_euclid(point) * point;
            let last = (end + point - 1).div_euclid(point) * point;
            let start = i32::try_from(first).unwrap_or(i32::MIN);
            (start, u32::try_from(last - first).unwrap_or(u32::MAX))
        };
        let ((x, w), (y, h)) = (out(rect.x, rect.w), out(rect.y, rect.h));
        Rect { x, y, w, h }
    }

    /// The pixel at this place of the window that shows `rect`, in points from its lower left
    /// corner.
    pub(crate) fn pixel(&self, rect: &Rect, (x, y): (f64, f64)) -> Point {
        let down = f64::from(rect.h) - y * self.scale;
        Point {
            x: rect.x.saturating_add(whole(x * self.scale)),
            y: rect.y.saturating_add(whole(down)),
        }
    }

    /// Where the rectangle is for the system.
    pub(crate) fn area(&self, rect: &Rect) -> Area {
        let (w, h) = (f64::from(rect.w) / self.scale, f64::from(rect.h) / self.scale);
        let (x, down) = (f64::from(rect.x) / self.scale, f64::from(rect.y) / self.scale);
        Area { x, y: self.whole.h - down - h, w, h }
    }
}

/// The whole number under this one.
const fn whole(number: f64) -> i32 {
    #[expect(clippy::cast_possible_truncation, reason = "a cast ends at the ends of the type")]
    let whole = number.floor() as i32;
    whole
}

#[cfg(test)]
mod tests;
