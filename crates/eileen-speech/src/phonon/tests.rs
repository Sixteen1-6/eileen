//! Pieces from scripted frames, the pins and the file checks, and (`owner_pc`) the real model
//! through the `Synth` expectations, timed.

use std::cell::Cell;
use std::fs;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use eileen_contracts::ids::WallTime;
use eileen_stdx::clock::ManualClock;

use super::{
    DIR, FRAME, Gather, NOTHING_TO_SAY, OpenError, Options, PIECE_MAX, Phonon, TAIL, has_words,
    pins, speak, start_pool, started, to_i16,
};
use crate::lane::Beat;
use crate::models::{Model, ModelError};
use crate::synth::{Piece, Pieces, Stop, SynthError};

/// A frame of `n` repeated, as the model gives it.
fn frame(n: usize) -> Vec<f32> {
    #[expect(clippy::cast_precision_loss, reason = "small test numbers")]
    let value = (n % 100) as f32 / 1000.0;
    vec![value; FRAME]
}

fn beat() -> Beat {
    Beat::new(Arc::new(ManualClock::new(WallTime(0))))
}

/// What `speak` sent, with each piece's `last`.
fn spoken(frames: usize, stop_after: Option<usize>, want: usize) -> (Vec<(usize, bool)>, usize) {
    let pulled = Cell::new(0);
    let stop = Stop::default();
    let script = (0..frames).map(|n| {
        pulled.set(pulled.get() + 1);
        Ok::<_, String>(frame(n))
    });
    let mut got = Vec::new();
    let mut sink = |samples: Vec<i16>, last: bool| {
        got.push((samples.len(), last));
        if stop_after == Some(got.len()) {
            stop.stop();
        }
        got.len() < want
    };
    assert_eq!(speak(script, &beat(), &stop, &mut sink), Ok(()));
    (got, pulled.get())
}

#[test]
fn the_first_piece_leaves_after_one_frame_and_pieces_grow_to_a_second() {
    let mut gather = Gather::default();
    gather.push(&frame(0));
    let first = gather.piece().unwrap();
    assert_eq!(first.len(), FRAME - TAIL, "first sound within one frame");
    let mut sizes = Vec::new();
    for n in 1..200 {
        gather.push(&frame(n));
        sizes.extend(std::iter::from_fn(|| gather.piece()).map(|piece| piece.len()));
    }
    assert_eq!(&sizes[..4], &[2 * FRAME, 4 * FRAME, 8 * FRAME, PIECE_MAX]);
    assert!(sizes.iter().all(|&size| size <= PIECE_MAX));
    assert!(gather.finish().is_some_and(|last| last.len() >= TAIL), "the tail is kept");
}

#[test]
fn every_sample_goes_out_once_in_order_and_only_the_last_piece_says_so() {
    let mut gather = Gather::default();
    let mut out = Vec::new();
    for n in 0..30 {
        gather.push(&frame(n));
        out.extend(std::iter::from_fn(|| gather.piece()).flatten());
    }
    out.extend(gather.finish().unwrap());
    let expected: Vec<i16> = (0..30).flat_map(frame).map(to_i16).collect();
    assert_eq!(out, expected);

    let (got, pulled) = spoken(30, None, usize::MAX);
    assert_eq!(pulled, 30);
    assert_eq!(got.iter().map(|&(len, _)| len).sum::<usize>(), 30 * FRAME);
    let lasts: Vec<bool> = got.iter().map(|&(_, last)| last).collect();
    assert_eq!(lasts.iter().filter(|&&last| last).count(), 1);
    assert_eq!(lasts.last(), Some(&true));
}

#[test]
fn a_batch_of_frames_is_cut_into_pieces_of_at_most_a_second() {
    // ptts gives several frames at once when its decoder finds them queued, up to 16.
    let items = [FRAME, FRAME].into_iter().chain([16 * FRAME; 20]);
    let total: usize = items.clone().sum();
    let mut got = Vec::new();
    let mut sink = |samples: Vec<i16>, last: bool| {
        got.push((samples.len(), last));
        true
    };
    let script = items.map(|len| Ok::<_, String>(vec![0.1; len]));
    assert_eq!(speak(script, &beat(), &Stop::default(), &mut sink), Ok(()));
    assert_eq!(got.iter().map(|&(len, _)| len).sum::<usize>(), total);
    let (last, rest) = got.split_last().unwrap();
    assert!(last.1 && last.0 <= PIECE_MAX + TAIL, "the last piece is {} samples", last.0);
    assert!(rest.iter().all(|&(len, last)| !last && len <= PIECE_MAX), "{rest:?}");
}

