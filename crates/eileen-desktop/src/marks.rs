//! Set-of-mark layout for a screenshot. Inputs are physical virtual-screen pixels.
//! Output rectangles are in image pixels, with exclusive right and bottom edges.

use eileen_contracts::desktop::Rect;

// The proof's palette in the platform image's RGBA order.
const PALETTE: [[u8; 4]; 6] = [
    [230, 0, 0, 255],
    [0, 150, 0, 255],
    [160, 0, 200, 255],
    [230, 120, 0, 255],
    [0, 90, 180, 255],
    [200, 0, 120, 255],
];

/// Why a capture cannot be mapped into image coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LayoutError {
    /// A source dimension is zero.
    #[error("the capture is empty")]
    EmptyCapture,
    /// The scaled image must fit the signed coordinates of a rectangle.
    #[error("the image is too large for mark coordinates")]
    ImageTooLarge,
}

/// An indexed element as it will appear on the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    /// The original `desktop_tree` index, also used by `desktop_click_element`.
    pub index: u32,
    /// Bounds of the one-pixel outline, clipped to the capture.
    pub outline: Rect,
    /// Background for the decimal index, omitted if the whole number cannot fit.
    pub label: Option<Rect>,
    /// Outline and label background colour. Digits are white.
    pub rgba: [u8; 4],
}

/// Dimensions of the scaled capture and marks in drawing order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// One entry per visible, nonempty outline.
    pub marks: Vec<Mark>,
}

/// Fit the long edge to `max_edge_px` without enlarging the capture. Zero keeps its size.
/// Consume colours in tree order, even for elements clipped out of this screenshot.
pub fn layout(
    screen: Rect,
    max_edge_px: u32,
    elements: &[(u32, Rect)],
) -> Result<Layout, LayoutError> {
    if screen.w == 0 || screen.h == 0 {
        return Err(LayoutError::EmptyCapture);
    }
    let source = screen.w.max(screen.h);
    let target = if max_edge_px == 0 { source } else { source.min(max_edge_px) };
    let scale = Scale {
        source: i64::from(source),
        target: i32::try_from(target).map_err(|_| LayoutError::ImageTooLarge)?,
    };
    let width = scale.edge(i64::from(screen.w), screen.w)?;
    let height = scale.edge(i64::from(screen.h), screen.h)?;
    let mut marks = Vec::new();
    for (&(index, rect), rgba) in elements.iter().zip(PALETTE.into_iter().cycle()) {
        let x = i64::from(rect.x) - i64::from(screen.x);
        let y = i64::from(rect.y) - i64::from(screen.y);
        let left = scale.edge(x, screen.w)?;
        let top = scale.edge(y, screen.h)?;
        let right = scale.edge(x + i64::from(rect.w), screen.w)?;
        let bottom = scale.edge(y + i64::from(rect.h), screen.h)?;
        if right > left && bottom > top {
            let outline = Rect {
                x: i32::try_from(left).map_err(|_| LayoutError::ImageTooLarge)?,
                y: i32::try_from(top).map_err(|_| LayoutError::ImageTooLarge)?,
                w: right - left,
                h: bottom - top,
            };
            let label = label(index, outline, width, height);
            marks.push(Mark { index, outline, label, rgba });
        }
    }
    Ok(Layout { width, height, marks })
}

/// Both axes use the long edge's ratio. Rounding the size separately from the position
/// can move the far edge by one pixel.
#[derive(Clone, Copy)]
struct Scale {
    source: i64,
    target: i32,
}

impl Scale {
    fn edge(self, offset: i64, limit: u32) -> Result<u32, LayoutError> {
        // Clip before multiplying. Even u32::MAX * i32::MAX plus half the source fits i64.
        let distance = offset.clamp(0, i64::from(limit));
        let rounded = (distance * i64::from(self.target) + self.source / 2) / self.source;
        // A very thin capture still has one pixel along its short axis.
        let edge = if distance == i64::from(limit) { rounded.max(1) } else { rounded };
        u32::try_from(edge).map_err(|_| LayoutError::ImageTooLarge)
    }
}

fn label(index: u32, outline: Rect, width: u32, height: u32) -> Option<Rect> {
    // Each 3 by 5 digit uses two pixels per dot, with one dot of spacing and padding.
    let digits = index.max(1).ilog10() + 1;
    let w = 8 * digits + 2;
    let h = 14;
    // Shift inward at the far edges. A cropped number could identify a different control.
    let x = outline.x.min(i32::try_from(width.checked_sub(w)?).ok()?);
    let y = outline.y.min(i32::try_from(height.checked_sub(h)?).ok()?);
    Some(Rect { x, y, w, h })
}

