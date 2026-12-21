//! Smart Turn's input (BUILD.md section 2.8's end-of-turn row): Whisper's log-mel of a turn's
//! last 8 s, made the way the model's own preparation makes it (pipecat-ai/smart-turn's
//! `inference.py`, which runs `transformers`' `WhisperFeatureExtractor` with `chunk_length` 8).
//!
//! The audio is the newest 128,000 samples, after zeros when the turn is shorter. It is scaled
//! to zero mean and unit variance over all of them, zeros included, then cut into 25 ms frames
//! every 10 ms with a periodic Hann window, its edges padded by reflection. Each frame's power
//! spectrum goes through 80 triangular filters on the Slaney mel scale from 0 to 8 kHz, with
//! Slaney's area normalisation. Each mel value is floored at 1e-10, and its log10 is raised to 8
//! below the largest of the clip and mapped to (x + 4) / 4. The last of the 801 frames is
//! dropped, as the extractor drops it, leaving [`MELS`] rows of [`FRAMES`] in row-major order.
//!
//! `tests` checks the features against the extractor within 1e-5 on two synthetic clips, a
//! short one and one over 8 s; `tools/mel_reference.py` writes that reference.

use std::f64::consts::TAU;
use std::fmt;
use std::sync::Arc;

use realfft::{FftError, RealFftPlanner, RealToComplex};

/// The model's mel rows.
pub(crate) const MELS: usize = 80;

/// The frames in each row: 8 s every 10 ms.
pub(crate) const FRAMES: usize = 800;

/// 8 s at 16 kHz.
const SAMPLES: usize = 128_000;
/// [`SAMPLES`] for the arithmetic.
const SAMPLES_F: f64 = 128_000.0;

/// 25 ms at 16 kHz, the FFT's length.
const N_FFT: u16 = 400;

/// 10 ms at 16 kHz.
const HOP: usize = 160;

/// The bins of the one-sided spectrum, 40 Hz apart.
const BINS: u16 = N_FFT / 2 + 1;

/// The bins' spacing in Hz.
const BIN_HZ: f64 = 40.0;

/// The reflected samples before and after the clip, so the first frame centres on its first
/// sample.
const EDGE: usize = 200;

/// The extractor's floor under each mel value, and its range below the largest, in log10.
const MEL_FLOOR: f64 = 1e-10;
const RANGE: f64 = 8.0;

/// The extractor's guard in the variance scaling, so silence stays silence.
const VARIANCE_GUARD: f64 = 1e-7;

/// Why features could not be made.
#[derive(Debug, thiserror::Error)]
pub(crate) enum MelError {
    /// The FFT refused its buffers, which a mismatch of lengths alone can cause.
    #[error("the FFT refused its buffers: {0}")]
    Fft(#[from] FftError),
}

/// One mel filter's weights over the bins it covers.
#[derive(Debug)]
struct Filter {
    first: usize,
    weights: Box<[f64]>,
}

/// The log-mel extractor: its FFT plan, window and filters, made once.
pub(crate) struct LogMel {
    fft: Arc<dyn RealToComplex<f64>>,
    window: Box<[f64]>,
    filters: Box<[Filter]>,
}

impl fmt::Debug for LogMel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogMel").field("filters", &self.filters.len()).finish_non_exhaustive()
    }
}

impl LogMel {
    pub(crate) fn new() -> Self {
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(usize::from(N_FFT));
        let length = f64::from(N_FFT);
        let window = (0..N_FFT).map(|k| 0.5 - 0.5 * (TAU * f64::from(k) / length).cos()).collect();
        Self { fft, window, filters: filters() }
    }

