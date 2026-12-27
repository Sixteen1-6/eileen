//! The tone the session tests play and how they know it again: its level and its phase in each
//! window of a tenth of a second. The level alone would not show lost audio, since what is left
//! joins up; the phase does, as the tone has no whole number of cycles in a buffer. The test here
//! runs on made samples, with no server, in every lane. `eileen-audio-linux`'s session tests
//! include this file too.

/// The tone, 1010 Hz: 101 cycles in a window, so it falls in the middle of the window's Goertzel
/// bin, but 10.1 in a record buffer of 10 ms, so one to nine lost buffers each move its phase by a
/// tenth of a cycle or more. (Ten of them, a whole window, would not show.)
const TONE: f64 = 1010.0;
/// A window's frames at 48 kHz, in which the tone's phase takes this many steps of a cycle, and
/// the steps it takes each frame.
const STEPS: u16 = 4800;
const STEP: u16 = 101;
/// The tone's peak on the left and on the right, one twice the other, so that a swap would show.
pub(crate) const PEAKS: [f32; 2] = [0.25, 0.125];
/// Its peak in mono, which is the mean of the two channels.
pub(crate) const MONO_PEAK: f64 = 0.1875;

const WINDOWS_PER_SECOND: u32 = 10;
/// How far from the tone's peak a window's may be, as a part of it. A window with 1 ms of silence
/// in it is as far as that.
const NEAR: f64 = 0.01;
/// How far a window's phase may be from the one before, in cycles.
const IN_STEP: f64 = 0.01;

/// The tone at 48 kHz stereo, from its start.
#[derive(Default)]
pub(crate) struct Tone {
    phase: u16,
}

impl Tone {
    /// Fills `samples` with the tone's next frames.
    pub(crate) fn fill(&mut self, samples: &mut [f32]) {
        for pair in samples.as_chunks_mut::<2>().0 {
            let turn = f32::from(self.phase) / f32::from(STEPS);
            let wave = (std::f32::consts::TAU * turn).sin();
            *pair = PEAKS.map(|peak| peak * wave);
            self.phase = (self.phase + STEP) % STEPS;
        }
    }
}

/// The tone in one window of one channel, from its Goertzel bin.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Heard {
    peak: f64,
    /// Its phase, in cycles.
    phase: f64,
}

impl Heard {
    /// The frames of a window at `rate`.
    pub(crate) fn frames(rate: u32) -> usize {
        usize::try_from(rate / WINDOWS_PER_SECOND).unwrap()
    }

    /// What `samples`, a window of one channel at `rate`, holds of the tone.
    fn of<'s>(samples: impl Iterator<Item = &'s f32>, rate: u32) -> Self {
        let (sin, cos) = (std::f64::consts::TAU * TONE / f64::from(rate)).sin_cos();
        let (mut last, mut before, mut count) = (0.0, 0.0, 0.0);
        for sample in samples {
            (last, before) = (f64::from(*sample) + 2.0 * cos * last - before, last);
            count += 1.0;
        }
        let (real, imaginary) = (last - before * cos, before * sin);
        Self {
            peak: 2.0 * real.hypot(imaginary) / count,
            phase: imaginary.atan2(real) / std::f64::consts::TAU,
        }
    }

    /// The same for each of the `channels` interleaved in `window`.
    pub(crate) fn each(window: &[f32], channels: usize, rate: u32) -> Vec<Self> {
        let channel = |first| window.iter().skip(first).step_by(channels);
        (0..channels).map(|first| Self::of(channel(first), rate)).collect()
    }

    fn is_at(self, peak: f64) -> bool {
        (self.peak - peak).abs() < NEAR * peak
    }

    /// Whether no audio is missing between the window `before` and this one, nor inside them.
    fn follows(self, before: Self) -> bool {
        let turned = self.phase - before.phase;
        (turned - turned.round()).abs() < IN_STEP
    }
}

/// How many windows in a row, up to the last of `heard`, hold the tone at `peaks`, one for each
/// channel, each going on where the one before it ended.
pub(crate) fn steady(heard: &[Vec<Heard>], peaks: &[f64]) -> usize {
    let mut windows = heard.iter().rev().peekable();
    let mut steady = 0;
    while let Some(window) = windows.next() {
        assert_eq!(window.len(), peaks.len(), "a peak for each channel");
        if !window.iter().zip(peaks).all(|(is, peak)| is.is_at(*peak)) {
            break;
        }
        steady += 1;
        let goes_on =
            |before: &&Vec<Heard>| window.iter().zip(*before).all(|(is, b)| is.follows(*b));
        if !windows.peek().is_some_and(goes_on) {
            break;
        }
    }
    steady
}

/// Half a second of the tone is steady; with a gap in its third window, wherever the gap begins,
/// it is not: one to nine record buffers of 10 ms or `PipeWire` quanta of 256 frames lost, or one
/// quantum silent.
#[test]
fn a_gap_ends_a_steady_tone() {
    const RATE: u32 = 48_000;
    let peaks = PEAKS.map(f64::from);
    let steady_in = |samples: &[f32]| {
        let windows = samples.chunks_exact(Heard::frames(RATE) * 2).take(5);
        steady(&windows.map(|window| Heard::each(window, 2, RATE)).collect::<Vec<_>>(), &peaks)
    };
    let mut whole = vec![0.0; 2 * 48_000];
    Tone::default().fill(&mut whole);
    assert_eq!(steady_in(&whole), 5, "the whole tone");

    for start in (9_600..14_400).step_by(160) {
        for frames in (1..10).flat_map(|lost| [lost * 480, lost * 256]) {
            let mut cut = whole.clone();
            cut.drain(2 * start..2 * (start + frames));
            assert!(steady_in(&cut) < 5, "{frames} frames lost at {start}");
        }
        let mut silent = whole.clone();
        silent[2 * start..2 * (start + 256)].fill(0.0);
        assert!(steady_in(&silent) < 5, "256 frames silent at {start}");
    }
}
