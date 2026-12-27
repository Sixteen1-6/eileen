//! The pixels of a still, for `apps_image` (BUILD.md section 2.7, "Face and sharpness"): how
//! sharp a face is, so that Eileen can tell whether an edit made it any sharper.
//!
//! The usual measure is the variance of the Laplacian. The Laplacian of a pixel is what its four
//! neighbours add up to, less four times the pixel. That finds the blurry pictures in a folder,
//! but it is wrong about many edits. It goes with the square of the contrast, so 7.3 percent more
//! contrast is 15 percent more of it. And it goes mostly by the finest detail, which on a blurry
//! face is the grain. A sharpen filter that is too fine for the blur makes it several times as
//! much, while the face looks as soft as before.
//!
//! [`sharpness`] is that measure with four changes:
//!
//! - The face is averaged down to small cells first, so most of the grain drops out.
//! - What is left of the grain is taken off again, as far as it differs from cell to cell. How much
//!   that is shows in the second differences along the rows of those down the columns: the shapes
//!   of a face leave little there, and such grain as much as anywhere (Immerkær, "Fast Noise
//!   Variance Estimation", 1996).
//! - It is divided by the same measure for cells a tenth of the face in size. So contrast and
//!   brightness drop out, and so does most of a change of light.
//! - Only the middle of the face counts, and the cells right around it. Most of the hair and the
//!   background is further out, and so is the edge of the mask that the edit has.
//!
//! The number is for comparing one box on two stills of the same frame. Of two different faces it
//! says little, since a beard has more detail than a cheek.

use eileen_contracts::desktop::Rect;

use crate::faces::crop_box;

/// How many cells the shorter side of a face's box has for the coarse detail.
const COARSE: u32 = 10;

/// How much of the box's width and height the oval has whose cells count.
const MIDDLE: f64 = 0.75;

/// How many pixels each side of a face's box needs. On a smaller face the small cells are so close
/// to the coarse ones in size that sharpening raises the detail of both.
const MIN_SIDE: u32 = 32;

/// How many coarse cells have to count. A square box has 44 when all of it is on the still, and 14
/// when half of it is.
const MIN_COUNTED: f64 = 12.0;

/// What the fine and the coarse detail each have to be above: the square of one tone. Less than that
/// may as well come from the rounding to whole tones, which is all that an even gradient has.
const LEAST: f64 = 1.0;

/// Why the sharpness of a face cannot be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SharpnessError {
    /// There are no pixels, or not as many as the still's size says.
    #[error("the still does not have as many pixels as its width and height say")]
    BadStill,
    /// A side of the box has fewer than 32 pixels.
    #[error("the face is too small on the still to measure how sharp it is")]
    TooSmall,
    /// No part of the box is on the still.
    #[error("the face's box lies outside the still")]
    Outside,
    /// Less than about half of the face is on the still.
    #[error("too little of the face is on the still to measure how sharp it is")]
    CutOff,
    /// The face has one tone, as on a black frame, or goes evenly from one to another. Or it is so
    /// faint, or so soft on a close-up, that the rounding to whole tones decides, or nearly all that
    /// it has may as well be grain. This is an error because a number would say nothing about the
    /// face. Any later number is at least 1.15 times that of a black frame, which is 0, and an even
    /// gradient can have a higher one than a sharp face.
    #[error("the face has too little detail on the still to measure how sharp it is")]
    NoDetail,
}

/// How sharp the face in the box `face` is on a still: the higher, the sharper.
///
/// `luma` is the still's brightness, 8 bits for each pixel, row after row from the top left. Where
/// the box goes past the still's edge, the part of the face that is on the still is measured.
pub fn sharpness(luma: &[u8], width: u32, height: u32, face: Rect) -> Result<f64, SharpnessError> {
    let size = |pixels: u32| usize::try_from(pixels).map_err(|_| SharpnessError::BadStill);
    let row = size(width)?;
    if luma.is_empty() || row.checked_mul(size(height)?) != Some(luma.len()) {
        return Err(SharpnessError::BadStill);
    }
    let shorter = face.w.min(face.h);
    if shorter < MIN_SIDE {
        return Err(SharpnessError::TooSmall);
    }
    let shown = crop_box(face, 0, width, height).ok_or(SharpnessError::Outside)?;

    // What is shown starts on the still, so neither of these is below 0.
    let start = |at: i32| usize::try_from(at).map_err(|_| SharpnessError::Outside);
    let (left, top) = (start(shown.x)?, start(shown.y)?);
    let rows = luma.chunks_exact(row).skip(top).map(|pixels| pixels.iter().skip(left));
    let coarse = Detail::of(rows.clone(), shown, face, COARSE);
    if coarse.laplacian.count < MIN_COUNTED {
        return Err(SharpnessError::CutOff);
    }
    let fine = Detail::of(rows, shown, face, fine_cells(shorter));

    // Grain that differs from cell to cell at random adds its own variance to both, times the sum of
    // the squares of the factors in each: 4 + 16 for the Laplacian and 4 + 16 + 16 for the other.
    let grain = fine.cross.variance() * 20.0 / 36.0;
    let detail = fine.laplacian.variance() - grain;
    let broad = coarse.laplacian.variance();
    if detail.min(broad) <= LEAST || detail <= fine.laplacian.variance() / 10.0 {
        return Err(SharpnessError::NoDetail);
    }
    Ok(detail / broad)
}