    /// The features of `audio`, a turn's samples oldest first: [`MELS`] rows of [`FRAMES`].
    pub(crate) fn features(&self, audio: &[i16]) -> Result<Box<[f32]>, MelError> {
        let kept = audio.get(audio.len().saturating_sub(SAMPLES)..).unwrap_or_default();
        let mut signal = vec![0.0; SAMPLES.saturating_sub(kept.len())];
        signal.extend(kept.iter().map(|&sample| f64::from(sample) / 32_768.0));
        normalise(&mut signal);
        let padded = reflect(&signal);

        let mut input = self.fft.make_input_vec();
        let mut spectrum = self.fft.make_output_vec();
        let mut scratch = self.fft.make_scratch_vec();
        let mut power = vec![0.0; usize::from(BINS)];
        let mut columns: Vec<[f64; MELS]> = Vec::with_capacity(FRAMES);
        for frame in padded.windows(usize::from(N_FFT)).step_by(HOP).take(FRAMES) {
            for ((slot, &sample), &weight) in input.iter_mut().zip(frame).zip(&*self.window) {
                *slot = sample * weight;
            }
            self.fft.process_with_scratch(&mut input, &mut spectrum, &mut scratch)?;
            for (bin, value) in power.iter_mut().zip(&spectrum) {
                *bin = value.norm_sqr();
            }
            let mut column = [0.0; MELS];
            for (cell, filter) in column.iter_mut().zip(&*self.filters) {
                let bins = power.iter().skip(filter.first);
                let energy: f64 = filter.weights.iter().zip(bins).map(|(w, p)| w * p).sum();
                *cell = energy.max(MEL_FLOOR).log10();
            }
            columns.push(column);
        }

        let largest = columns.iter().flatten().copied().fold(f64::NEG_INFINITY, f64::max);
        let floor = largest - RANGE;
        let rows = (0..MELS)
            .flat_map(|row| columns.iter().filter_map(move |column| column.get(row).copied()));
        Ok(rows.map(|value| narrow((value.max(floor) + 4.0) / 4.0)).collect())
    }
}

/// Scales the clip to zero mean and unit variance, as the extractor's `do_normalize` does.
fn normalise(signal: &mut [f64]) {
    let mean = signal.iter().sum::<f64>() / SAMPLES_F;
    let variance = signal.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / SAMPLES_F;
    let scale = (variance + VARIANCE_GUARD).sqrt();
    for x in signal {
        *x = (*x - mean) / scale;
    }
}

/// The clip with [`EDGE`] samples reflected before and after it, its end samples not repeated.
fn reflect(signal: &[f64]) -> Vec<f64> {
    let before = signal.iter().skip(1).take(EDGE).rev();
    let after = signal.iter().rev().skip(1).take(EDGE);
    before.chain(signal).chain(after).copied().collect()
}

/// The 80 filters, each a triangle between its neighbours' centres, scaled to unit area.
fn filters() -> Box<[Filter]> {
    let top = hz_to_mel(8_000.0);
    // The 82 edges, evenly spaced in mel as `numpy.linspace` spaces them, the last exact.
    let step = top / 81.0;
    let edges: Vec<f64> = (0..82_u8)
        .map(|i| if i == 81 { top } else { f64::from(i) * step })
        .map(mel_to_hz)
        .collect();
    edges
        .windows(3)
        .filter_map(|edge| {
            let &[left, centre, right] = edge else { return None };
            let area = 2.0 / (right - left);
            let dense: Vec<f64> = (0..BINS)
                .map(|bin| {
                    let hz = f64::from(bin) * BIN_HZ;
                    let rising = (hz - left) / (centre - left);
                    let falling = (right - hz) / (right - centre);
                    0.0_f64.max(rising.min(falling)) * area
                })
                .collect();
            let first = dense.iter().position(|&weight| weight > 0.0).unwrap_or(dense.len());
            let mut weights: Vec<f64> = dense.into_iter().skip(first).collect();
            while weights.last() == Some(&0.0) {
                weights.pop();
            }
            Some(Filter { first, weights: weights.into_boxed_slice() })
        })
        .collect()
}

/// Slaney's mel scale: linear to 1 kHz (15 mel), logarithmic above.
fn hz_to_mel(hz: f64) -> f64 {
    if hz >= 1_000.0 {
        15.0 + (hz / 1_000.0).ln() * (27.0 / 6.4_f64.ln())
    } else {
        3.0 * hz / 200.0
    }
}

fn mel_to_hz(mel: f64) -> f64 {
    if mel >= 15.0 {
        1_000.0 * ((6.4_f64.ln() / 27.0) * (mel - 15.0)).exp()
    } else {
        200.0 * mel / 3.0
    }
}

#[expect(clippy::cast_possible_truncation, reason = "the model reads f32; rounding is intended")]
const fn narrow(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
pub(crate) mod tests;