#[cfg(test)]
mod tests {
    use eileen_contracts::desktop::Rect;

    use super::{LayoutError, layout};

    const fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn maps_both_edges_from_the_capture_origin() {
        let screen = rect(-1920, -1200, 1920, 1200);
        let elements = [(12, rect(-1904, -1171, 31, 31))];
        let image = layout(screen, 1280, &elements).unwrap();
        assert_eq!((image.width, image.height), (1280, 800));
        let mark = &image.marks[0];
        assert_eq!(mark.index, 12);
        assert_eq!(mark.outline, rect(11, 19, 20, 21));
        assert_eq!(mark.label, Some(rect(11, 19, 18, 14)));
    }

    #[test]
    fn keeps_labels_at_image_size_across_scales() {
        for unit in [4, 5, 6, 8] {
            let side = u32::try_from(unit).unwrap();
            let screen = rect(-800, 0, 80 * side, 100 * side);
            let elements = [(105, rect(-800 + 10 * unit, 3 * unit, side, 2 * side))];
            let image = layout(screen, 400, &elements).unwrap();
            assert_eq!((image.width, image.height), (320, 400));
            assert_eq!(image.marks[0].outline, rect(40, 12, 4, 8));
            assert_eq!(image.marks[0].label, Some(rect(40, 12, 26, 14)));
        }
    }

    #[test]
    fn clips_marks_and_keeps_whole_numbers_visible() {
        let screen = rect(100, 200, 100, 80);
        let elements = [
            (0, rect(99, 198, 12, 8)),
            (42, rect(197, 277, 40, 40)),
            (9, rect(200, 200, 10, 10)),
            (8, rect(110, 210, 0, 10)),
        ];
        let image = layout(screen, 1280, &elements).unwrap();
        assert_eq!((image.width, image.height), (100, 80));
        assert_eq!(image.marks.len(), 2);
        assert_eq!(image.marks[0].outline, rect(0, 0, 11, 6));
        assert_eq!(image.marks[0].label, Some(rect(0, 0, 10, 14)));
        assert_eq!(image.marks[1].outline, rect(97, 77, 3, 3));
        assert_eq!(image.marks[1].label, Some(rect(82, 66, 18, 14)));
    }

    #[test]
    fn preserves_tree_order_and_cycles_colours() {
        let screen = rect(0, 0, 100, 100);
        let elements = [90, 3, 4, 1, 7, 5, 0].map(|index| (index, screen));
        let image = layout(screen, 0, &elements).unwrap();
        let indices: Vec<_> = image.marks.iter().map(|m| m.index).collect();
        assert_eq!(indices, [90, 3, 4, 1, 7, 5, 0]);
        assert_eq!(image.marks[0].rgba, [230, 0, 0, 255]);
        assert_eq!(image.marks[1].rgba, [0, 150, 0, 255]);
        assert_eq!(image.marks[6].rgba, image.marks[0].rgba);
    }

    #[test]
    fn skips_collapsed_outlines_and_unreadable_labels() {
        let screen = rect(0, 0, 10, 100);
        let elements = [(1, rect(0, 0, 1, 1)), (2, screen)];
        let image = layout(screen, 10, &elements).unwrap();
        assert_eq!((image.width, image.height), (1, 10));
        assert_eq!(image.marks.len(), 1);
        assert_eq!(image.marks[0].index, 2);
        assert_eq!(image.marks[0].label, None);
        assert_eq!(image.marks[0].rgba, [0, 150, 0, 255]);
    }

    #[test]
    fn checks_capture_bounds_before_mapping() {
        assert_eq!(layout(Rect::default(), 1280, &[]), Err(LayoutError::EmptyCapture));
        let screen = rect(i32::MIN, 0, u32::MAX, u32::MAX);
        assert_eq!(layout(screen, 0, &[]), Err(LayoutError::ImageTooLarge));
        let elements = [(u32::MAX, screen), (1, rect(i32::MAX, 0, u32::MAX, 1))];
        let image = layout(screen, 1280, &elements).unwrap();
        assert_eq!(image.marks.len(), 1);
        assert_eq!(image.marks[0].outline, rect(0, 0, 1280, 1280));
        assert_eq!(image.marks[0].label, Some(rect(0, 0, 82, 14)));
    }
}
