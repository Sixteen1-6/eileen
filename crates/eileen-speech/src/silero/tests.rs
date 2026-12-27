//! The windows, the context and the memory against a network that writes down what it is given,
//! and (`owner_pc`) the real model against its reference.
#![expect(clippy::float_cmp, reason = "the values are copied or exact, never computed near")]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, LanguageSupport};

use eileen_trace::test_support::capture;

use super::{
    CLEAR_AFTER, CONTEXT, INPUT, MEMORY, Network, NetworkError, QUIET_RUN, SETTLED, Silero,
};
use crate::listen::VoiceActivity as _;

/// What each run was given: its input, and the first value of its memory.
type Runs = Rc<RefCell<Vec<([f32; INPUT], f32)>>>;

/// Counts its runs in every value of the memory, and answers as told, then with 0.
#[derive(Clone)]
struct Recorder {
    runs: Runs,
    /// `None` fails.
    answers: VecDeque<Option<f32>>,
    /// The run, from 1, that leaves a memory that is not a number.
    poison: Option<usize>,
}

impl Network for Recorder {
    fn run(
        &mut self,
        input: &[f32; INPUT],
        memory: &mut [f32; MEMORY],
    ) -> Result<f32, NetworkError> {
        assert!(memory.iter().all(|value| *value == memory[0]), "the memory comes back whole");
        self.runs.borrow_mut().push((*input, memory[0]));
        *memory = memory.map(|value| value + 1.0);
        if self.poison == Some(self.runs.borrow().len()) {
            memory[200] = f32::NAN;
        }
        self.answers
            .pop_front()
            .unwrap_or(Some(0.0))
            .ok_or_else(|| NetworkError::Failed("no memory".to_owned()))
    }
}

/// Voice activity over a [`Recorder`] that gives `answers` after the two warm-up runs, whose
/// records are taken off, and what it writes down.
fn silero(
    answers: impl IntoIterator<Item = Option<f32>>,
    poison: Option<usize>,
) -> (Silero<Recorder>, Runs) {
    let runs = Runs::default();
    let answers = [Some(0.0), Some(0.0)].into_iter().chain(answers).collect();
    let recorder = Recorder { runs: Rc::clone(&runs), answers, poison: poison.map(|run| run + 2) };
    (Silero::new(recorder, LanguageSupport::Any).unwrap(), runs)
}

/// The memory each run after the warm-up started from.
fn memories(runs: &Runs) -> Vec<f32> {
    runs.borrow().iter().skip(2).map(|(_, memory)| *memory).collect()
}

const SILENCE: [i16; AUDIO_FRAME_SAMPLES] = [0; AUDIO_FRAME_SAMPLES];

/// A window that counts up from `first`.
fn ramp(first: i16) -> [i16; AUDIO_FRAME_SAMPLES] {
    std::array::from_fn(|n| first + i16::try_from(n).unwrap())
}

#[test]
fn a_window_follows_the_last_64_samples_before_it() {
    let (mut vad, runs) = silero([Some(0.25), Some(0.75)], None);
    assert!((vad.speech_probability(&ramp(1000)) - 0.25).abs() < f32::EPSILON);
    assert!((vad.speech_probability(&ramp(-7000)) - 0.75).abs() < f32::EPSILON);
    vad.speech_probability(&[i16::MIN; AUDIO_FRAME_SAMPLES]);
    let runs = runs.borrow();
    // Silence, then the windows scaled by 32,768, each behind the last one's end.
    assert_eq!(runs[2].0[..CONTEXT], [0.0; CONTEXT]);
    assert_eq!(runs[2].0[CONTEXT], 1000.0 / 32_768.0);
    assert_eq!(runs[2].0[INPUT - 1], 1511.0 / 32_768.0);
    assert_eq!(runs[3].0[0], 1448.0 / 32_768.0);
    assert_eq!(runs[3].0[CONTEXT - 1], 1511.0 / 32_768.0);
    assert_eq!(runs[3].0[CONTEXT], -7000.0 / 32_768.0);
    assert_eq!(runs[4].0[CONTEXT..], [-1.0; AUDIO_FRAME_SAMPLES]);
}

