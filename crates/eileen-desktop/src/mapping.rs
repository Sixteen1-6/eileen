//! How a capture's pixels map to the screen (BUILD.md section 2.6, "DPI and coordinates";
//! WP5 acceptance 8): the image size for a capture, the line every screenshot reply states, and
//! both directions of the mapping.
//!
//! One coordinate system holds everywhere: physical pixels in virtual-screen coordinates, with
//! negative values for a monitor left of or above the primary one. A capture covers a screen
//! rectangle and is scaled down, never up, until its long edge fits the requested edge
//! ([`DEFAULT_MAX_EDGE`] when none is asked for). Both axes use the long edge's ratio, the one
//! number the mapping line states:
//! `image 1280x800 covers screen rect x=0 y=0 w=1920 h=1200; screen = origin + image_px * 1.5`.
//! [`to_screen`] gives the point a model following that line reaches, rounded up to a whole
//! screen pixel, so the two never differ by more than one pixel at any ratio.
//!
//! The mapping does not depend on a monitor's DPI: with per-monitor awareness every rectangle
//! is in physical pixels, so a 1920x1200 display maps the same at 150 percent as at 100. A
//! display whose scale makes it 1280x800 logical pixels (1600x1000 at 125 percent, 1920x1200 at
//! 150, 2560x1600 at 200) gives a 1280x800 image whose ratio equals its scale.

use eileen_contracts::desktop::{Point, Rect};
use eileen_contracts::tools::desktop::ImageMapping;

/// The long edge of a capture when the call asks for none.
pub const DEFAULT_MAX_EDGE: u32 = 1280;

/// Why a capture has no mapping, or a point does not map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MappingError {
    /// The capture's screen rectangle has no area.
    #[error("the capture covers no screen area")]
    EmptyCapture,
    /// The image has no pixels, or more than the capture along an edge.
    #[error("the image has no pixels, or more than the capture")]
    EmptyImage,
    /// The point falls outside the range of screen coordinates.
    #[error("the point falls outside the screen's coordinates")]
    OffScreen,
    /// The point lies outside the image.
    #[error("the point {x},{y} lies outside the {width}x{height} image")]
    OutsideImage {
        /// The point's horizontal position.
        x: u32,
        /// The point's vertical position.
        y: u32,
        /// The image's width.
        width: u32,
        /// The image's height.
        height: u32,
    },
}

/// The mapping of a capture of `screen_rect` whose long edge may be at most `max_edge` pixels:
/// [`DEFAULT_MAX_EDGE`] when `None`, the capture's own size when zero. The image is never
/// larger than the capture, and a thin capture keeps at least one pixel across.
///
/// # Errors
///
/// [`MappingError::EmptyCapture`] when `screen_rect` has no area.
pub fn image_mapping(
    screen_rect: Rect,
    max_edge: Option<u32>,
) -> Result<ImageMapping, MappingError> {
    if screen_rect.w == 0 || screen_rect.h == 0 {
        return Err(MappingError::EmptyCapture);
    }
    let source = screen_rect.w.max(screen_rect.h);
    let target = match max_edge.unwrap_or(DEFAULT_MAX_EDGE) {
        0 => source,
        edge => edge.min(source),
    };
    let scaled = |edge: u32| {
        let rounded =
            (u64::from(edge) * u64::from(target) + u64::from(source) / 2) / u64::from(source);
        // At most `target`, because `edge` is at most `source`.
        u32::try_from(rounded).unwrap_or(target).max(1)
    };
    Ok(ImageMapping { screen_rect, width: scaled(screen_rect.w), height: scaled(screen_rect.h) })
}

/// The long edges the mapping's one ratio comes from: the capture's and the image's.
fn edges(mapping: &ImageMapping) -> Result<(u64, u64), MappingError> {
    let rect = mapping.screen_rect;
    if rect.w == 0 || rect.h == 0 {
        return Err(MappingError::EmptyCapture);
    }
    if mapping.width == 0
        || mapping.height == 0
        || mapping.width > rect.w
        || mapping.height > rect.h
    {
        return Err(MappingError::EmptyImage);
    }
    let source = rect.w.max(rect.h);
    let target = mapping.width.max(mapping.height);
    Ok((u64::from(source), u64::from(target)))
}

