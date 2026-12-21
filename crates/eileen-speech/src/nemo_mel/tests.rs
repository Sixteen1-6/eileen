//! The frames against `NeMo`'s arithmetic, which `tools/nemo_mel_reference.py` runs on the same
//! synthetic clips, and the ways a stream can be cut.

use eileen_contracts::speech::AUDIO_FRAME_SAMPLES;

use super::{Frame, MELS, MelState, NemoMel, SPAN};
use crate::mel::tests::{check_filters, clip, largest_difference};
use crate::mel::{MelBank, hann};

const REFERENCE: &str = include_str!("../../tests/fixtures/nemo-mel.txt");

/// The largest difference allowed from the reference. The frames come within 4e-6 of it, since
/// the reference rounds its window and filters to `f32` as `NeMo` does. `NeMo`'s `f32` FFT, which the
/// reference leaves out, moves a value by up to about 2e-4.
const TOLERANCE: f64 = 1e-5;

/// The silence `mel::tests::clip` starts with, left out here so that a clip begins on sound.
const SILENCE: usize = 8000;

fn sounding(length: usize, seed: u32) -> Vec<i16> {
    clip(SILENCE + length, seed).split_off(SILENCE)
}

/// At most 9 steps of 16 bits either way, about -71 dBFS.
fn quiet() -> Vec<i16> {
    sounding(32_000, 11).into_iter().map(|sample| sample.div_euclid(512)).collect()
}

/// Cut off at both ends of the 16-bit range.
fn full_scale() -> Vec<i16> {
    sounding(32_000, 13).into_iter().map(|sample| sample.saturating_mul(8)).collect()
}

/// The frames of `audio` fed `step` samples at a time.
fn fed(audio: &[i16], step: usize) -> Vec<Frame> {
    let (mut mel, mut state, mut frames) = (NemoMel::new(), MelState::new(), Vec::new());
    for part in audio.chunks(step) {
        mel.feed(&mut state, part, &mut frames).unwrap();
        assert!(state.tail.len() < SPAN, "kept {} samples", state.tail.len());
    }
    frames
}

/// The frames' exact bits, for comparisons without a tolerance.
fn bits(frames: &[Frame]) -> Vec<u32> {
    frames.iter().flatten().map(|value| value.to_bits()).collect()
}

/// The numbers after `name` on the reference's next line.
fn numbers(line: Option<&str>, name: &str) -> Vec<f64> {
    let values = line.unwrap().strip_prefix(name).unwrap();
    values.split_whitespace().map(|value| value.parse().unwrap()).collect()
}

fn check_against_reference(header: &str, audio: &[i16]) {
    let frames = fed(audio, AUDIO_FRAME_SAMPLES);
    let values: Vec<f64> = frames.iter().flatten().map(|&value| f64::from(value)).collect();
    let mean = |values: Vec<f64>| {
        let count = u32::try_from(values.len()).unwrap();
        values.iter().sum::<f64>() / f64::from(count)
    };
    let rows: Vec<f64> = (0..MELS)
        .map(|row| mean(values.iter().skip(row).step_by(MELS).copied().collect()))
        .collect();
    let means: Vec<f64> = values.chunks(MELS).map(|frame| mean(frame.to_vec())).collect();
    let every: Vec<f64> = values.iter().step_by(97).copied().collect();

    let mut lines = REFERENCE.lines().skip_while(|line| *line != header).skip(1);
    for (name, ours) in [("rows ", rows), ("frames ", means), ("every ", every)] {
        let difference = largest_difference(&ours, &numbers(lines.next(), name));
        assert!(difference <= TOLERANCE, "{name}: off by {difference:e}");
    }
}

#[test]
fn a_clip_matches_nemo() {
    check_against_reference("clip speaking 64000 7", &sounding(64_000, 7));
}

#[test]
fn a_very_quiet_clip_matches_nemo() {
    let audio = quiet();
    assert!(audio.iter().all(|sample| sample.abs() <= 9));
    check_against_reference("clip quiet 32000 11", &audio);
}

#[test]
fn a_clip_at_full_scale_matches_nemo() {
    let audio = full_scale();
    assert!(audio.contains(&i16::MAX) && audio.contains(&i16::MIN));
    check_against_reference("clip full 32000 13", &audio);
}

#[test]
fn digital_silence_gives_the_guard_everywhere() {
    let silence = vec![0; 16_000];
    let frames = fed(&silence, AUDIO_FRAME_SAMPLES);
    assert_eq!(frames.len(), 99);
    // ln(2^-24).
    let guard = (-16.635_532_f32).to_bits();
    assert!(bits(&frames).iter().all(|&value| value == guard), "{:?}", &frames[0][..4]);
}

#[test]
fn a_stream_cut_anywhere_gives_the_frames_of_one_feed() {
    let audio = sounding(20_000, 7);
    let whole = bits(&fed(&audio, audio.len()));
    assert_eq!(whole.len(), 124 * MELS);
    for step in [1, 159, 160, 161, 401, AUDIO_FRAME_SAMPLES, 4_000] {
        assert!(bits(&fed(&audio, step)) == whole, "fed {step} samples at a time");
    }
}

#[test]
fn a_frame_comes_with_the_last_sample_of_its_window() {
    let audio = sounding(1_000, 7);
    for (samples, frames) in [(199, 0), (200, 1), (359, 1), (360, 2), (512, 2), (520, 3)] {
        assert_eq!(fed(&audio[..samples], samples).len(), frames, "after {samples} samples");
    }
}

#[test]
fn a_copy_goes_on_by_itself() {
    let audio = sounding(20_000, 7);
    let (before, after) = audio.split_at(9 * AUDIO_FRAME_SAMPLES);
    let (mut mel, mut state, mut frames) = (NemoMel::new(), MelState::new(), Vec::new());
    mel.feed(&mut state, before, &mut frames).unwrap();

    // The copy ends in silence, as the recognizer ends one, and the stream goes on unharmed.
    let (mut copy, mut copied) = (state.clone(), frames.clone());
    let silence = [0; 4_000];
    mel.feed(&mut copy, &silence, &mut copied).unwrap();
    mel.feed(&mut state, after, &mut frames).unwrap();

    assert_eq!(bits(&frames), bits(&fed(&audio, audio.len())));
    let ended = [before, &silence].concat();
    assert_eq!(bits(&copied), bits(&fed(&ended, ended.len())));
}

#[test]
fn a_failed_feed_loses_its_own_frames_and_nothing_else() {
    let audio = sounding(4 * AUDIO_FRAME_SAMPLES, 7);
    let (mut mel, mut state, mut frames) = (NemoMel::new(), MelState::new(), Vec::new());
    for (window, part) in audio.chunks(AUDIO_FRAME_SAMPLES).enumerate() {
        // The second window finds the buffers of another bank, which the FFT refuses.
        let failing = window == 1;
        let other = MelBank::new(400, hann(400, 400), 80);
        mel.scratch = if failing { other.scratch() } else { mel.bank.scratch() };
        assert_eq!(mel.feed(&mut state, part, &mut frames).is_err(), failing);
    }
    // The first window completes 2 frames, the first two 6.
    let whole = fed(&audio, audio.len());
    assert_eq!(bits(&frames), bits(&[&whole[..2], &whole[6..]].concat()));
}

#[test]
fn every_filter_covers_at_least_one_bin_and_none_runs_past_the_spectrum() {
    check_filters(&NemoMel::new().bank, MELS, 257);
}
