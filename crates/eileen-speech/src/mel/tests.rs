//! The features against `transformers`' Whisper extractor, run with Smart Turn's arguments by
//! `tools/mel_reference.py` on the same synthetic clips.

use super::{FRAMES, LogMel, MELS, MelBank, hann};

const REFERENCE: &str = include_str!("../../tests/fixtures/smart-turn-mel.txt");

/// The largest difference allowed from the reference, BUILD.md's 1.1e-5 rounded down. The
/// reference keeps 8 significant digits of the extractor's f32 output, and the statistics
/// compared here come within 1e-6 of it.
const TOLERANCE: f64 = 1e-5;

/// The clip `tools/mel_reference.py` makes: a 400 Hz triangle, a 667 Hz square in odd half
/// seconds and noise, under a gain that changes every half second and is 0 in two of eight.
pub(crate) fn clip(length: usize, seed: u32) -> Vec<i16> {
    const GAINS: [i32; 8] = [0, 1, 3, 2, 4, 1, 0, 2];
    let mut state = seed;
    (0..length)
        .map(|n| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = i32::try_from((state >> 16) % 1001).unwrap() - 500;
            let phase = i32::try_from(n % 40).unwrap();
            let triangle = if phase < 20 { -4000 + phase * 400 } else { 4000 - (phase - 20) * 400 };
            let half = n / 8000;
            let square = match (half % 2, (n / 12) % 2) {
                (1, 0) => 1000,
                (1, _) => -1000,
                _ => 0,
            };
            // Python's floor division, which rounds toward negative infinity.
            let sample = (GAINS[half % 8] * (triangle + square + noise)).div_euclid(4);
            i16::try_from(sample).unwrap()
        })
        .collect()
}

/// One clip's reference: its rows' means, its frames' means and every `stride`th value.
struct Reference {
    rows: Vec<f64>,
    frames: Vec<f64>,
    every: Vec<f64>,
}

const STRIDE: usize = 97;

fn reference(length: usize, seed: u32) -> Reference {
    let header = format!("clip {length} {seed}");
    let mut lines = REFERENCE.lines().skip_while(|line| *line != header).skip(1);
    let mut numbers = |name: &str| -> Vec<f64> {
        let line = lines.next().unwrap();
        let values = line.strip_prefix(name).unwrap();
        values.split_whitespace().map(|value| value.parse().unwrap()).collect()
    };
    Reference { rows: numbers("rows "), frames: numbers("frames "), every: numbers("every ") }
}

/// The largest difference between two lists of the same length, NaN if any of them is.
pub(crate) fn largest_difference(ours: &[f64], theirs: &[f64]) -> f64 {
    assert_eq!(ours.len(), theirs.len());
    ours.iter().zip(theirs).map(|(a, b)| (a - b).abs()).max_by(f64::total_cmp).unwrap()
}

#[test]
fn a_value_that_is_not_a_number_is_the_largest_difference() {
    assert!(largest_difference(&[0.0, f64::NAN, 1.0], &[0.0; 3]).is_nan());
}

fn check_against_reference(length: usize, seed: u32) {
    let features = LogMel::new().features(&clip(length, seed)).unwrap();
    assert_eq!(features.len(), MELS * FRAMES);
    let values: Vec<f64> = features.iter().map(|&value| f64::from(value)).collect();
    let rows: Vec<f64> = values.chunks(FRAMES).map(|row| row.iter().sum::<f64>() / 800.0).collect();
    let frames: Vec<f64> = (0..FRAMES)
        .map(|frame| values.iter().skip(frame).step_by(FRAMES).sum::<f64>() / 80.0)
        .collect();
    let every: Vec<f64> = values.iter().step_by(STRIDE).copied().collect();
    let wanted = reference(length, seed);
    for (name, ours, theirs) in [
        ("rows", &rows, &wanted.rows),
        ("frames", &frames, &wanted.frames),
        ("every", &every, &wanted.every),
    ] {
        let difference = largest_difference(ours, theirs);
        assert!(difference <= TOLERANCE, "{name}: off by {difference:e}");
    }
}

#[test]
fn a_short_turn_matches_the_extractor_with_zeros_before_it() {
    check_against_reference(51_200, 7);
}

#[test]
fn a_turn_over_8_s_matches_the_extractor_on_its_last_8_s() {
    check_against_reference(150_000, 11);
}

#[test]
fn only_the_newest_8_s_count() {
    let long = clip(150_000, 11);
    let newest = &long[long.len() - 128_000..];
    let mel = LogMel::new();
    assert_eq!(mel.features(&long).unwrap(), mel.features(newest).unwrap());
}

#[test]
fn silence_and_no_audio_give_the_floor_everywhere() {
    let mel = LogMel::new();
    for audio in [Vec::new(), vec![0; 16_000]] {
        let features = mel.features(&audio).unwrap();
        assert_eq!(features.len(), MELS * FRAMES);
        // log10 of the 1e-10 floor is -10, and (-10 + 4) / 4 is exactly -1.5.
        let floor = (-1.5_f32).to_bits();
        assert!(features.iter().all(|value| value.to_bits() == floor), "{:?}", &features[..4]);
    }
}

/// Every one of a bank's `mels` filters covers at least one of its `bins`, and none runs past them.
pub(crate) fn check_filters(bank: &MelBank, mels: usize, bins: usize) {
    assert_eq!(bank.filters.len(), mels);
    for filter in &*bank.filters {
        assert!(!filter.weights.is_empty());
        assert!(filter.first + filter.weights.len() <= bins);
    }
}

#[test]
fn every_filter_covers_at_least_one_bin_and_none_runs_past_the_spectrum() {
    check_filters(&LogMel::new().bank, MELS, 201);
}

#[test]
fn what_the_fft_left_in_its_buffer_does_not_reach_the_next_frame() {
    let bank = MelBank::new(512, hann(400, 399), 128);
    let mut scratch = bank.scratch();
    scratch.input.fill(1.0);
    let energies = bank.energies(std::iter::repeat(0.0), &mut scratch).unwrap();
    assert!(energies.max_by(f64::total_cmp).unwrap() <= 0.0);
}
