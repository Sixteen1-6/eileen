//! The measure against a slow one written from the plan's words, and what it says of pictures made
//! here: a wave whose number can be worked out by hand, and soft faces of blurred noise, with edits
//! that sharpen them and edits that do something else.

use eileen_contracts::desktop::Rect;
use proptest::prelude::*;

use super::{SharpnessError, Spread, sharpness};

/// How many times as sharp a face has to be before Eileen calls it sharper (BUILD.md section 1,
/// story E7).
const MARK: f64 = 1.15;

const fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
    Rect { x, y, w, h }
}

/// A still of `width` by `height`, each pixel from its column and its row.
fn still(width: u32, height: u32, pixel: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| pixel(x, y)).collect()
}

/// The sharpness of a face that fills a square still.
fn square(side: u32, luma: &[u8]) -> f64 {
    sharpness(luma, side, side, rect(0, 0, side, side)).unwrap()
}

fn assert_close(number: f64, expected: f64, what: &str) {
    assert!((number / expected - 1.0).abs() < 1e-9, "{what}: {number} is not {expected}");
}

/// Numbers from 0 to 255 that look random and are the same in every run (Marsaglia's xorshift).
fn noise() -> impl Iterator<Item = u8> {
    std::iter::successors(Some(0x9e37_79b9_u32), |last| {
        let mut next = *last;
        next ^= next << 13;
        next ^= next >> 17;
        next ^= next << 5;
        Some(next)
    })
    .map(|number| number.to_be_bytes()[0])
}

/// The variance of some numbers.
fn variance(numbers: &[f64]) -> f64 {
    let count: f64 = numbers.iter().map(|_| 1.0).sum();
    let mean = numbers.iter().sum::<f64>() / count;
    numbers.iter().map(|number| (number - mean).powi(2)).sum::<f64>() / count
}

/// The number once more, slowly and by the words of section 2.7.
fn by_the_plan(luma: &[u8], width: u32, height: u32, face: Rect) -> Result<f64, SharpnessError> {
    let shorter = f64::from(face.w.min(face.h));
    if shorter < 32.0 {
        return Err(SharpnessError::TooSmall);
    }
    // Where the box begins and ends on the still.
    let shown = |at: i32, long: u32, end: u32| {
        (f64::from(at).max(0.0), (f64::from(at) + f64::from(long)).min(f64::from(end)))
    };
    let ((left, right), (top, bottom)) =
        (shown(face.x, face.w, width), shown(face.y, face.h, height));

    // The Laplacian of each cell that counts, and its second differences along the rows of those
    // down the columns.
    let measured = |cells: f64| -> (Vec<f64>, Vec<f64>) {
        let size = shorter / cells;
        let part = |pixel: u32, from: f64| {
            (f64::from(pixel + 1).min(from + size) - f64::from(pixel).max(from)).max(0.0) / size
        };
        let mean = |x: f64, y: f64| -> f64 {
            let rows = (0..height).zip(luma.chunks(width.try_into().unwrap()));
            rows.filter(|(row, _)| part(*row, y) > 0.0)
                .flat_map(|(row, pixels)| {
                    (0..width).zip(pixels).map(move |(column, pixel)| {
                        f64::from(*pixel) * part(column, x) * part(row, y)
                    })
                })
                .sum()
        };
        // From where each whole cell starts, along one side.
        let starts = |from: f64, to: f64| -> Vec<f64> {
            (0..1000)
                .map(|cell| from + f64::from(cell) * size)
                .take_while(|start| start + size < to + 1e-6)
                .collect()
        };
        let off = |start: f64, at: i32, long: u32| {
            (start + size / 2.0 - f64::from(at)) / (f64::from(long) / 2.0) - 1.0
        };
        let (mut laplacians, mut crosses) = (Vec::new(), Vec::new());
        let (columns, rows) = (starts(left, right), starts(top, bottom));
        for y in rows.windows(3) {
            for x in columns.windows(3) {
                if off(x[1], face.x, face.w).hypot(off(y[1], face.y, face.h)) <= 0.75 {
                    let cell = |across: usize, down: usize| mean(x[across], y[down]);
                    let around = cell(1, 0) + cell(0, 1) + cell(2, 1) + cell(1, 2);
                    laplacians.push(around - 4.0 * cell(1, 1));
                    let bend = |down| cell(0, down) - 2.0 * cell(1, down) + cell(2, down);
                    crosses.push(bend(0) - 2.0 * bend(1) + bend(2));
                }
            }
        }
        (laplacians, crosses)
    };

    let (coarse, _) = measured(10.0);
    if coarse.len() < 12 {
        return Err(SharpnessError::CutOff);
    }
    let (fine, crosses) = measured((4.0 * shorter.sqrt()).floor());
    let detail = variance(&fine) - variance(&crosses) * 20.0 / 36.0;
    if variance(&coarse) <= 1.0 || detail <= 1.0 || detail <= variance(&fine) / 10.0 {
        return Err(SharpnessError::NoDetail);
    }
    Ok(detail / variance(&coarse))
}

