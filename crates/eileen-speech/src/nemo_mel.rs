//! The recognizer's input (BUILD.md section 2.8's ASR row): the log-mel Nemotron streaming EN 0.6B
//! was trained on, made as the audio comes in.
//!
//! It is what `FilterbankFeatures` of NVIDIA's `NeMo` computes
//! ([features.py](https://github.com/NVIDIA-NeMo/NeMo/blob/8e1deee609bf5cbf59f993c51c7d15378ec9d5f9/nemo/collections/asr/parts/preprocessing/features.py))
//! with the settings the model carries, which sherpa-onnx's
//! [export script](https://github.com/k2-fsa/sherpa-onnx/blob/bf08db5e635a17e2b16fb44fddc115a0c7b87dff/scripts/nemo/nemotron-speech-streaming-en-0.6b/export_onnx.py)
//! quotes. For samples `x` from -1 to 1:
//!
//! - Pre-emphasis runs over the whole stream, `x[n] - 0.97 * x[n - 1]`, never anew in each frame.
//! - Frame `t` is the 400 samples (25 ms) around sample `160 * t`, so the first one starts 200
//!   samples before the audio. Those are zeros: a stream begins as if after silence.
//! - The window is the symmetric Hann window, not the periodic one of Smart Turn's `mel`.
//! - The power spectrum of a 512-sample FFT gives 128 mel energies, and each becomes
//!   `ln(energy + 2^-24)`, so digital silence is -16.6355 everywhere.
//! - Nothing is normalised (the model's `normalize` is `NA`) and no dither is added (`NeMo` adds
//!   it in training only), so a frame never depends on what comes after it.
//!
//! A frame comes out with the last sample of its window and is then final. Between two calls a
//! stream is only the samples its next frame still needs ([`MelState`]), so a copy is cheap and
//! goes on by itself: the recognizer ends a copy with silence to read the words so far.
//!
//! `tests` checks frames against `NeMo`'s arithmetic, which `tools/nemo_mel_reference.py` repeats.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the recognizer's engine reads it once it lands")
)]

use crate::mel::{MelBank, MelError, Scratch, hann, narrow};

/// The model's mel rows.
pub(crate) const MELS: usize = 128;

/// One frame, its lowest mel first.
pub(crate) type Frame = [f32; MELS];

const N_FFT: u16 = 512;

/// 25 ms at 16 kHz.
const WINDOW: u16 = 400;

/// 10 ms at 16 kHz.
const HOP: usize = 160;

/// What one frame reads: its window, and the sample before it for the pre-emphasis.
const SPAN: usize = 401;

/// The silence a stream begins after: the first frame's half window before the audio, and the
/// sample before that.
const LEAD: usize = 201;

const PREEMPHASIS: f64 = 0.97;

/// 2^-24, added to each energy before its logarithm.
const GUARD: f64 = 1.0 / 16_777_216.0;

/// Where one stream is: the newest samples, from the first the next frame needs. Between calls
/// they are fewer than [`SPAN`].
#[derive(Debug, Clone)]
pub(crate) struct MelState {
    tail: Vec<i16>,
}

impl MelState {
    /// A stream that has heard nothing yet.
    pub(crate) fn new() -> Self {
        Self { tail: vec![0; LEAD] }
    }
}

/// The log-mel extractor: its FFT plan, window, filters and buffers, made once for all streams.
#[derive(Debug)]
pub(crate) struct NemoMel {
    bank: MelBank,
    scratch: Scratch,
}

impl NemoMel {
    pub(crate) fn new() -> Self {
        let bank = MelBank::new(N_FFT, hann(WINDOW, WINDOW - 1), 128);
        Self { scratch: bank.scratch(), bank }
    }

    /// Takes the stream's next samples, any number of them, and adds each frame they complete to
    /// the end of `frames`.
    pub(crate) fn feed(
        &mut self,
        state: &mut MelState,
        audio: &[i16],
        frames: &mut Vec<Frame>,
    ) -> Result<(), MelError> {
        state.tail.extend_from_slice(audio);
        let spans = state.tail.windows(SPAN).step_by(HOP);
        let used = spans.len() * HOP;
        let done = spans.map(|span| self.frame(span)).try_for_each(|frame| {
            frames.push(frame?);
            Ok(())
        });
        // After a failure too, so that the stream keeps its place and its size.
        state.tail.drain(..used);
        done
    }

    /// The frame of one [`SPAN`] of samples.
    fn frame(&mut self, span: &[i16]) -> Result<Frame, MelError> {
        let samples = span.iter().zip(span.iter().skip(1)).map(|(&before, &sample)| {
            (f64::from(sample) - PREEMPHASIS * f64::from(before)) / 32_768.0
        });
        let mut frame = [0.0; MELS];
        for (cell, energy) in frame.iter_mut().zip(self.bank.energies(samples, &mut self.scratch)?)
        {
            *cell = narrow((energy + GUARD).ln());
        }
        Ok(frame)
    }
}

#[cfg(test)]
mod tests;