#[test]
fn a_source_starts_warm_and_a_break_starts_it_warm_again() {
    let (mut vad, runs) = silero([], None);
    // The warm-up itself heard silence from an empty memory.
    assert_eq!(*runs.borrow(), [([0.0; INPUT], 0.0), ([0.0; INPUT], 1.0)]);
    vad.speech_probability(&ramp(1));
    vad.speech_probability(&ramp(1));
    vad.reset();
    vad.speech_probability(&ramp(1));
    assert_eq!(memories(&runs), [2.0, 3.0, 2.0]);
    assert_eq!(runs.borrow()[4].0[..CONTEXT], [0.0; CONTEXT], "nothing from before the break");
}

#[test]
fn an_old_memory_is_cleared_only_after_quiet() {
    // Speech up to and past the memory's age, with a dip a window too short to be a pause.
    let long = usize::try_from(CLEAR_AFTER).unwrap() + 20;
    let dip = usize::try_from(QUIET_RUN).unwrap() - 1;
    let mut scores = vec![0.9; long];
    scores.extend(vec![0.0; dip]);
    scores.push(0.1);
    scores.extend(vec![0.0; dip + 1]);
    let heard = scores.len();
    let (mut vad, runs) = silero(scores.into_iter().map(Some), None);
    for _ in 0..heard {
        vad.speech_probability(&ramp(1));
    }
    vad.speech_probability(&ramp(1));
    let memories = memories(&runs);
    assert!(memories[..heard].windows(2).all(|pair| pair[1] == pair[0] + 1.0), "{memories:?}");
    // Empty, not warm, and with no context.
    assert_eq!(memories[heard], 0.0);
    assert_eq!(runs.borrow()[2 + heard].0[..CONTEXT], [0.0; CONTEXT]);
}

#[test]
fn a_quiet_room_clears_the_memory_every_five_seconds() {
    let (mut vad, runs) = silero([], None);
    let age = usize::try_from(CLEAR_AFTER).unwrap();
    for _ in 0..=2 * age {
        vad.speech_probability(&SILENCE);
    }
    let cleared: Vec<usize> =
        memories(&runs).iter().enumerate().filter(|(_, m)| **m == 0.0).map(|(n, _)| n).collect();
    assert_eq!(cleared, [age, 2 * age]);
}

#[test]
fn a_window_that_fails_scores_nothing_and_the_next_starts_afresh() {
    // The run fails, then its score is no number, over 1 and under 0.
    for bad in [None, Some(f32::NAN), Some(1.01), Some(-0.01)] {
        let (mut vad, runs) = silero([Some(1.0), bad, Some(0.8)], None);
        let scores: Vec<f32> = (0..3).map(|_| vad.speech_probability(&ramp(1))).collect();
        assert_eq!(scores, [1.0, 0.0, 0.8], "{bad:?}");
        assert_eq!(memories(&runs), [2.0, 3.0, 2.0], "{bad:?}");
    }
}

#[test]
fn the_failures_since_the_last_good_window_are_counted_also_over_a_break() {
    let answers = [None, Some(f32::NAN), Some(0.9), None, None, None].into_iter();
    let (mut vad, _) = silero(answers, None);
    let mut counted = vec![vad.failures()];
    for window in 0..6 {
        vad.speech_probability(&ramp(1));
        counted.push(vad.failures());
        if window == 4 {
            vad.reset();
        }
    }
    assert_eq!(counted, [0, 1, 2, 0, 1, 2, 3]);
    assert_eq!(vad.another().failures(), 0, "another source has not failed yet");
}

#[test]
fn a_model_that_fails_now_and_then_is_logged_once_until_it_has_settled() {
    let settled = usize::try_from(SETTLED).unwrap();
    let answers = [None, Some(0.0), None].into_iter().chain(vec![Some(0.0); settled]);
    let (mut vad, _) = silero(answers.chain([None, None]), None);
    let (before, log) = capture(|| {
        for _ in 0..3 + settled {
            vad.speech_probability(&SILENCE);
        }
        vad
    });
    assert_eq!(log.events.len(), 1, "every other window failed");
    vad = before;
    let ((), log) = capture(|| {
        vad.speech_probability(&SILENCE);
        vad.speech_probability(&SILENCE);
    });
    assert_eq!(log.events.len(), 1, "again after five good seconds, and once");
}