/// How many cells the shorter side of a face's box has for the fine detail: 4 times the square root
/// of its pixels, rounded down.
///
/// So the more pixels a face has, the finer is the detail that counts, and the more pixels are in
/// each cell too, which take out the grain. With one number for all faces, either the grain of a
/// small one counts or a slight blur on a close-up is lost.
const fn fine_cells(shorter: u32) -> u32 {
    shorter.saturating_mul(16).isqrt()
}

/// How much the cells in the middle of a face differ from those around them, in tones.
struct Detail {
    /// The Laplacian: what the four neighbours of a cell add up to, less four times the cell.
    laplacian: Spread,
    /// The second differences along the rows of those down the columns: what the four corners
    /// around a cell add up to, less twice the four neighbours, and four times the cell.
    cross: Spread,
}

impl Detail {
    /// Averages what is `shown` of a face on a still down to square cells, `cells` of them along the
    /// shorter side of its box, and looks at each that has cells all around it.
    ///
    /// `rows` are the still's pixels from the first row and the first column that are shown.
    fn of<'a>(
        rows: impl Iterator<Item = impl Iterator<Item = &'a u8>>,
        shown: Rect,
        face: Rect,
        cells: u32,
    ) -> Self {
        let shorter = face.w.min(face.h);
        let whole = |length: u32| {
            usize::try_from(u64::from(length) * u64::from(cells) / u64::from(shorter)).unwrap_or(0)
        };
        // A cell is at least a pixel wide, so there are no more of them than of the pixels shown.
        let mut means = vec![vec![0.0; whole(shown.w)]; whole(shown.h)];
        for (pixels, (line, heights)) in rows.zip(shares(shown.h, cells, shorter)) {
            for (pixel, (column, widths)) in pixels.zip(shares(shown.w, cells, shorter)) {
                for (means, height) in means.iter_mut().skip(line).zip(heights) {
                    for (mean, width) in means.iter_mut().skip(column).zip(widths) {
                        *mean += f64::from(*pixel) * height * width;
                    }
                }
            }
        }

        // The square of how far the middle of a cell is from the middle of the face, where the edge
        // of the box is 1.
        let size = f64::from(shorter) / f64::from(cells);
        let off = |at: u32, shown: i32, face: i32, length: u32| {
            let middle = f64::from(shown) - f64::from(face) + (f64::from(at) + 0.5) * size;
            (2.0 * middle / f64::from(length) - 1.0).powi(2)
        };
        let mut detail = Self { laplacian: Spread::default(), cross: Spread::default() };
        for (y, [above, middle, below]) in (1..).zip(means.array_windows()) {
            let around =
                above.array_windows().zip(middle.array_windows()).zip(below.array_windows());
            for (x, (([nw, n, ne], [w, cell, e]), [sw, s, se])) in (1..).zip(around) {
                let off = off(x, shown.x, face.x, face.w) + off(y, shown.y, face.y, face.h);
                if off <= MIDDLE.powi(2) {
                    let (sides, corners) = (n + w + e + s, nw + ne + sw + se);
                    detail.laplacian.add(sides - 4.0 * cell);
                    detail.cross.add(corners - 2.0 * sides + 4.0 * cell);
                }
            }
        }
        detail
    }
}

/// For each of `length` pixels the first cell that it lies in, and how much of that cell and of the
/// next one it fills, where `shorter` pixels are cut into `cells`.
///
/// Lengths are in a unit that makes a pixel `cells` and a cell `shorter` long, so that every part of
/// a pixel is a whole number, and no rounding adds up along a row.
fn shares(length: u32, cells: u32, shorter: u32) -> impl Iterator<Item = (usize, [f64; 2])> {
    let (mut cell, mut free) = (0, shorter);
    (0..length).map(move |_| {
        let first = cell;
        let here = free.min(cells);
        let next = cells - here;
        free -= here;
        if free == 0 {
            cell += 1;
            free = shorter - next;
        }
        (first, [here, next].map(|part| f64::from(part) / f64::from(shorter)))
    })
}

/// How far numbers lie from their mean, taken one by one (Welford's algorithm).
#[derive(Clone, Copy, Default)]
struct Spread {
    count: f64,
    mean: f64,
    /// The sum of the squares of the distances from the mean.
    squares: f64,
}

impl Spread {
    fn add(&mut self, number: f64) {
        self.count += 1.0;
        let distance = number - self.mean;
        self.mean += distance / self.count;
        self.squares += distance * (number - self.mean);
    }

    fn variance(&self) -> f64 {
        self.squares / self.count
    }
}

#[cfg(test)]
mod tests;