/// The first screen pixel the image pixel `(x, y)` shows: `origin + image_px * ratio`, as the
/// mapping line states it, rounded up and kept inside the capture, so [`to_image`] maps it back
/// to the same pixel. The last row or column of an image whose size was rounded up may show
/// less than one whole screen pixel; its point is the capture's last screen pixel.
///
/// # Errors
///
/// [`MappingError::OutsideImage`] when the pixel is not in the image,
/// [`MappingError::OffScreen`] when its point does not fit screen coordinates, and the errors
/// of an empty capture or image.
pub fn to_screen(mapping: &ImageMapping, x: u32, y: u32) -> Result<Point, MappingError> {
    let (source, target) = edges(mapping)?;
    if x >= mapping.width || y >= mapping.height {
        return Err(MappingError::OutsideImage {
            x,
            y,
            width: mapping.width,
            height: mapping.height,
        });
    }
    let rect = mapping.screen_rect;
    let axis = |pixel: u32, origin: i32, extent: u32| {
        let first = (u64::from(pixel) * source).div_ceil(target);
        let offset = i64::try_from(first.min(u64::from(extent) - 1)).ok()?;
        i32::try_from(i64::from(origin).checked_add(offset)?).ok()
    };
    match (axis(x, rect.x, rect.w), axis(y, rect.y, rect.h)) {
        (Some(x), Some(y)) => Ok(Point { x, y }),
        _ => Err(MappingError::OffScreen),
    }
}

/// The image pixel that shows the screen point, or `None` when the capture does not cover it.
#[must_use]
pub fn to_image(mapping: &ImageMapping, point: Point) -> Option<(u32, u32)> {
    let (source, target) = edges(mapping).ok()?;
    let rect = mapping.screen_rect;
    let axis = |position: i32, origin: i32, extent: u32, pixels: u32| {
        let offset = u64::try_from(i64::from(position) - i64::from(origin)).ok()?;
        if offset >= u64::from(extent) {
            return None;
        }
        let pixel = (offset * target / source).min(u64::from(pixels) - 1);
        u32::try_from(pixel).ok()
    };
    Some((
        axis(point.x, rect.x, rect.w, mapping.width)?,
        axis(point.y, rect.y, rect.h, mapping.height)?,
    ))
}

/// The mapping line a screenshot reply states beside its image, with the ratio to four decimal
/// places: `image 1280x800 covers screen rect x=0 y=0 w=1920 h=1200; screen = origin +
/// image_px * 1.5`.
///
/// # Errors
///
/// The errors of an empty capture or image.
pub fn mapping_line(mapping: &ImageMapping) -> Result<String, MappingError> {
    let (source, target) = edges(mapping)?;
    let rect = mapping.screen_rect;
    Ok(format!(
        "image {}x{} covers screen rect x={} y={} w={} h={}; screen = origin + image_px * {}",
        mapping.width,
        mapping.height,
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        ratio(source, target),
    ))
}

