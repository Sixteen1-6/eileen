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
//!
//! [`MelBank`] is the part of it the recognizer's log-mel (`nemo_mel`) starts from too.

use std::f64::consts::TAU;
use std::sync::Arc;
use std::{fmt, iter};

use realfft::num_complex::Complex;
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

/// One frame of 16 kHz samples to its mel energies: a window, the power spectrum, and triangular
/// filters on the Slaney mel scale from 0 to 8 kHz with Slaney's area normalisation.
pub(crate) struct MelBank {
    fft: Arc<dyn RealToComplex<f64>>,
    window: Box<[f64]>,
    filters: Box<[Filter]>,
}

impl fmt::Debug for MelBank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MelBank").field("filters", &self.filters.len()).finish_non_exhaustive()
    }
}

/// The buffers one frame goes through, kept from frame to frame.
#[derive(Debug)]
pub(crate) struct Scratch {
    input: Vec<f64>,
    spectrum: Vec<Complex<f64>>,
    fft: Vec<Complex<f64>>,
    power: Vec<f64>,
}

impl MelBank {
    /// A bank of `mels` filters over an FFT of `n_fft` samples.
    pub(crate) fn new(n_fft: u16, window: Box<[f64]>, mels: u8) -> Self {
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(usize::from(n_fft));
        Self { fft, window, filters: filters(n_fft, mels) }
    }

    pub(crate) fn scratch(&self) -> Scratch {
        let spectrum = self.fft.make_output_vec();
        Scratch {
            input: self.fft.make_input_vec(),
            power: vec![0.0; spectrum.len()],
            spectrum,
            fft: self.fft.make_scratch_vec(),
        }
    }

    /// The energy each filter finds in `frame`, lowest first. The window cuts the frame to its own
    /// length, and zeros fill the rest of the FFT.
    pub(crate) fn energies(
        &self,
        frame: impl Iterator<Item = f64>,
        scratch: &mut Scratch,
    ) -> Result<impl Iterator<Item = f64>, MelError> {
        let windowed = frame.zip(&*self.window).map(|(sample, weight)| sample * weight);
        for (slot, value) in scratch.input.iter_mut().zip(windowed.chain(iter::repeat(0.0))) {
            *slot = value;
        }
        self.fft.process_with_scratch(
            &mut scratch.input,
            &mut scratch.spectrum,
            &mut scratch.fft,
        )?;
        for (bin, value) in scratch.power.iter_mut().zip(&scratch.spectrum) {
            *bin = value.norm_sqr();
        }
        let power = &scratch.power;
        Ok(self.filters.iter().map(move |filter| {
            let bins = power.iter().skip(filter.first);
            filter.weights.iter().zip(bins).map(|(w, p)| w * p).sum()
        }))
    }
}

/// A Hann window of `length` samples that comes back to zero after `period`: the length itself
/// for a periodic window, one less for a symmetric one.
pub(crate) fn hann(length: u16, period: u16) -> Box<[f64]> {
    (0..length).map(|k| 0.5 - 0.5 * (TAU * f64::from(k) / f64::from(period)).cos()).collect()
}

/// The log-mel extractor: its FFT plan, window and filters, made once.
#[derive(Debug)]
pub(crate) struct LogMel {
    bank: MelBank,
}

impl LogMel {
    pub(crate) fn new() -> Self {
        Self { bank: MelBank::new(N_FFT, hann(N_FFT, N_FFT), 80) }
    }

    /// The features of `audio`, a turn's samples oldest first: [`MELS`] rows of [`FRAMES`].
    pub(crate) fn features(&self, audio: &[i16]) -> Result<Box<[f32]>, MelError> {
        let kept = audio.get(audio.len().saturating_sub(SAMPLES)..).unwrap_or_default();
        let mut signal = vec![0.0; SAMPLES.saturating_sub(kept.len())];
        signal.extend(kept.iter().map(|&sample| f64::from(sample) / 32_768.0));
        normalise(&mut signal);
        let padded = reflect(&signal);

        let mut scratch = self.bank.scratch();
        let mut columns: Vec<[f64; MELS]> = Vec::with_capacity(FRAMES);
        for frame in padded.windows(usize::from(N_FFT)).step_by(HOP).take(FRAMES) {
            let mut column = [0.0; MELS];
            let energies = self.bank.energies(frame.iter().copied(), &mut scratch)?;
            for (cell, energy) in column.iter_mut().zip(energies) {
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

/// The filters, each a triangle between its neighbours' centres, scaled to unit area.
fn filters(n_fft: u16, mels: u8) -> Box<[Filter]> {
    let bin_hz = 16_000.0 / f64::from(n_fft);
    let top = hz_to_mel(8_000.0);
    // Two edges more than filters, evenly spaced in mel as `numpy.linspace` spaces them, the last
    // exact.
    let last = u16::from(mels) + 1;
    let step = top / f64::from(last);
    let edges: Vec<f64> = (0..=last)
        .map(|i| if i == last { top } else { f64::from(i) * step })
        .map(mel_to_hz)
        .collect();
    edges
        .windows(3)
        .filter_map(|edge| {
            let &[left, centre, right] = edge else { return None };
            let area = 2.0 / (right - left);
            let dense: Vec<f64> = (0..=n_fft / 2)
                .map(|bin| {
                    let hz = f64::from(bin) * bin_hz;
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

#[expect(clippy::cast_possible_truncation, reason = "the models read f32; rounding is intended")]
pub(crate) const fn narrow(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
pub(crate) mod tests;