#[test]
fn it_is_the_number_of_the_plan() {
    let mut random = noise();
    let mut below = |end: i32| i32::from(random.next().unwrap()) % end;
    let mut cases = vec![(180, 140, rect(20, 15, 120, 104)), (150, 170, rect(-20, 30, 110, 134))];
    for _ in 0..60 {
        let mut side = |least: i32, most: i32| u32::try_from(least + below(most - least)).unwrap();
        let (width, height) = (side(36, 60), side(36, 60));
        let (w, h) = (side(30, 70), side(30, 70));
        cases.push((width, height, rect(below(50) - 25, below(50) - 25, w, h)));
    }
    let mut numbers = 0;
    for (width, height, face) in cases {
        let luma: Vec<u8> = noise()
            .zip(still(width, height, |x, y| u8::try_from(x * y / 9 % 200).unwrap()))
            .map(|(noise, pixel)| pixel + noise % 32)
            .collect();
        let what = format!("{width} by {height}, {face:?}");
        match (sharpness(&luma, width, height, face), by_the_plan(&luma, width, height, face)) {
            (Ok(number), Ok(plan)) => {
                numbers += 1;
                assert_close(number, plan, &what);
            }
            (number, plan) => assert_eq!(number, plan, "{what}"),
        }
    }
    assert!((20..50).contains(&numbers), "{numbers} of them have a number");
}

/// A still of 400 by 400 pixels from the tone of each small cell, which is 5 pixels wide on a face of
/// that size. The tones are in 25ths: in a cell without a whole one, some of its 25 pixels are a tone
/// brighter than the others.
fn from_cells(tone: impl Fn(u32, u32) -> u32) -> Vec<u8> {
    still(400, 400, |x, y| u8::try_from((tone(x / 5, y / 5) + x % 5 + y % 5 * 5) / 25).unwrap())
}

/// A wave whose slope changes by one step from each cell to the next: up for the first `half` of them
/// and down for as many after that. For 8 it is 6, 3, 1, 0, 0, 1, 3, 6, 10, 13, 15, 16, 16, 15, 13,
/// 10.
const fn wave(at: u32, half: u32) -> u32 {
    let place = at % half;
    let from_middle = if place < half / 2 { half / 2 - place } else { place + 1 - half / 2 };
    let value = from_middle * (from_middle - 1) / 2;
    if at / half % 2 == 1 { half * half / 4 - value } else { value }
}

#[test]
fn a_wave_has_the_number_that_one_works_out_by_hand() {
    // Half of this wave is as wide as a coarse cell. The Laplacian of each small cell is one step. The
    // mean of a coarse cell is 2.5 steps or 13.5, so the Laplacian there is twice 11 steps.
    let expected = 1.0 / 22.0_f64.powi(2);
    let all = rect(0, 0, 400, 400);
    for (step, dark) in [(26, 0), (30, 5000), (175, 1250), (375, 225)] {
        let what = format!("steps of {step} from {dark}");
        let upright = from_cells(|x, _| dark + step * wave(x, 8));
        assert_close(square(400, &upright), expected, &what);
        let lying = from_cells(|_, y| dark + step * wave(y, 8));
        assert_close(square(400, &lying), expected, &format!("lying, {what}"));
        // With half of the face past the edge, the other half is measured by the same cells.
        for (x, what) in [(-200, "the right half"), (200, "the left half")] {
            let number = sharpness(&lying, 400, 400, Rect { x, ..all }).unwrap();
            assert_close(number, expected, what);
        }
    }
    // A close-up of 1600 pixels has 160 small cells of 10 pixels, and a coarse one is as wide as 16
    // of them. Its mean is 10.5 steps or 53.5, and twice 43 steps are its Laplacian.
    let close = still(1600, 1600, |x, _| u8::try_from(3 * wave(x / 10, 16)).unwrap());
    assert_close(square(1600, &close), 1.0 / 86.0_f64.powi(2), "a close-up");
}

