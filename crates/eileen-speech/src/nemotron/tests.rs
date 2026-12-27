//! The recognizer on a scripted network that says one word for each loud encoder frame, the
//! graphs' ports against what the exported model declares, and (`owner_pc`) the real model.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, LanguageSupport};
use eileen_stdx::clock::ManualClock;

use super::{CHUNK_WINDOWS, DIR, Declared, Element, Nemotron, SILENCE, fit, ports};
use crate::decoder::{Decoder, Flushed};
use crate::listen::Heard;
use crate::models::listed as pin;
use crate::nemo_mel::{MelState, NemoMel};
use crate::transducer::{
    CACHED, FRAMES, MELS, Network, SHIFT, Shape, Tokens, Transducer, TransducerError, WINDOW,
};

const TOKENS: &str = "<unk> 0\n\u{2581}go 1\n<blk> 2\n";
const GO: u16 = 1;

/// A mel value above this is sound: digital silence is -16.6 in every band.
const LOUD: f32 = -5.0;

/// What one encoder run takes on the clock, when the toy has one.
const RUN: Duration = Duration::from_millis(5);

/// Its caches hold whether each encoder frame so far was loud, and its memory counts the words
/// written: the joiner writes a word while fewer were written than frames `late` frames back
/// were loud.
#[derive(Clone, Default)]
struct Toy {
    runs: Arc<AtomicUsize>,
    broken: Arc<AtomicBool>,
    clock: Option<Arc<ManualClock>>,
    late: usize,
}

impl Network for Toy {
    type Caches = Vec<bool>;
    type Memory = u32;

    fn caches(&self) -> Vec<bool> {
        Vec::new()
    }

    fn memory(&self) -> u32 {
        0
    }

    fn encode(
        &mut self,
        window: &[f32],
        caches: &mut Vec<bool>,
    ) -> Result<Vec<f32>, TransducerError> {
        self.runs.fetch_add(1, Ordering::Relaxed);
        if let Some(clock) = &self.clock {
            clock.advance(RUN);
        }
        if self.broken.load(Ordering::Relaxed) {
            return Err(TransducerError::Failed("broken".to_owned()));
        }
        assert_eq!(window.len(), MELS * WINDOW);
        let per_frame = SHIFT / FRAMES;
        let encoded = (0..FRAMES).map(|frame| {
            let first = CACHED + frame * per_frame;
            let sound = (first..first + per_frame)
                .any(|time| (0..MELS).any(|mel| window[mel * WINDOW + time] > LOUD));
            caches.push(sound);
            let heard = caches.len().saturating_sub(self.late);
            let loud = caches[..heard].iter().filter(|&&loud| loud).count();
            f32::from(u16::try_from(loud).unwrap())
        });
        Ok(encoded.collect())
    }

    fn predict(&mut self, token: u16, memory: &mut u32) -> Result<(), TransducerError> {
        *memory += u32::from(token == GO);
        Ok(())
    }

    fn join(&mut self, frame: &[f32], memory: &u32) -> Result<Vec<f32>, TransducerError> {
        let say = frame[0] > f32::from(u16::try_from(*memory).unwrap());
        Ok(if say { vec![0.0, 10.0, 0.0] } else { vec![0.0, 0.0, 10.0] })
    }
}

fn tokens() -> Tokens {
    Tokens::read(TOKENS.as_bytes()).unwrap()
}

fn nemotron(toy: &Toy) -> Nemotron<Toy> {
    let clock = ManualClock::new(WallTime(0));
    Nemotron::new(toy.clone(), tokens(), LanguageSupport::Listed(vec!["en".into()]), &clock)
        .unwrap()
}

/// A clip of parts, each so many seconds of a 1 kHz tone or of silence, in whole windows.
fn clip(parts: &[(f64, bool)]) -> Vec<i16> {
    let mut audio = Vec::new();
    for &(seconds, loud) in parts {
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "seconds")]
        let samples = (seconds * 16_000.0) as usize;
        audio.extend((0..samples).map(|n| {
            #[expect(clippy::cast_precision_loss, reason = "a short clip")]
            let phase = n as f64 * std::f64::consts::TAU * 1_000.0 / 16_000.0;
            #[expect(clippy::cast_possible_truncation, reason = "within i16")]
            let sample = (8_000.0 * phase.sin()) as i16;
            if loud { sample } else { 0 }
        }));
    }
    audio.resize(audio.len().next_multiple_of(AUDIO_FRAME_SAMPLES), 0);
    audio
}