#[test]
fn no_piece_is_empty_however_many_went_before() {
    let mut gather = Gather::default();
    for sent in 0..200 {
        gather.sent = sent;
        assert!((1..=PIECE_MAX).contains(&gather.wanted()), "piece {sent}");
    }
}

/// Frames whose stream records whether it was dropped inside a call of the beat, as ptts's
/// stream joins its two workers when it is dropped.
struct Watched<'a> {
    frames: std::ops::Range<usize>,
    beat: Beat,
    dropped: &'a Cell<Option<bool>>,
}

impl Iterator for Watched<'_> {
    type Item = Result<Vec<f32>, String>;

    fn next(&mut self) -> Option<Self::Item> {
        self.frames.next().map(|n| Ok(frame(n)))
    }
}

impl Drop for Watched<'_> {
    fn drop(&mut self) {
        self.dropped.set(Some(self.beat.running().is_some()));
    }
}

#[test]
fn the_stream_is_dropped_inside_a_call_of_the_beat_however_the_clause_ends() {
    for (frames, stop_after, want) in
        [(3, None, usize::MAX), (50, Some(1), usize::MAX), (50, None, 1)]
    {
        let (beat, dropped, stop) = (beat(), Cell::new(None), Stop::default());
        let script = Watched { frames: 0..frames, beat: beat.clone(), dropped: &dropped };
        let mut sent = 0;
        let mut sink = |_: Vec<i16>, _: bool| {
            sent += 1;
            if stop_after == Some(sent) {
                stop.stop();
            }
            sent < want
        };
        assert_eq!(speak(script, &beat, &stop, &mut sink), Ok(()));
        assert_eq!(dropped.get(), Some(true), "{frames} frames, stop {stop_after:?}, {want}");
    }
}

#[test]
fn text_with_nothing_to_say_is_silence_and_other_refusals_are_errors() {
    let empty = ptts::Error::InvalidArgument(NOTHING_TO_SAY.to_owned());
    assert_eq!(started::<()>(Err(empty)), Ok(None));
    let other = ptts::Error::InvalidArgument("too long".to_owned());
    assert!(matches!(started::<()>(Err(other)), Err(SynthError::Failed(_))));
    assert_eq!(started(Ok(7)), Ok(Some(7)));
}

#[test]
fn the_pool_starts_with_no_change_to_the_environment() {
    let before = std::env::var_os("RAYON_NUM_THREADS");
    assert_eq!(start_pool(NonZeroUsize::new(3).unwrap()).unwrap(), 3);
    assert_eq!(start_pool(NonZeroUsize::new(5).unwrap()).unwrap(), 3, "the first width holds");
    assert_eq!(std::env::var_os("RAYON_NUM_THREADS"), before);
}

#[test]
fn a_one_frame_clause_still_ends_with_a_last_piece() {
    let (got, _) = spoken(1, None, usize::MAX);
    assert_eq!(got, [(FRAME - TAIL, false), (TAIL, true)]);
}

#[test]
fn a_stop_is_read_before_each_frame() {
    let (got, pulled) = spoken(50, Some(2), usize::MAX);
    assert_eq!(got.len(), 2);
    assert!(got.iter().all(|&(_, last)| !last), "a stopped clause marks nothing last");
    assert_eq!(pulled, 3, "no frame is asked for once the clause is stopped");
}

#[test]
fn a_stop_that_comes_as_the_stream_ends_leaves_the_last_piece_unsaid() {
    let stop = Stop::default();
    let mut left = 1;
    // The stop lands inside the call that finds the stream over.
    let script = std::iter::from_fn(|| {
        if left == 0 {
            stop.stop();
            return None;
        }
        left -= 1;
        Some(Ok::<_, String>(frame(0)))
    });
    let mut got = Vec::new();
    let said = speak(script, &beat(), &stop, &mut |samples: Vec<i16>, last| {
        got.push((samples.len(), last));
        true
    });
    assert_eq!((said, got), (Ok(()), vec![(FRAME - TAIL, false)]));
}

#[test]
fn punctuation_alone_has_no_words_to_say() {
    for nothing in ["", " \n", "...", "?!", "\u{2026}", "!!!", ",", "-", "``` ```"] {
        assert!(!has_words(nothing), "{nothing:?}");
    }
    for words in ["OK.", "9", "\u{e9}t\u{e9}", "...so."] {
        assert!(has_words(words), "{words:?}");
    }
}