#[test]
fn grain_is_taken_off_and_may_not_be_nearly_all() {
    // The wave in steps of 11 tones, and every other small cell brighter, as on a chess board. That
    // adds 16 times the square of how much brighter to the variance of the Laplacian, and 64 times
    // the square to that of the cross, of which 20/36 are taken off again.
    let grainy = |more: u32| {
        let tone = |x, y| 25 * 11 * wave(x, 8) + if (x + y) % 2 == 0 { more } else { 0 };
        sharpness(&from_cells(tone), 400, 400, rect(0, 0, 400, 400))
    };
    let left = 11.0_f64.powi(2) - (64.0 * 20.0 / 36.0 - 16.0) * (56.0_f64 / 25.0).powi(2);
    let expected = left / (22.0 * 11.0_f64).powi(2);
    assert_close(grainy(56).unwrap(), expected, "11 of 100 parts are left");
    assert_eq!(grainy(57), Err(SharpnessError::NoDetail), "9 of 100 parts are left");
}

#[test]
fn less_than_a_tone_of_detail_is_none() {
    let measured = |tone: &dyn Fn(u32, u32) -> u32| {
        sharpness(&from_cells(tone), 400, 400, rect(0, 0, 400, 400)).err()
    };
    let nothing = Some(SharpnessError::NoDetail);
    // The fine detail is the square of the wave's step.
    assert_eq!(measured(&|x, _| 24 * wave(x, 8)), nothing, "24/25 of a tone in the small cells");
    assert_eq!(measured(&|x, _| 26 * wave(x, 8)), None, "26/25 of a tone in the small cells");
    // Of this wave each coarse cell has both halves. Every other column of them is brighter, and the
    // coarse detail is the square of twice that.
    let striped = |more: u32| move |x: u32, _: u32| 250 * wave(x, 4) + x / 8 % 2 * more;
    assert_eq!(measured(&striped(12)), nothing, "24/25 of a tone in the coarse cells");
    assert_eq!(measured(&striped(13)), None, "26/25 of a tone in the coarse cells");
}

#[test]
fn only_the_middle_of_the_face_counts() {
    // The face starts 30 pixels from the left and 20 from the top.
    let (width, height, face) = (300, 360, rect(30, 20, 200, 260));
    let mut plain = still(width, height, |x, y| u8::try_from((x * x / 7 + y * 3) % 200).unwrap());
    let measured = |luma: &[u8]| sharpness(luma, width, height, face).unwrap();
    let number = measured(&plain);
    // The square of how far a pixel is from the middle of the face: 100 at the edge of its box.
    let far = |x: u32, y: u32| {
        x.abs_diff(130).pow(2) * 100 / 100_u32.pow(2)
            + y.abs_diff(150).pow(2) * 100 / 130_u32.pow(2)
    };
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    for ((x, y), pixel) in pixels.zip(&mut plain) {
        if far(x, y) > 110 {
            *pixel = if (x + y) % 2 == 0 { 0 } else { 255 };
        }
    }
    assert_close(measured(&plain), number, "with a sharp background");
    let cheek = usize::try_from(150 * width + 130 - 70).unwrap();
    plain[cheek] = 255 - plain[cheek];
    let changed = measured(&plain);
    assert!((changed / number - 1.0).abs() > 1e-9, "with a dot on the cheek: {changed}");
}

/// A square picture, its tones in 1/1024 so that little is lost on the way.
#[derive(Clone)]
struct Picture {
    side: usize,
    tones: Vec<i64>,
}

impl Picture {
    fn of(side: usize, still: &[u8]) -> Self {
        Self { side, tones: still.iter().map(|pixel| i64::from(*pixel) << 10).collect() }
    }