fn windows(audio: &[i16]) -> impl Iterator<Item = [i16; AUDIO_FRAME_SAMPLES]> + '_ {
    audio.as_chunks::<AUDIO_FRAME_SAMPLES>().0.iter().copied()
}

const SPOKEN: [(f64, bool); 5] =
    [(0.3, false), (0.5, true), (0.4, false), (0.3, true), (0.2, false)];

/// The words of the whole clip through the log-mel and the search directly, as one would decode
/// a recording: every frame at once, then the end padded.
fn whole(audio: &[i16]) -> Heard {
    let (mut mel, mut state, mut frames) = (NemoMel::new(), MelState::new(), Vec::new());
    mel.feed(&mut state, audio, &mut frames).unwrap();
    // NeMo counts frames to the one centred on the last sample: 200 samples on, and one more.
    mel.feed(&mut state, &[0; 201], &mut frames).unwrap();
    let mut search = Transducer::new(Toy::default(), tokens()).unwrap();
    let mut turn = search.open();
    search.feed(&mut turn, frames.as_flattened()).unwrap();
    assert!(search.flush(&mut turn, || true).unwrap());
    search.heard(&turn)
}

#[test]
fn windows_one_at_a_time_hear_what_the_whole_clip_says() {
    let audio = clip(&SPOKEN);
    let mut nemotron = nemotron(&Toy::default());
    let mut stream = nemotron.open();
    for window in windows(&audio) {
        nemotron.feed(&mut stream, &window).unwrap();
    }
    assert_eq!(nemotron.flush(&mut stream, &mut || true), Ok(Flushed::Whole));
    let heard = nemotron.heard(&stream);
    // About 0.8 s of tone, one word for each 80 ms encoder frame it sounds in.
    let words = heard.text.split(' ').count();
    assert!((9..=14).contains(&words), "{heard:?}");
    assert!(heard.text.split(' ').all(|word| word == "go"), "{heard:?}");
    assert_eq!(heard, whole(&audio));
}

#[test]
fn a_settle_on_a_copy_leaves_the_turn_to_go_on() {
    let audio = clip(&SPOKEN);
    let half = audio.len() / AUDIO_FRAME_SAMPLES / 2;
    let mut nemotron = nemotron(&Toy::default());
    let mut stream = nemotron.open();
    let mut settled = Vec::new();
    for (index, window) in windows(&audio).enumerate() {
        if index == half {
            let mut copy = stream.clone();
            assert_eq!(nemotron.flush(&mut copy, &mut || true), Ok(Flushed::Whole));
            settled = nemotron.heard(&copy).text.split(' ').map(str::to_owned).collect();
        }
        nemotron.feed(&mut stream, &window).unwrap();
    }
    nemotron.flush(&mut stream, &mut || true).unwrap();
    let heard = nemotron.heard(&stream).text;
    assert_eq!(heard, whole(&audio).text, "the copy took nothing from the turn");
    assert!(!settled.is_empty() && settled.len() < heard.split(' ').count(), "{settled:?}");
}

#[test]
fn the_last_sound_is_heard_only_once_flushed() {
    let audio = clip(&[(0.3, false), (0.3, true)]);
    let mut nemotron = nemotron(&Toy::default());
    let mut stream = nemotron.open();
    for window in windows(&audio) {
        nemotron.feed(&mut stream, &window).unwrap();
    }
    let before = nemotron.heard(&stream);
    nemotron.flush(&mut stream, &mut || true).unwrap();
    let after = nemotron.heard(&stream);
    assert!(before.text.split(' ').count() < after.text.split(' ').count(), "{before:?} {after:?}");
    assert_eq!(after.text, whole(&audio).text);
}

#[test]
fn a_word_the_model_writes_late_is_heard_in_the_flush() {
    // Three runs late, as the real model can be with a short word alone.
    let toy = Toy { late: 3 * FRAMES, ..Toy::default() };
    let audio = clip(&[(0.3, false), (0.4, true), (0.1, false)]);
    let mut nemotron = nemotron(&toy);
    let (mut flushed, mut fed) = (nemotron.open(), nemotron.open());
    for window in windows(&audio) {
        nemotron.feed(&mut flushed, &window).unwrap();
    }
    nemotron.flush(&mut flushed, &mut || true).unwrap();
    for window in windows(&audio).chain(windows(&clip(&[(4.0, false)]))) {
        nemotron.feed(&mut fed, &window).unwrap();
    }
    let heard = nemotron.heard(&fed);
    assert!(heard.text.split(' ').count() >= 4, "{heard:?}");
    assert_eq!(nemotron.heard(&flushed), heard);
}