#[test]
fn a_sink_that_wants_no_more_ends_the_clause() {
    let (got, pulled) = spoken(50, None, 1);
    assert_eq!((got.len(), pulled), (1, 1));
}

#[test]
fn a_model_that_fails_part_way_is_an_error_after_the_sound_it_gave() {
    let script = (0..10).map(|n| if n == 5 { Err("broken".to_owned()) } else { Ok(frame(n)) });
    let mut got = Vec::new();
    let mut sink = |samples: Vec<i16>, last: bool| {
        got.push((samples.len(), last));
        true
    };
    let said = speak(script, &beat(), &Stop::default(), &mut sink);
    assert_eq!(said, Err(SynthError::Failed("broken".to_owned())));
    assert!(!got.is_empty() && got.iter().all(|&(_, last)| !last));
}

#[test]
fn each_frame_is_one_call_of_the_beat() {
    let beat = beat();
    let watcher = beat.clone();
    let calls = Cell::new(0);
    let script = (0..4).map(|n| {
        assert!(watcher.running().is_some(), "a frame is made inside a call");
        calls.set(calls.get() + 1);
        Ok::<_, String>(frame(n))
    });
    assert_eq!(speak(script, &beat, &Stop::default(), &mut |_, _| true), Ok(()));
    assert_eq!((calls.get(), watcher.running()), (4, None));
}

#[test]
fn a_clause_of_twenty_five_seconds_fits_the_runs_a_clause_may_have() {
    let (mut out, mut pieces) = Pieces::new();
    let frames = 25 * 24_000 / FRAME;
    let script = (0..frames).map(|n| Ok::<_, String>(frame(n)));
    let said =
        speak(script, &beat(), &Stop::default(), &mut |samples, last| out.sound(samples, last));
    assert_eq!(said, Ok(()));
    out.end(Ok(()));
    let got: Vec<Piece> = std::iter::from_fn(|| pieces.try_recv().ok()).collect();
    let samples: usize = got
        .iter()
        .map(|piece| match piece {
            Piece::Sound { samples, .. } => samples.len(),
            Piece::End(_) => 0,
        })
        .sum();
    assert_eq!(samples, frames * FRAME, "nothing was cut off");
    assert!(matches!(got.get(got.len() - 2), Some(Piece::Sound { last: true, .. })));
}

#[test]
fn samples_are_clamped_to_full_scale() {
    assert_eq!(
        [to_i16(2.0), to_i16(-2.0), to_i16(f32::NAN), to_i16(0.5)],
        [32_767, -32_767, 0, 16_384]
    );
}