    /// The picture as a still of 8 bits.
    fn still(&self) -> Vec<u8> {
        let bits = |tone: &i64| u8::try_from(((tone + 512) >> 10).clamp(0, 255)).unwrap();
        self.tones.iter().map(bits).collect()
    }

    /// Each tone from its column, its row and itself.
    fn map(&self, change: impl Fn(i64, i64, i64) -> i64) -> Self {
        let side = i64::try_from(self.side).unwrap();
        let at = (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
        let tones = at.zip(&self.tones).map(|((x, y), tone)| change(x, y, *tone)).collect();
        Self { side: self.side, tones }
    }

    /// Each pixel as the mean of those up to `radius` from it, along the rows and then the columns.
    /// After the last one comes the first again, as on a tile. Three times over makes it close to
    /// the blur of a lens.
    fn blurred(&self, radius: usize) -> Self {
        let (side, span) = (self.side, 2 * radius + 1);
        let near = |at: usize, step: usize| (at + side + step - radius) % side;
        let mean = |pixel: &dyn Fn(usize) -> i64| {
            (0..span).map(pixel).sum::<i64>() / i64::try_from(span).unwrap()
        };
        let mut tones = self.tones.clone();
        for _ in 0..3 {
            tones = (0..side * side)
                .map(|at| mean(&|step| tones[at / side * side + near(at % side, step)]))
                .collect();
            tones = (0..side * side)
                .map(|at| mean(&|step| tones[near(at / side, step) * side + at % side]))
                .collect();
        }
        Self { side, tones }
    }

    /// With grain, each pixel up to `most` brighter or darker.
    fn grained(&self, most: i64) -> Self {
        let mut grain = noise().skip(self.side * self.side);
        let mut tones = self.tones.clone();
        for tone in &mut tones {
            *tone += (i64::from(grain.next().unwrap()) % (2 * most + 1) - most) << 10;
        }
        Self { side: self.side, tones }
    }

    /// An unsharp mask: what a blur over `radius` takes away, added once more in `gain` percent.
    fn sharpened(&self, radius: usize, gain: i64) -> Self {
        let mut soft = self.blurred(radius);
        for (soft, tone) in soft.tones.iter_mut().zip(&self.tones) {
            *soft = tone + (tone - *soft) * gain / 100;
        }
        soft
    }

    /// With its contrast at `percent`, around the middle tone.
    fn with_contrast(&self, percent: i64) -> Self {
        self.map(|_, _, tone| (tone - MIDDLE_TONE) * percent / 100 + MIDDLE_TONE)
    }

    /// With light that is 30 percent more on the right and less on the left.
    fn lit_from_the_right(&self) -> Self {
        let side = i64::try_from(self.side).unwrap();
        self.map(|x, _, tone| tone * (side * 10 + (2 * x - side) * 3) / (side * 10))
    }

    /// This picture inside a soft oval on the face, and `outside` around it.
    fn in_an_oval_on(&self, outside: &Self) -> Self {
        let side = i64::try_from(self.side).unwrap();
        let mut tones = outside.map(|x, y, tone| {
            // 100 at the edge of the picture, by the square.
            let far = ((2 * x - side).pow(2) + (2 * y - side).pow(2)) * 100 / side.pow(2);
            let share = (2 * (110 - far)).clamp(0, 100);
            let inside = self.tones[usize::try_from(y * side + x).unwrap()];
            tone + (inside - tone) * share / 100
        });
        tones.side = self.side;
        tones
    }
}

const MIDDLE_TONE: i64 = 128 << 10;

/// A face that is soft by about `radius` pixels, with a little of a camera's grain.
fn soft_face(side: usize, radius: usize) -> Picture {
    let scene: Vec<u8> = noise().take(side * side).collect();
    let scene = Picture::of(side, &scene).map(|_, _, tone| tone - MIDDLE_TONE).blurred(radius);
    // Stretched, so that it reaches up to 100 from the middle tone.
    let most = scene.tones.iter().map(|tone| tone.abs()).max().unwrap();
    let scene = scene.map(|_, _, tone| MIDDLE_TONE + tone * (100 << 10) / most);
    let scene = scene.grained(2).still();
    Picture::of(side, &scene)
}

/// The usual measure: the variance of the Laplacian from pixel to pixel over the whole box.
fn usual(side: usize, still: &[u8]) -> f64 {
    let mut spread = Spread::default();
    for at in (side..side * (side - 1)).filter(|at| (1..side - 1).contains(&(at % side))) {
        let pixel = |at: usize| f64::from(still[at]);
        let around = pixel(at - 1) + pixel(at + 1) + pixel(at - side) + pixel(at + side);
        spread.add(around - 4.0 * pixel(at));
    }
    spread.variance()
}

/// How many times as sharp `after` is as `before`: by this measure, and by the usual one.
fn gains(before: &Picture, after: &Picture) -> (f64, f64) {
    let (side, before, after) = (before.side, before.still(), after.still());
    let pixels = u32::try_from(side).unwrap();
    (square(pixels, &after) / square(pixels, &before), usual(side, &after) / usual(side, &before))
}

#[test]
fn a_face_that_was_sharpened_is_sharper() {
    for (side, radius) in [(64, 1), (64, 2), (100, 3), (150, 4), (256, 3), (256, 8)] {
        let face = soft_face(side, radius);
        let sharp = face.sharpened(radius, 70);
        for (after, what) in [
            (sharp.clone(), "sharper"),
            (sharp.in_an_oval_on(&face), "sharper in an oval"),
            (sharp.with_contrast(50), "sharper with half the contrast"),
            (sharp.lit_from_the_right(), "sharper with other light"),
        ] {
            let (gain, usual) = gains(&face, &after);
            assert!(gain >= MARK, "{side} wide, soft by {radius}, {what}: {gain}");
            // A grade that takes away contrast hides from the usual measure that it sharpened.
            let hidden = what == "sharper with half the contrast";
            assert_eq!(usual < 1.0, hidden, "the usual measure, {what}: {usual}");
        }
    }
}

#[test]
fn a_face_that_was_changed_in_another_way_is_not() {
    for (side, radius) in [(150, 5), (256, 5), (256, 8)] {
        let face = soft_face(side, radius);
        let (contrast, lit) = (face.with_contrast(130), face.lit_from_the_right());
        for (before, after, most, fooled, what) in [
            (&face, &contrast, 1.01, true, "more contrast"),
            (&face, &contrast.in_an_oval_on(&face), 1.03, true, "more contrast in an oval"),
            (&face, &face.with_contrast(70), 1.01, false, "less contrast"),
            (&face, &face.map(|_, _, tone| tone + (20 << 10)), 1.0, false, "brighter"),
            (&face, &lit, 1.08, false, "light from the right"),
            (&lit, &face, 1.08, false, "that light taken away"),
            (&face, &face.grained(3), 1.03, true, "more grain"),
            (&face, &face.grained(6), 1.03, true, "much more grain"),
            // What a filter over one pixel sharpens is the grain. The face gets a little of it.
            (&face, &face.sharpened(1, 100), 1.13, true, "sharper grain"),
            (&face, &face, 1.0, false, "nothing"),
        ] {
            let (gain, usual) = gains(before, after);
            let what = format!("{side} wide, soft by {radius}, {what}");
            assert!((0.92..=most).contains(&gain), "{what}: {gain}");
            assert_eq!(usual >= MARK, fooled, "the usual measure, {what}: {usual}");
        }
    }
}

#[test]
fn grain_that_is_soft_itself_counts_as_detail() {
    // FIXME(#8): the correction takes off only what differs from cell to cell. Grain that is alike
    // in neighbouring pixels, as after compression, looks like detail on a very soft face.
    let face = soft_face(256, 8);
    let grain = Picture::of(256, &still(256, 256, |_, _| 128)).grained(12).blurred(1);
    let grained = face.map(|x, y, tone| {
        let at = usize::try_from(y * 256 + x).unwrap();
        tone + 2 * (grain.tones[at] - MIDDLE_TONE)
    });
    let (times, _) = gains(&face, &grained);
    assert!(times >= MARK, "{times}");
}

#[test]
fn what_cannot_be_measured_is_an_error() {
    let refused = |luma: &[u8], width, height, face| sharpness(luma, width, height, face).err();
    let (all, noisy) =
        (rect(0, 0, 64, 64), still(64, 64, |x, y| if x * y % 5 < 2 { 9 } else { 80 }));
    for (width, height) in [(64, 63), (63, 64), (0, 64), (u32::MAX, u32::MAX)] {
        let what = format!("{width} by {height}");
        assert_eq!(refused(&noisy, width, height, all), Some(SharpnessError::BadStill), "{what}");
    }
    assert_eq!(refused(&[], 0, 0, all), Some(SharpnessError::BadStill), "no pixels at all");

    let far = rect(i32::MIN, i32::MIN, u32::MAX, u32::MAX);
    for (face, error) in [
        (rect(64, 0, 64, 64), Some(SharpnessError::Outside)),
        (rect(0, -64, 64, 64), Some(SharpnessError::Outside)),
        (rect(9, 9, 0, 64), Some(SharpnessError::TooSmall)),
        (rect(0, 0, 31, 64), Some(SharpnessError::TooSmall)),
        (rect(0, 0, 64, 31), Some(SharpnessError::TooSmall)),
        (rect(0, 0, 32, 64), None),
        (rect(0, 0, 64, 32), None),
        (rect(32, 0, 64, 64), None),
        (rect(33, 0, 64, 64), Some(SharpnessError::CutOff)),
        (rect(0, -33, 64, 64), None),
        (rect(0, -34, 64, 64), Some(SharpnessError::CutOff)),
        (rect(0, 0, 64, u32::MAX), Some(SharpnessError::CutOff)),
        (far, Some(SharpnessError::CutOff)),
    ] {
        assert_eq!(refused(&noisy, 64, 64, face), error, "{face:?}");
    }
}

#[test]
fn a_still_without_detail_is_an_error() {
    type Pixel<'a> = &'a dyn Fn(u32, u32) -> u32;
    let of = |side, pixel: Pixel<'_>| {
        let still = still(side, side, |x, y| u8::try_from(pixel(x, y)).unwrap());
        sharpness(&still, side, side, rect(0, 0, side, side))
    };
    let nothing = Err(SharpnessError::NoDetail);
    for side in [32, 37, 48, 64, 90, 111, 128, 150, 256] {
        let far = |x: u32, y: u32| (2 * x).abs_diff(side).pow(2) + (2 * y).abs_diff(side).pow(2);
        let still: [(&str, Pixel<'_>); 6] = [
            ("a black frame", &|_, _| 7),
            ("evenly brighter to the right", &|x, _| x * 200 / side),
            ("evenly brighter to a corner", &|x, y| 40 + (x + y) * 50 / side),
            ("evenly darker, but slowly", &|x, y| 90 - (2 * x + y) * 5 / side),
            ("a wall with darker corners", &|x, y| 180 - far(x, y) * 30 / side.pow(2)),
            ("a dot that is one tone brighter", &|x, y| 90 + u32::from((x, y) == (side / 2, 21))),
        ];
        for (what, pixel) in still {
            assert_eq!(of(side, pixel), nothing, "{what}, {side} wide");
        }
    }
    // The small cells of these are two pixels wide.
    let board = |x: u32, y: u32| if (x / 2 + y / 2).is_multiple_of(2) { 90 } else { 160 };
    assert_eq!(of(64, &board), nothing, "what changes with every cell is grain");
    for at in 20..44 {
        let dot = |x: u32, y: u32| if (x, y) == (at, 31) { 90 } else { 16 };
        assert_eq!(of(64, &dot), nothing, "a single dot at {at} is grain");
    }
}

proptest! {
    #[test]
    fn any_still_and_any_box_give_a_number_or_an_error(
        luma in proptest::collection::vec(any::<u8>(), 48 * 40),
        (x, y) in prop_oneof![3 => (-30..30_i32, -30..30_i32), 1 => any::<(i32, i32)>()],
        (w, h) in prop_oneof![3 => (30..90_u32, 30..90_u32), 1 => any::<(u32, u32)>()],
    ) {
        if let Ok(number) = sharpness(&luma, 48, 40, rect(x, y, w, h)) {
            prop_assert!(number.is_finite() && number > 0.0, "{number}");
        }
    }
}