#[test]
fn the_last_samples_are_heard_by_the_padding() {
    // 25 windows: without the padding the last mel frame ends 119 samples before the end, so a
    // sound in the last 100 samples is in no frame.
    let mut audio = vec![0; 25 * AUDIO_FRAME_SAMPLES];
    let end = clip(&[(1.0, true)]);
    let at = audio.len() - 100;
    audio[at..].copy_from_slice(&end[..100]);
    let mut nemotron = nemotron(&Toy::default());
    let mut stream = nemotron.open();
    for window in windows(&audio) {
        nemotron.feed(&mut stream, &window).unwrap();
    }
    nemotron.flush(&mut stream, &mut || true).unwrap();
    let heard = nemotron.heard(&stream);
    assert!(!heard.text.is_empty(), "{heard:?}");
    assert_eq!(heard, whole(&audio));
}

#[test]
fn the_padding_is_the_mel_of_no_sound() {
    let (mut mel, mut frames) = (NemoMel::new(), Vec::new());
    mel.feed(&mut MelState::new(), &[0; 4 * AUDIO_FRAME_SAMPLES], &mut frames).unwrap();
    assert!(frames.as_flattened().iter().all(|value| value.to_bits() == SILENCE.to_bits()));
}

#[test]
fn a_turn_without_sound_flushes_without_a_run() {
    let toy = Toy::default();
    let mut nemotron = nemotron(&toy);
    let runs = toy.runs.load(Ordering::Relaxed);
    let mut stream = nemotron.open();
    assert_eq!(nemotron.flush(&mut stream, &mut || panic!("nothing to ask")), Ok(Flushed::Whole));
    assert_eq!(nemotron.heard(&stream), Heard { text: String::new(), confidence_pct: 0 });
    assert_eq!(toy.runs.load(Ordering::Relaxed), runs);
}

#[test]
fn a_flush_told_to_stop_runs_nothing_more() {
    let toy = Toy::default();
    let mut nemotron = nemotron(&toy);
    let mut stream = nemotron.open();
    // 35 windows make 111 mel frames, and the padding the 112th, which completes a window.
    for window in windows(&clip(&[(1.12, true)])) {
        nemotron.feed(&mut stream, &window).unwrap();
    }
    let runs = toy.runs.load(Ordering::Relaxed);
    assert_eq!(nemotron.flush(&mut stream, &mut || false), Ok(Flushed::GivenUp));
    assert_eq!(toy.runs.load(Ordering::Relaxed), runs);

    let mut asked = 0;
    let mut once = || {
        asked += 1;
        asked == 1
    };
    let mut stream = nemotron.open();
    nemotron.feed(&mut stream, &tone()).unwrap();
    assert_eq!(nemotron.flush(&mut stream, &mut once), Ok(Flushed::GivenUp));
}

/// One window of the tone.
fn tone() -> [i16; AUDIO_FRAME_SAMPLES] {
    windows(&clip(&[(0.032, true)])).next().unwrap()
}

/// The encoder runs of one settle of a turn of `audio`.
fn settle_runs(nemotron: &mut Nemotron<Toy>, toy: &Toy, audio: &[i16]) -> usize {
    let mut stream = nemotron.open();
    for window in windows(audio) {
        nemotron.feed(&mut stream, &window).unwrap();
    }
    let before = toy.runs.load(Ordering::Relaxed);
    assert_eq!(nemotron.flush(&mut stream, &mut || true), Ok(Flushed::Whole));
    toy.runs.load(Ordering::Relaxed) - before
}