#[test]
fn another_source_starts_warm_with_nothing_of_the_first_ones() {
    let (mut first, runs) = silero([Some(0.9), Some(0.9), None], None);
    first.speech_probability(&ramp(1));
    first.speech_probability(&ramp(1));
    let mut second = first.another();
    second.speech_probability(&SILENCE);
    assert_eq!(memories(&runs), [2.0, 3.0, 2.0]);
    assert_eq!(runs.borrow()[4].0, [0.0; INPUT], "no context from the first");
}

#[test]
fn a_memory_that_is_not_a_number_does_not_deafen_the_source() {
    let (mut vad, runs) = silero([Some(0.9), Some(0.9)], Some(1));
    assert_eq!(vad.speech_probability(&ramp(1)), 0.0);
    assert_eq!(vad.speech_probability(&ramp(1)), 0.9);
    assert_eq!(memories(&runs), [2.0, 2.0]);
}

#[test]
fn a_model_that_cannot_score_silence_is_refused_at_the_start() {
    let recorder = Recorder {
        runs: Runs::default(),
        answers: [Some(0.0), Some(f32::INFINITY)].into(),
        poison: None,
    };
    let refused = Silero::new(recorder, LanguageSupport::Any);
    assert!(matches!(refused, Err(NetworkError::NotAScore)));
}

/// The real model, from Eileen's model folder: `cargo xtask test --owner --exclusive
/// -p eileen-speech silero::tests::owner_pc::`, on Linux and macOS with `EILEEN_DATA_DIR` set.
#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) mod owner_pc {
    use eileen_contracts::speech::AUDIO_FRAME_SAMPLES;

    use super::super::Silero;
    use super::super::session::OnnxSilero;
    use crate::listen::VoiceActivity as _;
    use crate::models::SILERO_VAD;
    use crate::onnx::on_this_pc;

    const REFERENCE: &str = include_str!("../../tests/fixtures/silero-vad.txt");

    /// The largest difference allowed from the reference, for another build of ONNX Runtime on
    /// another CPU. A wrong context, scale or memory moves scores by tens of times this.
    const TOLERANCE: f32 = 2e-3;

    /// The clip `tools/silero_reference.py` makes: bursts of a buzzing vowel over noise.
    pub(crate) fn clip(windows: usize) -> Vec<i16> {
        const FORMANTS: [(f64, f64); 3] = [(1.8872, -0.9691), (1.7946, -0.9653), (1.1240, -0.9540)];
        let mut state = 7_u32;
        let mut memory = [[0.0_f64; 2]; 3];
        (0..windows * AUDIO_FRAME_SAMPLES)
            .map(|n| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = f64::from((state >> 16) % 41) - 20.0;
                let (burst, place) = (n / 512 / 40, n / 512 % 40);
                let voiced = (8..32).contains(&place) && burst != 4 && burst != 5;
                let period = 110 + 9 * burst + (n / 2048) % 7;
                let value = if voiced && n % period == 0 { 1000.0 } else { 0.0 };
                let mut total = 0.0;
                for ((a, b), last) in FORMANTS.into_iter().zip(&mut memory) {
                    let y = value + a * last[0] + b * last[1];
                    *last = [y, last[0]];
                    total += y;
                }
                #[expect(clippy::cast_possible_truncation, reason = "clamped to the range first")]
                let sample = (total.trunc() + noise).clamp(-32_768.0, 32_767.0) as i16;
                sample
            })
            .collect()
    }

    #[test]
    fn the_real_model_scores_the_clip_as_silero_does() {
        let (model, file) = on_this_pc(SILERO_VAD);
        let network = OnnxSilero::load(&file).unwrap();
        let expected: Vec<f32> = REFERENCE.lines().filter_map(|line| line.parse().ok()).collect();
        assert_eq!(expected.len(), 260);
        // Two sources on one model, the second a window behind, keep their memories apart.
        let mut vad = Silero::new(network, model.languages).unwrap();
        let mut other = vad.another();
        let mut worst = 0.0_f32;
        let clip = clip(expected.len());
        let mut before = None;
        for (window, expected) in clip.as_chunks::<AUDIO_FRAME_SAMPLES>().0.iter().zip(expected) {
            worst = worst.max((vad.speech_probability(window) - expected).abs());
            if let Some((window, expected)) = before.replace((window, expected)) {
                worst = worst.max((other.speech_probability(window) - expected).abs());
            }
        }
        println!("largest difference from the reference: {worst}");
        assert!(worst < TOLERANCE, "{worst}");
    }
}
