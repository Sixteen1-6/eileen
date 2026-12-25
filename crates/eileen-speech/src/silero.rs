//! Silero VAD v6.2 as the listening part's voice activity (BUILD.md section 2.8).
//!
//! The network scores 512 new samples behind the 64 before them and carries a memory from window
//! to window. [`Silero`] keeps both for one source and is tested without a model through
//! [`Network`]; `session` runs the real one. A pipe frame is exactly one window, so nothing is
//! gathered or cut here, and each score belongs to one frame.
//!
//! The memory is managed for a short "no" or "stop" (measured in docs/wp/WP4-voice.md):
//!
//! - An empty memory scores the first windows of a word too low. The core's replay can begin in
//!   the middle of speech, so a source starts, and starts again after a break in capture, from
//!   the memory [`WARM_UP`] windows of silence leave.
//! - Long sounds that are not speech, music most of all, leave a memory that misses the words
//!   after them. So the memory is cleared once it is [`CLEAR_AFTER`] windows old, but only after
//!   [`QUIET_RUN`] clearly quiet windows in a row, never inside a word. It is cleared to empty
//!   and not to the warmed-up memory, which takes music for speech more often.

use std::time::Duration;

use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, LanguageSupport};

use crate::listen::VoiceActivity;

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
mod session;

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) use session::OnnxSilero;

/// The samples before a window that the network also reads, at 16 kHz.
const CONTEXT: usize = 64;

/// The samples of one run.
const INPUT: usize = CONTEXT + AUDIO_FRAME_SAMPLES;

/// The network's memory: two layers of 128 values.
const MEMORY: usize = 2 * 128;

/// The windows of silence a source starts from.
const WARM_UP: usize = 2;

/// The age at which the memory is cleared at the next quiet moment: 5 s.
const CLEAR_AFTER: u32 = 156;

/// The score under which a window is clearly quiet, far under the 0.35 that ends speech.
const QUIET: f32 = 0.1;

/// Quiet windows in a row that make a quiet moment, 160 ms: longer than the dips inside a word.
const QUIET_RUN: u32 = 5;

/// The good windows in a row, 5 s of them, after which a failure is logged again.
const SETTLED: u32 = 156;

/// Full scale of a 16-bit sample.
const FULL_SCALE: f32 = 32_768.0;

/// Why a window could not be scored.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NetworkError {
    #[error("the voice activity model failed: {0}")]
    Failed(String),
    #[error("the voice activity model gave a score outside 0 to 1, or a broken memory")]
    NotAScore,
}

/// The network itself.
pub(crate) trait Network {
    /// Scores the last [`AUDIO_FRAME_SAMPLES`] of `input`, 0 to 1, and leaves the memory for the
    /// next window in `memory`. After an error `memory` may hold anything.
    fn run(
        &mut self,
        input: &[f32; INPUT],
        memory: &mut [f32; MEMORY],
    ) -> Result<f32, NetworkError>;
}

/// One source's voice activity.
#[derive(Debug, Clone)]
pub(crate) struct Silero<N> {
    network: N,
    languages: LanguageSupport,
    /// The context and the window, as the last run read them.
    input: [f32; INPUT],
    memory: [f32; MEMORY],
    /// The memory a source starts from.
    warm: [f32; MEMORY],
    /// Windows scored since the memory was last cleared.
    age: u32,
    /// Clearly quiet windows in a row.
    quiet: u32,
    /// The latest windows that could not be scored, in a row.
    failures: u32,
    /// The good windows left before a failure is logged again: a model that fails now and then
    /// would otherwise write many lines a second.
    unsettled: u32,
}

impl<N: Network> Silero<N> {
    /// Voice activity on `network`, which reports `languages`.
    ///
    /// # Errors
    ///
    /// When the network cannot score silence, so a model that does not run is known at the start.
    pub(crate) fn new(network: N, languages: LanguageSupport) -> Result<Self, NetworkError> {
        let mut silero = Self {
            network,
            languages,
            input: [0.0; INPUT],
            memory: [0.0; MEMORY],
            warm: [0.0; MEMORY],
            age: 0,
            quiet: 0,
            failures: 0,
            unsettled: 0,
        };
        for _ in 0..WARM_UP {
            silero.score(&[0; AUDIO_FRAME_SAMPLES])?;
        }
        silero.warm = silero.memory;
        Ok(silero)
    }

    /// Voice activity for another source on the same network. The one [`Self::new`] made has
    /// already shown that the model runs, so this cannot fail.
    pub(crate) fn another(&self) -> Self
    where
        N: Clone,
    {
        let mut other = self.clone();
        other.failures = 0;
        other.unsettled = 0;
        other.reset();
        other
    }

    fn score(&mut self, window: &[i16; AUDIO_FRAME_SAMPLES]) -> Result<f32, NetworkError> {
        // The end of the last window becomes the context of this one.
        self.input.copy_within(AUDIO_FRAME_SAMPLES.., 0);
        for (input, &sample) in self.input.iter_mut().skip(CONTEXT).zip(window) {
            *input = f32::from(sample) / FULL_SCALE;
        }
        let score = self.network.run(&self.input, &mut self.memory)?;
        // One value in the memory that is not a number would make every later score one too.
        if (0.0..=1.0).contains(&score) && self.memory.iter().all(|value| value.is_finite()) {
            Ok(score)
        } else {
            Err(NetworkError::NotAScore)
        }
    }

    /// Puts silence before the next window and starts counting again; the caller sets the memory.
    const fn restart(&mut self) {
        self.input = [0.0; INPUT];
        self.age = 0;
        self.quiet = 0;
    }
}

impl<N: Network> VoiceActivity for Silero<N> {
    /// The window after one that cannot be scored starts afresh.
    fn speech_probability(&mut self, window: &[i16; AUDIO_FRAME_SAMPLES]) -> f32 {
        let score = match self.score(window) {
            Ok(score) => score,
            Err(error) => {
                if self.unsettled == 0 {
                    tracing::warn!(%error, "voice activity is not working");
                }
                self.unsettled = SETTLED;
                self.failures = self.failures.saturating_add(1);
                self.reset();
                return 0.0;
            }
        };
        self.failures = 0;
        self.unsettled = self.unsettled.saturating_sub(1);
        self.age = self.age.saturating_add(1);
        self.quiet = if score < QUIET { self.quiet.saturating_add(1) } else { 0 };
        if self.age >= CLEAR_AFTER && self.quiet >= QUIET_RUN {
            self.memory = [0.0; MEMORY];
            self.restart();
        }
        score
    }

    fn failures(&self) -> u32 {
        self.failures
    }

    fn reset(&mut self) {
        self.memory = self.warm;
        self.restart();
    }

    fn languages(&self) -> LanguageSupport {
        self.languages.clone()
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
pub(crate) mod tests;