#[test]
fn a_settle_runs_the_encoder_four_or_five_times() {
    // The run that holds the last sound, then the three runs of silence alone that the late
    // words need; a fifth when the padding's own frames start a window.
    let toy = Toy::default();
    let mut nemotron = nemotron(&toy);
    let mut counted = Vec::new();
    for length in 1..=2 * CHUNK_WINDOWS {
        let audio: Vec<i16> = std::iter::repeat_n(tone(), length).flatten().collect();
        counted.push(settle_runs(&mut nemotron, &toy, &audio));
    }
    assert!(counted.iter().all(|runs| (4..=5).contains(runs)), "{counted:?}");
    assert!(counted.contains(&4) && counted.contains(&5), "{counted:?}");
}

#[test]
fn a_turn_of_digital_silence_settles_without_a_run() {
    let toy = Toy::default();
    let mut nemotron = nemotron(&toy);
    for length in [1, 17, 18, 40] {
        let silence = vec![0; length * AUDIO_FRAME_SAMPLES];
        let runs = settle_runs(&mut nemotron, &toy, &silence);
        assert_eq!(runs, 0, "{length} windows of silence");
    }
}

#[test]
fn a_network_that_fails_is_an_error_of_that_turn() {
    let toy = Toy::default();
    let mut nemotron = nemotron(&toy);
    let mut stream = nemotron.open();
    toy.broken.store(true, Ordering::Relaxed);
    let fed: Result<Vec<()>, _> =
        windows(&clip(&[(1.0, true)])).map(|window| nemotron.feed(&mut stream, &window)).collect();
    assert!(fed.unwrap_err().0.contains("broken"));

    let mut stream = nemotron.open();
    nemotron.feed(&mut stream, &tone()).unwrap();
    assert!(nemotron.flush(&mut stream, &mut || true).unwrap_err().0.contains("broken"));
}

#[test]
fn the_cost_is_one_chunk_timed_after_the_warm_up() {
    let clock = Arc::new(ManualClock::new(WallTime(0)));
    let toy = Toy { clock: Some(Arc::clone(&clock)), ..Toy::default() };
    let nemotron = Nemotron::new(toy.clone(), tokens(), LanguageSupport::Any, &*clock).unwrap();
    assert_eq!(nemotron.measured_cost(), RUN);
    assert_eq!(toy.runs.load(Ordering::Relaxed), 2, "the warm-up's run and the chunk's");
    assert_eq!(nemotron.languages(), LanguageSupport::Any);
}

#[test]
fn the_pins_are_those_of_build_section_4_2() {
    let files = [
        ("nemotron-encoder", "encoder.int8.onnx", 652_916_849, "7d932213491ad355"),
        ("nemotron-decoder", "decoder.int8.onnx", 7_257_753, "0be9702c2f427a2b"),
        ("nemotron-joiner", "joiner.int8.onnx", 1_735_862, "a35eac38a22ebceb"),
        ("nemotron-tokens", "tokens.txt", 8_952, "dc0b4584ab2e4ddb"),
    ];
    for (name, file, size, sha256) in files {
        let model = pin(name).unwrap();
        assert_eq!(model.file, format!("{DIR}/{file}"));
        assert!(model.sha256.starts_with(sha256) && model.sha256.len() == 64, "{name}");
        assert_eq!(model.size, size);
        assert!(model.url.contains("/52056fdc070914a48dcd68b31b44d6a6f5b85902/"), "{name}");
        assert_eq!(model.languages, LanguageSupport::Listed(vec!["en".into()]));
    }
    // Hugging Face serves a file this small itself, and `/resolve/` would redirect to no host.
    assert!(pin("nemotron-tokens").unwrap().url.contains("/raw/"));
    assert_eq!(pin("nemotron-tokens").unwrap().redirects, Vec::<String>::new());
}

/// The sizes the pinned encoder's metadata gives.
const SHAPE: Shape =
    Shape { attention: [24, 70, 1024], convolution: [24, 1024, 8], memory: [2, 640] };

fn declared(name: &str, element: Element, sizes: &[i64]) -> Declared {
    Declared { name: name.to_owned(), element, sizes: sizes.to_vec() }
}