/// `source / target` to four decimal places, rounded half up, without trailing zeros.
fn ratio(source: u64, target: u64) -> String {
    let scaled = (source * 10_000 + target / 2) / target;
    let (whole, fraction) = (scaled / 10_000, scaled % 10_000);
    if fraction == 0 {
        return whole.to_string();
    }
    let digits = format!("{fraction:04}");
    format!("{whole}.{}", digits.trim_end_matches('0'))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn maps_displays_of_1280x800_logical_pixels_at_100_125_150_and_200_percent() {
        let cases = [
            (rect(0, 0, 1280, 800), "1"),
            (rect(0, 0, 1600, 1000), "1.25"),
            (rect(0, 0, 1920, 1200), "1.5"),
            (rect(0, 0, 2560, 1600), "2"),
        ];
        for (screen, ratio) in cases {
            let mapping = image_mapping(screen, None).unwrap();
            assert_eq!((mapping.width, mapping.height), (1280, 800), "{screen:?}");
            let line = mapping_line(&mapping).unwrap();
            let expected = format!(
                "image 1280x800 covers screen rect x=0 y=0 w={} h={}; \
                 screen = origin + image_px * {ratio}",
                screen.w, screen.h
            );
            assert_eq!(line, expected, "{screen:?}");
            let corner = to_screen(&mapping, 1279, 799).unwrap();
            let last = Point {
                x: i32::try_from(screen.w).unwrap() - 1,
                y: i32::try_from(screen.h).unwrap() - 1,
            };
            assert!(corner.x <= last.x && corner.y <= last.y, "{screen:?}: inside, {corner:?}");
            assert_eq!(to_image(&mapping, corner), Some((1279, 799)), "{screen:?}");
        }
        let middle = image_mapping(rect(0, 0, 1920, 1200), None).unwrap();
        assert_eq!(to_screen(&middle, 640, 400).unwrap(), Point { x: 960, y: 600 }, "centre");
        assert_eq!(to_screen(&middle, 0, 0).unwrap(), Point { x: 0, y: 0 }, "first pixel");
        assert_eq!(to_screen(&middle, 1, 1).unwrap(), Point { x: 2, y: 2 }, "1.5 rounds up");
        assert_eq!(to_screen(&middle, 2, 3).unwrap(), Point { x: 3, y: 5 }, "as the line says");
    }

    #[test]
    fn keeps_the_origin_of_monitors_left_of_and_above_the_primary() {
        let left = image_mapping(rect(-1920, 0, 1920, 1080), None).unwrap();
        assert_eq!((left.width, left.height), (1280, 720), "the left monitor");
        assert_eq!(
            mapping_line(&left).unwrap(),
            "image 1280x720 covers screen rect x=-1920 y=0 w=1920 h=1080; \
             screen = origin + image_px * 1.5"
        );
        assert_eq!(to_screen(&left, 0, 0).unwrap(), Point { x: -1920, y: 0 }, "its origin");
        assert_eq!(to_screen(&left, 1279, 0).unwrap(), Point { x: -1, y: 0 }, "its right edge");
        assert_eq!(to_screen(&left, 1, 0).unwrap(), Point { x: -1918, y: 0 }, "rounded up");
        assert_eq!(to_image(&left, Point { x: -1, y: 1079 }), Some((1279, 719)), "its corner");
        assert_eq!(to_image(&left, Point { x: 0, y: 0 }), None, "the primary is not in it");

        let above = image_mapping(rect(320, -1440, 2560, 1440), None).unwrap();
        assert_eq!((above.width, above.height), (1280, 720), "the monitor above");
        assert_eq!(to_screen(&above, 640, 360).unwrap(), Point { x: 1600, y: -720 }, "centre");
        assert_eq!(to_image(&above, Point { x: 320, y: -1440 }), Some((0, 0)), "its origin");
        assert_eq!(to_image(&above, Point { x: 319, y: -1440 }), None, "left of it");
        assert_eq!(to_image(&above, Point { x: 320, y: 0 }), None, "below it");
    }

    #[test]
    fn sizes_windows_regions_and_portrait_monitors_by_the_long_edge() {
        let cases = [
            (rect(0, 0, 1366, 768), None, (1280, 720), "1.0672"),
            (rect(0, 0, 1200, 1920), None, (800, 1280), "1.5"),
            (rect(100, 50, 640, 480), None, (640, 480), "1"),
            (rect(0, 0, 3840, 2160), Some(1920), (1920, 1080), "2"),
            (rect(0, 0, 3840, 2160), Some(0), (3840, 2160), "1"),
            (rect(0, 0, 1920, 1080), Some(4000), (1920, 1080), "1"),
            (rect(0, 0, 5000, 2), None, (1280, 1), "3.9063"),
        ];
        for (screen, edge, size, ratio) in cases {
            let mapping = image_mapping(screen, edge).unwrap();
            assert_eq!((mapping.width, mapping.height), size, "{screen:?} {edge:?}");
            let line = mapping_line(&mapping).unwrap();
            assert!(line.ends_with(&format!("image_px * {ratio}")), "{line}");
        }
    }

    #[test]
    fn a_thin_capture_maps_each_row_back_to_itself() {
        let thin = image_mapping(rect(0, 0, 1, 3917), Some(3565)).unwrap();
        assert_eq!((thin.width, thin.height), (1, 3565), "one pixel across");
        for row in [0, 227, 1003, 3563] {
            let point = to_screen(&thin, 0, row).unwrap();
            assert_eq!(to_image(&thin, point), Some((0, row)), "row {row}");
        }
    }

    #[test]
    fn refuses_empty_captures_and_points_outside_the_image() {
        assert_eq!(image_mapping(rect(0, 0, 0, 10), None), Err(MappingError::EmptyCapture));
        assert_eq!(image_mapping(rect(0, 0, 10, 0), None), Err(MappingError::EmptyCapture));
        let mapping = image_mapping(rect(0, 0, 1920, 1200), None).unwrap();
        let outside = MappingError::OutsideImage { x: 1280, y: 0, width: 1280, height: 800 };
        assert_eq!(to_screen(&mapping, 1280, 0), Err(outside), "one past the edge");
        let empty = ImageMapping { width: 0, ..mapping };
        assert_eq!(to_screen(&empty, 0, 0), Err(MappingError::EmptyImage), "no pixels");
        assert_eq!(mapping_line(&empty), Err(MappingError::EmptyImage), "no line");
        assert_eq!(to_image(&empty, Point { x: 0, y: 0 }), None, "no pixel");
        let larger = ImageMapping { width: 2000, ..mapping };
        assert_eq!(mapping_line(&larger), Err(MappingError::EmptyImage), "never enlarged");
        let flat = ImageMapping { screen_rect: rect(0, 0, 0, 1200), ..mapping };
        assert_eq!(to_screen(&flat, 0, 0), Err(MappingError::EmptyCapture), "no area");
        assert_eq!(mapping_line(&flat), Err(MappingError::EmptyCapture), "no line");
        let edge = image_mapping(rect(i32::MAX - 9, 0, 1920, 1200), None).unwrap();
        assert_eq!(to_screen(&edge, 1279, 0), Err(MappingError::OffScreen), "past i32");
        assert_eq!(to_screen(&edge, 0, 0).unwrap().x, i32::MAX - 9, "its origin still maps");
    }

    proptest! {
        #[test]
        fn every_pixel_lands_in_the_capture_within_a_pixel_of_the_line_and_maps_back(
            x in -10_000_i32..10_000,
            y in -10_000_i32..10_000,
            w in 1_u32..8_000,
            h in 1_u32..8_000,
            edge in prop::option::of(0_u32..4_000),
            px in any::<u32>(),
            py in any::<u32>(),
        ) {
            let mapping = image_mapping(rect(x, y, w, h), edge).unwrap();
            prop_assert!(mapping.width <= w && mapping.height <= h, "{:?}", mapping);
            prop_assert!(mapping.width >= 1 && mapping.height >= 1, "{:?}", mapping);
            let (px, py) = (px % mapping.width, py % mapping.height);
            let point = to_screen(&mapping, px, py).unwrap();
            let right = i64::from(x) + i64::from(w);
            let bottom = i64::from(y) + i64::from(h);
            prop_assert!(i64::from(point.x) >= i64::from(x) && i64::from(point.x) < right);
            prop_assert!(i64::from(point.y) >= i64::from(y) && i64::from(point.y) < bottom);
            // Within a pixel of `origin + image_px * ratio`, the point a model reaches from the
            // line, with the ratio exact rather than cut to four places.
            let line_x = i64::from(x) * i64::from(mapping.width.max(mapping.height));
            let exact_x = line_x + i64::from(px) * i64::from(w.max(h));
            let reached = i64::from(point.x) * i64::from(mapping.width.max(mapping.height));
            let pixel = i64::from(mapping.width.max(mapping.height));
            prop_assert!((reached - exact_x).abs() < pixel, "{:?} {:?}", point, mapping);
            // A pixel shows a whole screen pixel unless it is a rounded-up last row or column.
            let source = u64::from(w.max(h));
            let target = u64::from(mapping.width.max(mapping.height));
            let whole = |pixel: u32, extent: u32| {
                (u64::from(pixel) * source).div_ceil(target) < u64::from(extent)
            };
            let (back_x, back_y) = to_image(&mapping, point).unwrap();
            if whole(px, w) {
                prop_assert_eq!(back_x, px, "{:?}", mapping);
            } else {
                prop_assert_eq!(i64::from(point.x), right - 1, "{:?}", mapping);
            }
            if whole(py, h) {
                prop_assert_eq!(back_y, py, "{:?}", mapping);
            } else {
                prop_assert_eq!(i64::from(point.y), bottom - 1, "{:?}", mapping);
            }
        }
    }
}
