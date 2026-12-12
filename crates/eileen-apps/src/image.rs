//! Sharpness on decoded stills for the before and after checks of `apps_image`.

use std::ops::Range;

/// Why a still cannot be scored at the requested box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SharpnessError {
    /// A decoded frame needs one byte per pixel and nonzero dimensions.
    #[error("the image dimensions do not describe the supplied pixels")]
    InvalidFrame,
    /// Both measurements must use the same box, so it cannot be clipped to fit.
    #[error("the sharpness box extends outside the image")]
    OutsideFrame,
    /// No pixel in the box has all four neighbours in the box.
    #[error("the sharpness box must be at least 3 pixels wide and 3 pixels high")]
    TooSmall,
}

/// The population variance of the four-neighbour Laplacian in a box (BUILD.md section 2.7).
///
/// `luma` holds packed rows of 8-bit luminance. Both ranges are zero-based and end-exclusive.
/// Only score pixels whose four neighbours are in the box, so edges outside the face cannot
/// affect its score. A 3 by 3 box has just one response and therefore zero variance.
pub fn sharpness(
    luma: &[u8],
    width: usize,
    height: usize,
    columns: Range<usize>,
    rows: Range<usize>,
) -> Result<f64, SharpnessError> {
    if luma.is_empty() || width.checked_mul(height) != Some(luma.len()) {
        return Err(SharpnessError::InvalidFrame);
    }
    if columns.end > width || rows.end > height {
        return Err(SharpnessError::OutsideFrame);
    }
    if columns.len() < 3 || rows.len() < 3 {
        return Err(SharpnessError::TooSmall);
    }

    // The checked frame size bounds every row offset, including the end of the last row.
    let row = |y: usize| {
        let offset = y * width;
        luma.get(offset + columns.start..offset + columns.end).ok_or(SharpnessError::OutsideFrame)
    };
    let mut above = row(rows.start)?;
    let mut middle = row(rows.start + 1)?;
    let mut count = 0.0;
    let mut mean = 0.0;
    let mut squared_deviations = 0.0;
    for y in rows.skip(2) {
        let below = row(y)?;
        let vertical = above.iter().zip(below).skip(1);
        for (&[left, centre, right], (&up, &down)) in middle.array_windows().zip(vertical) {
            let laplacian = f64::from(left) + f64::from(right) + f64::from(up) + f64::from(down)
                - 4.0 * f64::from(centre);
            // Welford's update keeps the variance in one pass without storing a response image.
            count += 1.0;
            let delta = laplacian - mean;
            mean += delta / count;
            squared_deviations += delta * (laplacian - mean);
        }
        (above, middle) = (middle, below);
    }
    Ok(squared_deviations / count)
}

#[cfg(test)]
mod tests {
    use super::{SharpnessError, sharpness};

    #[test]
    fn measures_population_variance_inside_the_box() -> Result<(), SharpnessError> {
        // The two interior pixels have Laplacians -14 and 12. Their mean is -1.
        let crop = [[0, 0, 8, 0], [0, 4, 0, 0], [0, 2, 0, 0]];
        let mut frame = [[255; 8]; 6];
        for (row, pixels) in frame[2..5].iter_mut().zip(crop) {
            row[3..7].copy_from_slice(&pixels);
        }
        let score = sharpness(frame.as_flattened(), 8, 6, 3..7, 2..5)?;
        assert!((score - 169.0).abs() < 1e-10, "variance in the selected box was {score}");
        Ok(())
    }

    #[test]
    fn measures_vertical_and_horizontal_detail() -> Result<(), SharpnessError> {
        // A white dot contributes -1020 at the centre and +255 at each of four neighbours.
        let mut frame = [[0; 5]; 5];
        frame[2][2] = 255;
        let score = sharpness(frame.as_flattened(), 5, 5, 0..5, 0..5)?;
        assert!((score - 144_500.0).abs() < 1e-8, "variance around the white dot was {score}");
        let single = sharpness(frame.as_flattened(), 5, 5, 1..4, 1..4)?;
        assert!(single.abs() < f64::EPSILON, "a single response has zero variance");
        Ok(())
    }

    #[test]
    fn flat_crops_have_no_sharpness() -> Result<(), SharpnessError> {
        let mut frame = [[0; 6]; 6];
        for row in &mut frame[2..] {
            row[1..].fill(255);
        }
        let score = sharpness(frame.as_flattened(), 6, 6, 1..6, 2..6)?;
        assert!(score.abs() < f64::EPSILON, "outside contrast changed the score to {score}");
        Ok(())
    }

    #[test]
    fn sharpening_a_soft_edge_beats_the_benchmark_threshold() -> Result<(), SharpnessError> {
        let edge = [64, 64, 80, 144, 160, 160];
        let mut sharpened = edge;
        // Apply [-1, 6, -1] / 4 across a vertical edge, leaving its flat ends alone.
        for ([left, middle, right], pixel) in edge.array_windows().zip(&mut sharpened[1..]) {
            let filtered = 6 * i16::from(*middle) - i16::from(*left) - i16::from(*right);
            *pixel = u8::try_from(filtered / 4).expect("the test edge does not clip");
        }
        let before = sharpness(&edge.repeat(5), 6, 5, 0..6, 0..5)?;
        let after = sharpness(&sharpened.repeat(5), 6, 5, 0..6, 0..5)?;
        assert!((before - 1280.0).abs() < 1e-10, "soft edge scored {before}");
        assert!((after - 3272.0).abs() < 1e-10, "sharpened edge scored {after}");
        assert!(after >= 1.15 * before, "sharpness went from {before} to {after}");
        Ok(())
    }

    #[test]
    fn rejects_invalid_frames_and_boxes() {
        assert_eq!(
            sharpness(&[], 0, 0, 0..0, 0..0),
            Err(SharpnessError::InvalidFrame),
            "an empty frame has no pixels to measure"
        );
        let frame = &[0; 20];
        for (width, height) in [(5, 5), (4, 4), (usize::MAX, 4)] {
            assert_eq!(
                sharpness(frame, width, height, 0..4, 0..4),
                Err(SharpnessError::InvalidFrame),
                "mismatched dimensions {width} by {height}"
            );
        }
        for (columns, rows) in [(2..6, 0..4), (0..5, 1..5), (0..usize::MAX, 0..4)] {
            assert_eq!(
                sharpness(frame, 5, 4, columns, rows),
                Err(SharpnessError::OutsideFrame),
                "a box outside the image must not be silently clipped"
            );
        }
        for (columns, rows) in [(2..4, 0..4), (0..5, 1..3), (1..1, 0..4)] {
            assert_eq!(
                sharpness(frame, 5, 4, columns, rows),
                Err(SharpnessError::TooSmall),
                "the box must hold a complete neighbourhood"
            );
        }
    }
}