/// The ports as the pinned graphs declare them, read from them with ONNX Runtime 1.28.2.
fn exported() -> [(Vec<Declared>, Vec<Declared>); 3] {
    use Element::{F32, I32, I64};
    let encoder = (
        vec![
            declared("audio_signal", F32, &[-1, 128, -1]),
            declared("length", I64, &[-1]),
            declared("cache_last_channel", F32, &[-1, 24, -1, 1024]),
            declared("cache_last_time", F32, &[-1, 24, 1024, -1]),
            declared("cache_last_channel_len", I64, &[-1]),
        ],
        vec![
            declared("outputs", F32, &[-1, 1024, -1]),
            declared("encoded_lengths", I64, &[-1]),
            declared("cache_last_channel_next", F32, &[-1, 24, -1, 1024]),
            declared("cache_last_time_next", F32, &[-1, 24, 1024, -1]),
            declared("cache_last_channel_next_len", I64, &[-1]),
        ],
    );
    let decoder = (
        vec![
            declared("targets", I32, &[-1, -1]),
            declared("target_length", I32, &[-1]),
            declared("states.1", F32, &[2, -1, 640]),
            declared("onnx::Slice_3", F32, &[2, 1, 640]),
        ],
        vec![
            declared("outputs", F32, &[-1, 640, -1]),
            declared("prednet_lengths", I32, &[-1]),
            declared("states", F32, &[2, -1, 640]),
            declared("162", F32, &[2, -1, 640]),
        ],
    );
    let joiner = (
        vec![
            declared("encoder_outputs", F32, &[-1, 1024, -1]),
            declared("decoder_outputs", F32, &[-1, 640, -1]),
        ],
        vec![declared("outputs", F32, &[-1, -1, -1, 1025])],
    );
    [encoder, decoder, joiner]
}

#[test]
fn the_exported_graphs_fit_what_the_recognizer_gives_and_reads() {
    for (wanted, (inputs, outputs)) in ports(&SHAPE, 1025).iter().zip(exported()) {
        assert_eq!(fit(wanted, &inputs, &outputs), Ok(()));
    }
}

/// What [`fit`] says of the exported graph `graph` after `change`.
fn refused(graph: usize, change: impl FnOnce(&mut Vec<Declared>, &mut Vec<Declared>)) -> String {
    let [mut encoder, mut decoder, mut joiner] = exported();
    let (inputs, outputs) =
        [&mut encoder, &mut decoder, &mut joiner].into_iter().nth(graph).unwrap();
    change(inputs, outputs);
    fit(&ports(&SHAPE, 1025)[graph], inputs, outputs).unwrap_err()
}

#[test]
fn a_cache_of_another_size_is_refused_with_both_sizes() {
    let said = refused(0, |inputs, _| inputs[2].sizes = vec![-1, 24, -1, 512]);
    assert_eq!(
        said,
        "its input is `cache_last_channel` of F32 [-1, 24, -1, 512], not `cache_last_channel` \
         of F32 [1, 24, 70, 1024]"
    );
    let said = refused(0, |_, outputs| outputs[3].sizes = vec![-1, 24, 1024, 4]);
    assert!(said.starts_with("its output is `cache_last_time_next`"), "{said}");
    let said = refused(1, |inputs, _| inputs[3].sizes = vec![2, 2, 640]);
    assert!(said.contains("`onnx::Slice_3`"), "{said}");
}

#[test]
fn a_size_of_another_rank_or_type_is_refused() {
    let said = refused(0, |inputs, _| inputs[0].sizes = vec![-1, 128]);
    assert!(said.contains("`audio_signal` of F32 [-1, 128]"), "{said}");
    let said = refused(1, |inputs, _| inputs[0].element = Element::I64);
    assert!(said.contains("`targets` of I64"), "{said}");
    let said = refused(0, |_, outputs| outputs[0].element = Element::Other);
    assert!(said.contains("`outputs` of Other"), "{said}");
}

#[test]
fn another_vocabulary_is_refused() {
    let said = refused(2, |_, outputs| outputs[0].sizes = vec![-1, -1, -1, 1024]);
    assert!(said.ends_with("not `outputs` of F32 [1, 1, 1, 1025]"), "{said}");
}

#[test]
fn ports_missing_added_or_in_another_order_are_refused() {
    let said = refused(0, |inputs, _| {
        inputs.remove(1);
    });
    assert!(said.starts_with("its inputs are [\"audio_signal\", \"cache_last_channel\""), "{said}");
    let said = refused(1, |_, outputs| outputs.swap(2, 3));
    assert!(said.starts_with("its outputs are"), "{said}");
    let said = refused(2, |inputs, _| inputs.push(declared("prompt_index", Element::I64, &[-1])));
    assert!(said.contains("prompt_index"), "{said}");
}

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
mod owner_pc;