#[test]
fn the_pins_are_models_toml_rows_under_the_models_folder() {
    let pins = pins().unwrap();
    assert_eq!(DIR, "tts/phonon-31m-en");
    let files: Vec<&str> = pins.values().map(|model| model.file.as_str()).collect();
    assert_eq!(
        files,
        ["config.json", "tokenizer.json", "hadley.safetensors", "model.q8.gguf"]
            .map(|file| format!("{DIR}/{file}")),
        "each path is under the models folder"
    );
    for model in pins.values() {
        assert_eq!(model.sha256.len(), 64);
        let (_, rest) =
            model.url.split_once("/raw/").or_else(|| model.url.split_once("/resolve/")).unwrap();
        let (commit, _) = rest.split_once('/').unwrap();
        assert!(commit.len() == 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
}

/// A fresh, empty folder of this test's own.
fn folder() -> PathBuf {
    static FOLDERS: AtomicU32 = AtomicU32::new(0);
    let nth = FOLDERS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("eileen-phonon-{}-{nth}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_missing_model_is_named_before_anything_loads() {
    let dir = folder();
    let clock = ManualClock::new(WallTime(0));
    let opened = Phonon::open(&dir, Options::default(), &clock);
    let Err(OpenError::Model(ModelError::Unreadable { path, .. })) = opened else {
        panic!("the folder holds no model");
    };
    assert_eq!(path, dir.join(DIR).join("config.json"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_is_checked_as_it_streams_by_size_and_hash() {
    let dir = folder();
    let mut abc: Model = toml::from_str(
        r#"role = "tts"
        file = "abc"
        url = ""
        size = 3
        sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        license = "MIT"
        languages = "any"
        residency = "always""#,
    )
    .unwrap();
    fs::write(dir.join("abc"), b"abc").unwrap();
    assert_eq!(abc.check_file(&dir).unwrap(), dir.join("abc"));
    fs::write(dir.join("abc"), b"abd").unwrap();
    assert!(matches!(abc.check_file(&dir), Err(ModelError::WrongHash { .. })));
    fs::write(dir.join("abc"), b"abcd").unwrap();
    assert!(matches!(abc.check_file(&dir), Err(ModelError::WrongSize { .. })));
    abc.file = "none".to_owned();
    assert!(matches!(abc.check_file(&dir), Err(ModelError::Unreadable { .. })));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn four_threads_are_the_default() {
    assert_eq!(Options::default().threads, NonZeroUsize::new(4).unwrap());
}

/// The real model: `EILEEN_PHONON_MODELS` names a models folder that holds it under
/// [`super::DIR`], and `EILEEN_PHONON_WAVS`, if set, a folder for what it said. Nothing is played.
/// `cargo xtask test --owner --exclusive -p eileen-speech phonon::tests::owner_pc::`. Each test
/// is its own process under nextest, so each sets its own thread count.
pub(crate) mod owner_pc {
    use std::num::NonZeroUsize;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use eileen_contracts::speech::LanguageSupport;
    use eileen_stdx::clock::{Clock, SystemClock};

    use super::super::{FRAME, Options, PIECE_MAX, Phonon, RATE, TAIL};
    use super::beat;
    use crate::edges::Edges;
    use crate::lane::Beat;
    use crate::synth::{Clause, Stop, Synth, SynthError};
    use crate::voice::conformance::{self, Ids};

    const SENTENCE: &str = "The meeting moved to Dec. 21 at 9-11 AM, and the tickets cost $45.20.";

    fn opened(threads: usize) -> Option<Phonon> {
        let Some(dir) = std::env::var_os("EILEEN_PHONON_MODELS") else {
            println!(
                "skipped: set EILEEN_PHONON_MODELS to a models folder holding tts/phonon-31m-en"
            );
            return None;
        };
        let options = Options { threads: NonZeroUsize::new(threads).unwrap() };
        Some(Phonon::open(&PathBuf::from(dir), options, &SystemClock::new()).unwrap())
    }

    /// How a clause ended, and its pieces with their `last`.
    type Said = (Result<(), SynthError>, Vec<(Vec<i16>, bool)>);

    fn clause(text: &str, voice: &str) -> Clause {
        Clause { text: text.to_owned(), voice: voice.to_owned(), ids_max: 60 }
    }

    /// What `phonon` says of `text`: every piece's samples and `last`.
    fn said(phonon: &mut Phonon, text: &str, stop: &Stop) -> Said {
        let mut pieces = Vec::new();
        let how = phonon.say(&clause(text, ""), &beat(), stop, &mut |samples, last| {
            pieces.push((samples, last));
            true
        });
        (how, pieces)
    }

    fn keep(name: &str, samples: &[i16]) {
        if let Some(dir) = std::env::var_os("EILEEN_PHONON_WAVS") {
            let pcm: Vec<f32> = samples.iter().map(|&s| f32::from(s) / 32_768.0).collect();
            ptts::wav::write_wav_file(PathBuf::from(dir).join(name), &pcm, RATE).unwrap();
        }
    }

    #[test]
    fn the_real_model_meets_the_synth_expectations() {
        let Some(mut phonon) = opened(2) else { return };
        assert_eq!(phonon.languages(), LanguageSupport::Listed(vec!["en".to_owned()]));
        assert!(phonon.measured_cost().is_some_and(|cost| cost < Duration::from_secs(2)));

        let (how, pieces) = said(&mut phonon, SENTENCE, &Stop::default());
        assert_eq!(how, Ok(()));
        assert!(
            pieces.first().is_some_and(|(first, _)| first.len() <= FRAME),
            "first within a frame"
        );
        assert!(pieces.iter().all(|(samples, _)| !samples.is_empty()));
        let longest = pieces.iter().map(|(samples, _)| samples.len()).max();
        assert!(longest.is_some_and(|len| len <= PIECE_MAX + TAIL), "a piece of {longest:?}");
        let lasts: Vec<bool> = pieces.iter().map(|&(_, last)| last).collect();
        assert_eq!((lasts.iter().filter(|&&l| l).count(), lasts.last()), (1, Some(&true)));
        let all: Vec<i16> = pieces.into_iter().flat_map(|(samples, _)| samples).collect();
        #[expect(clippy::cast_precision_loss, reason = "a few seconds of samples")]
        let seconds = all.len() as f64 / f64::from(RATE);
        assert!((2.0..12.0).contains(&seconds), "{seconds} s for one sentence at 24 kHz");
        assert!(all.iter().any(|&s| s.unsigned_abs() > 1_000), "it is not silence");
        keep("sentence.wav", &all);

        for nothing in ["", "   "] {
            assert_eq!(said(&mut phonon, nothing, &Stop::default()), (Ok(()), Vec::new()));
        }
        let unknown =
            phonon.say(&clause("Hello.", "nobody"), &beat(), &Stop::default(), &mut |_, _| true);
        assert_eq!(unknown, Err(SynthError::NoVoice));
    }

    #[test]
    fn a_stop_ends_the_clause_and_the_next_one_speaks() {
        let Some(mut phonon) = opened(2) else { return };
        let stop = Stop::default();
        let mut pieces = 0;
        let how = phonon.say(&clause(SENTENCE, ""), &beat(), &stop, &mut |_, _| {
            pieces += 1;
            stop.stop();
            true
        });
        assert_eq!((how, pieces), (Ok(()), 1));
        let stopped = Stop::default();
        stopped.stop();
        assert_eq!(said(&mut phonon, SENTENCE, &stopped), (Ok(()), Vec::new()));
        let (how, again) = said(&mut phonon, "Still here.", &Stop::default());
        assert!(how.is_ok() && again.last().is_some_and(|&(_, last)| last));
    }

    /// The pause between two clauses is the one their mark asks for, as if the voice had read them
    /// in one text.
    #[test]
    fn the_clauses_of_a_reply_follow_each_other_like_speech() {
        let Some(mut phonon) = opened(2) else { return };
        let (mut reply, mut quiet, mut gaps) = (Vec::new(), None, Vec::new());
        for text in [
            "I'd start with the login page because that's where most of the errors come from.",
            "After that, I'd look at the slow query on the dashboard,",
            "which takes nine seconds.",
            "Half of it is one missing index.",
            "Want me to open both?",
        ] {
            let (how, pieces) = said(&mut phonon, text, &Stop::default());
            assert_eq!(how, Ok(()));
            let mut edges = Edges::of(text);
            let sound = pieces.iter().filter_map(|(samples, last)| edges.take(samples, *last));
            let sound: Vec<i16> = sound.flatten().collect();
            let hushed = |sample: &&i16| sample.unsigned_abs() <= 32;
            let before = sound.iter().take_while(hushed).count();
            gaps.extend(quiet.map(|after| (after + before) * 1_000 / 24_000));
            quiet = Some(sound.iter().rev().take_while(hushed).count());
            reply.extend(sound);
        }
        keep("reply.wav", &reply);
        assert_eq!(gaps, [300, 160, 300, 300], "milliseconds between the clauses");
    }

    /// Time to the first piece and the real-time factor, the best and the median of 5 runs.
    fn measure(threads: usize) {
        let Some(mut phonon) = opened(threads) else { return };
        let clock = Arc::new(SystemClock::new());
        let beat = Beat::new(Arc::<SystemClock>::clone(&clock));
        let (mut firsts, mut factors) = (Vec::new(), Vec::new());
        for _ in 0..5 {
            let began = clock.mono().0;
            let (mut first, mut samples) = (None, 0_usize);
            let how =
                phonon.say(&clause(SENTENCE, ""), &beat, &Stop::default(), &mut |piece, _| {
                    first.get_or_insert_with(|| clock.mono().0 - began);
                    samples += piece.len();
                    true
                });
            how.unwrap();
            #[expect(clippy::cast_precision_loss, reason = "durations of seconds")]
            let (taken, sound) =
                ((clock.mono().0 - began) as f64 / 1e9, samples as f64 / f64::from(RATE));
            firsts.push(Duration::from_nanos(first.unwrap()));
            factors.push(taken / sound);
        }
        firsts.sort();
        factors.sort_by(f64::total_cmp);
        println!(
            "threads {threads}: first piece best {:?} median {:?}; real-time factor best {:.3} median {:.3}; warm-up {:?}",
            firsts[0],
            firsts[2],
            factors[0],
            factors[2],
            phonon.measured_cost().unwrap()
        );
        assert!(factors[2] < 1.0, "it speaks faster than real time");
    }

    /// The suite every voice keeps to, with the real model on the real clock. Phonon streams
    /// frames and does not cut by ids.
    #[test]
    fn the_real_model_keeps_every_promise_of_the_voice_suite() {
        let Some(mut phonon) = opened(2) else { return };
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        assert_eq!(conformance::check(&mut phonon, "default", Ids::Unused, clock), Ok(()));
    }

    #[test]
    fn timed_at_two_threads() {
        measure(2);
    }

    #[test]
    fn timed_at_four_threads() {
        measure(4);
    }
}
