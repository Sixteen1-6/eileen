//! The loop on a toy network whose words are written into its mel frames: each encoder frame says
//! which token to write until how many are written, and how far ahead of the others it scores.
#![expect(clippy::float_cmp, reason = "the values are copied or exact, never computed near")]

use eileen_contracts::ids::{Personal, TraceCtx, TurnId};
use eileen_contracts::speech::{SpeechEventFrame, TurnEndReason, VoiceEvent};

use super::{
    CACHED, FRAMES, MAX_SYMBOLS, MAX_TOKENS, MELS, Network, SHIFT, SILENCE, SUBSAMPLING, Shape,
    State, TOKEN_MAX, Tokens, Transducer, TransducerError, WINDOW, certainty,
};
use crate::pipe::Replies;

const TOKENS: &str = "<unk> 0\n▁open 1\n▁the 2\n▁no 3\nte 4\npad 5\n. 6\n▁ 7\n<en-US> 8\n<blk> 9\n";
const OPEN: u16 = 1;
const THE: u16 = 2;
const NO: u16 = 3;
const TE: u16 = 4;
const PAD: u16 = 5;
const DOT: u16 = 6;
const BLANK: u16 = 9;

/// Far enough ahead that every other token's share is nothing.
const SURE: f32 = 200.0;

/// One encoder frame of the script: write `token` until `total` are written, `ahead` of the rest.
#[derive(Clone, Copy)]
struct Say {
    token: u16,
    total: u16,
    ahead: f32,
}

const QUIET: Say = say(0, 0);

const fn say(token: u16, total: u16) -> Say {
    Say { token, total, ahead: SURE }
}

/// How the toy goes wrong.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    /// Encoder values more than a whole number of frames, from this run on.
    Encoder(usize),
    /// Encoder values of a whole number of frames, but wider, from this run on.
    Wider(usize),
    /// No encoder values.
    Empty,
    /// One score too many.
    Joiner,
    /// This score in the blank's place.
    Score(f32),
    /// No run at all.
    Broken,
}

/// Its caches hold the frames said but not heard yet, so what comes out is `late` frames late.
struct Toy {
    late: usize,
    /// The number of its last token.
    blank: u16,
    fault: Fault,
    /// The mel row that numbers the frames, for every window encoded.
    windows: Vec<Vec<f32>>,
    /// Every token the prediction network was given.
    predicted: Vec<u16>,
}

impl Network for Toy {
    type Caches = Vec<[f32; 3]>;
    /// The tokens given so far.
    type Memory = Vec<u16>;

    fn caches(&self) -> Self::Caches {
        vec![[-1.0; 3]; self.late]
    }

    fn memory(&self) -> Self::Memory {
        Vec::new()
    }

    fn encode(
        &mut self,
        window: &[f32],
        caches: &mut Self::Caches,
    ) -> Result<Vec<f32>, TransducerError> {
        assert_eq!(window.len(), MELS * WINDOW);
        self.windows.push(window[3 * WINDOW..4 * WINDOW].to_vec());
        if self.fault == Fault::Broken {
            return Err(TransducerError::Failed("no memory".to_owned()));
        }
        // The newest mel frame an output sees is the last of its eight.
        caches.extend((0..FRAMES).map(|frame| {
            let newest = CACHED + frame * SUBSAMPLING + SUBSAMPLING - 1;
            [0, 1, 2].map(|mel| window[mel * WINDOW + newest])
        }));
        let heard: Vec<[f32; 3]> = caches.drain(..FRAMES).collect();
        let mut rows: Vec<f32> =
            (0..3).flat_map(|value| heard.iter().map(move |frame| frame[value])).collect();
        let run = self.windows.len();
        if self.fault == Fault::Empty {
            rows.clear();
        } else if matches!(self.fault, Fault::Encoder(from) if run >= from) {
            rows.push(0.0);
        } else if matches!(self.fault, Fault::Wider(from) if run >= from) {
            rows.extend([0.0; FRAMES]);
        }
        Ok(rows)
    }

    fn predict(&mut self, token: u16, memory: &mut Self::Memory) -> Result<(), TransducerError> {
        self.predicted.push(token);
        memory.push(token);
        Ok(())
    }

    fn join(&mut self, frame: &[f32], memory: &Self::Memory) -> Result<Vec<f32>, TransducerError> {
        let &[token, total, ahead] = frame else { panic!("a frame of {} values", frame.len()) };
        // The first token given was the blank that starts every turn.
        assert_eq!(memory.first(), Some(&self.blank));
        let written = f32::from(u16::try_from(memory.len() - 1).unwrap());
        // Not centred on zero: only the differences may count.
        let mut scores = vec![-70.0; usize::from(self.blank) + 1];
        if written < total {
            let token = (0..BLANK).position(|id| f32::from(id) == token).unwrap();
            scores[token] += ahead;
        } else {
            scores[usize::from(self.blank)] += SURE;
        }
        if self.fault == Fault::Joiner {
            scores.push(0.0);
        } else if let Fault::Score(score) = self.fault {
            scores[usize::from(self.blank)] = score;
        }
        Ok(scores)
    }
}

type Words = State<Vec<[f32; 3]>, Vec<u16>>;

fn load(late: usize, fault: Fault) -> Result<Transducer<Toy>, TransducerError> {
    Transducer::new(toy(late, BLANK, fault), Tokens::read(TOKENS.as_bytes()).unwrap())
}

fn toy(late: usize, blank: u16, fault: Fault) -> Toy {
    Toy { late, blank, fault, windows: Vec::new(), predicted: Vec::new() }
}

/// The loop on a toy that hears `late` frames late, with what loading it wrote down taken off.
fn transducer(late: usize) -> Transducer<Toy> {
    let mut transducer = load(late, Fault::None).unwrap();
    transducer.network.windows.clear();
    transducer.network.predicted.clear();
    transducer
}

/// The mel frames of `script`, eight for each entry, numbered from `first` in their fourth mel.
fn mel_from(first: u16, script: &[Say]) -> Vec<f32> {
    let frames = script.iter().flat_map(|say| std::iter::repeat_n(say, SUBSAMPLING));
    frames
        .zip(first..)
        .flat_map(|(say, number)| {
            let mut frame = vec![0.0; MELS];
            frame[..3].copy_from_slice(&[f32::from(say.token), f32::from(say.total), say.ahead]);
            frame[3] = f32::from(number);
            frame
        })
        .collect()
}

fn mel(script: &[Say]) -> Vec<f32> {
    mel_from(0, script)
}

/// What a turn of `script` gives when it is heard to its end.
fn heard(transducer: &mut Transducer<Toy>, script: &[Say]) -> (String, u8) {
    let mut state = transducer.open();
    transducer.feed(&mut state, &mel(script)).unwrap();
    assert!(transducer.flush(&mut state, || true).unwrap());
    words(transducer, &state)
}

fn words(transducer: &Transducer<Toy>, state: &Words) -> (String, u8) {
    let heard = transducer.heard(state);
    (heard.text, heard.confidence_pct)
}

/// "open the notepad".
const NOTEPAD: [Say; 9] = [
    QUIET,
    say(OPEN, 1),
    QUIET,
    say(THE, 2),
    say(NO, 3),
    say(TE, 4),
    say(PAD, 5),
    say(DOT, 6),
    QUIET,
];

#[test]
fn a_sentence_comes_out_as_said() {
    assert_eq!(heard(&mut transducer(0), &NOTEPAD), ("open the notepad.".to_owned(), 100));
}

#[test]
fn the_first_window_opens_with_silence_and_each_next_with_nine_frames_it_has_seen() {
    let mut transducer = transducer(0);
    let mut state = transducer.open();
    let sound = mel(&[QUIET; 2 * FRAMES]);
    transducer.feed(&mut state, &sound[..(SHIFT - 1) * MELS]).unwrap();
    assert!(transducer.network.windows.is_empty(), "a window waits for its last frame");
    transducer.feed(&mut state, &sound[(SHIFT - 1) * MELS..]).unwrap();

    let first = std::iter::repeat_n(SILENCE, 9).chain((0..56_u16).map(f32::from));
    let second = (47..112_u16).map(f32::from);
    assert_eq!(transducer.network.windows, [first.collect::<Vec<_>>(), second.collect()]);
}

#[test]
fn silence_is_what_the_log_mel_makes_of_no_sound() {
    let guard = 2_f64.powi(-24).ln();
    assert!((f64::from(SILENCE) - guard).abs() < 1e-5, "{SILENCE} is not {guard}");
}

#[test]
fn the_same_sound_in_any_pieces_gives_the_same_words() {
    let mut script = NOTEPAD.to_vec();
    script.extend([QUIET; 9]);
    script.extend([say(OPEN, 7), say(NO, 9), QUIET]);
    let sound = mel(&script);
    let whole = heard(&mut transducer(2), &script);
    assert_eq!(whole.0, "open the notepad. open no no");
    for frames in [1, 3, 55, 56, 57, 150] {
        let mut transducer = transducer(2);
        let mut state = transducer.open();
        for piece in sound.chunks(frames * MELS) {
            transducer.feed(&mut state, piece).unwrap();
        }
        assert!(transducer.flush(&mut state, || true).unwrap());
        assert_eq!(words(&transducer, &state), whole, "{frames} frames at a time");
    }
}

#[test]
fn half_a_frame_is_refused() {
    let mut transducer = transducer(0);
    let mut state = transducer.open();
    let refused = transducer.feed(&mut state, &vec![0.0; MELS + 1]);
    assert!(matches!(refused, Err(TransducerError::Frames(129))), "{refused:?}");
}

#[test]
fn only_tokens_reach_the_prediction_network() {
    let mut transducer = transducer(0);
    heard(&mut transducer, &NOTEPAD);
    assert_eq!(transducer.network.predicted, [OPEN, THE, NO, TE, PAD, DOT]);
}

#[test]
fn a_frame_gives_ten_tokens_at_most() {
    let mut transducer = transducer(0);
    let mut state = transducer.open();
    let mut script = [say(NO, 25); FRAMES];
    script[0] = say(OPEN, 25);
    transducer.feed(&mut state, &mel(&script)).unwrap();
    assert_eq!(MAX_SYMBOLS, 10);
    assert_eq!(state.tokens, [[OPEN; 10].as_slice(), &[NO; 15]].concat());
}

#[test]
fn the_first_of_equal_scores_wins() {
    let mut transducer = transducer(0);
    let mut state = transducer.open();
    let mut script = [QUIET; FRAMES];
    script[2] = Say { ahead: 0.0, ..say(OPEN, 1) };
    script[3] = say(OPEN, 1);
    transducer.feed(&mut state, &mel(&script)).unwrap();
    assert_eq!(state.tokens, [0]);
}

#[test]
fn a_turn_that_never_stops_writing_is_given_up() {
    let mut transducer = transducer(0);
    let mut state = transducer.open();
    let script = vec![say(NO, u16::MAX); MAX_TOKENS / MAX_SYMBOLS + 2 * FRAMES];
    let runaway = transducer.feed(&mut state, &mel(&script));
    assert!(matches!(runaway, Err(TransducerError::Runaway)), "{runaway:?}");
    assert_eq!(state.tokens.len(), 2_000);
}

#[test]
fn the_longest_turn_fits_its_event() {
    // JSON doubles a quote, and no byte that a token may hold takes more.
    let list = format!("a{} 0\n<blk> 1\n", "\"".repeat(TOKEN_MAX - 1));
    let tokens = Tokens::read(list.as_bytes()).unwrap();
    let transducer = Transducer::new(toy(0, 1, Fault::None), tokens).unwrap();
    let mut turn = transducer.open();
    turn.tokens = vec![0; MAX_TOKENS];
    let heard = transducer.heard(&turn);
    assert_eq!(heard.text.len(), MAX_TOKENS * TOKEN_MAX);
    let event = VoiceEvent::EndOfTurn {
        turn: TurnId::from_parts(1, 1),
        text: Personal::new(heard.text),
        smart_turn_pct: 100,
        silence_ms: u32::MAX,
        asr_confidence_pct: heard.confidence_pct,
        reason: TurnEndReason::MaxLength,
        source: u16::MAX,
        level_db: i16::MIN,
        frame: 0,
    };
    let frame = SpeechEventFrame { ctx: TraceCtx::default(), span: u64::MAX, event };
    Replies::stamped(0, &mut Vec::new()).event(frame).unwrap();
}

#[test]
fn no_sound_is_no_words() {
    let mut transducer = transducer(0);
    let mut state = transducer.open();
    transducer.feed(&mut state, &[]).unwrap();
    assert_eq!(words(&transducer, &state), (String::new(), 0));
    assert!(transducer.flush(&mut state, || true).unwrap());
    assert_eq!(words(&transducer, &state), (String::new(), 0));
    assert!(transducer.network.windows.is_empty(), "nothing to decode");
}

#[test]
fn an_empty_feed_after_sound_does_not_hide_it_from_the_flush() {
    let mut transducer = transducer(0);
    let mut state = transducer.open();
    transducer.feed(&mut state, &mel(&[say(DOT, 1), say(0, 1)])).unwrap();
    transducer.feed(&mut state, &[]).unwrap();
    assert!(transducer.flush(&mut state, || true).unwrap());
    assert!(!transducer.network.windows.is_empty(), "the sound was decoded");
}

#[test]
fn sound_without_a_word_is_no_words() {
    assert_eq!(heard(&mut transducer(0), &[QUIET; 9]), (String::new(), 0));
    assert_eq!(heard(&mut transducer(0), &[QUIET, say(DOT, 1)]), (String::new(), 0));
    assert_eq!(heard(&mut transducer(0), &[say(0, 1), say(8, 2)]), (String::new(), 0));
}

/// How many windows the flush of `script` encodes, and the words it gives.
fn flushed(late: usize, script: &[Say]) -> (usize, String) {
    flushed_mel(late, &mel(script))
}

fn flushed_mel(late: usize, sound: &[f32]) -> (usize, String) {
    let mut transducer = transducer(late);
    let mut state = transducer.open();
    transducer.feed(&mut state, sound).unwrap();
    let before = transducer.network.windows.len();
    assert!(transducer.flush(&mut state, || true).unwrap());
    (transducer.network.windows.len() - before, transducer.heard(&state).text)
}

#[test]
fn a_flush_runs_until_silence_alone_said_nothing_and_twice_at_most() {
    // Words up to a whole run late still come, wherever in its window the sound stops.
    for late in 0..=FRAMES {
        for waiting in 1..FRAMES {
            let mut script = vec![QUIET; waiting];
            script[waiting - 1] = say(OPEN, 1);
            let found = flushed(late, &script);
            assert_eq!(found, (2, "open".to_owned()), "{late} late, {waiting} waiting");
        }
    }
    // One mel frame is sound that waits.
    assert_eq!(flushed_mel(0, &mel(&[QUIET])[..MELS]).0, 2);
    // Where the sound ends with its window, silence alone can say nothing at once.
    let ending = |last| [QUIET, QUIET, QUIET, QUIET, QUIET, QUIET, last];
    assert_eq!(flushed(0, &ending(say(OPEN, 1))), (1, "open".to_owned()));
    assert_eq!(flushed(1, &ending(say(OPEN, 1))), (2, "open".to_owned()));
    // As many tokens as a frame can give are no quiet frame.
    assert_eq!(flushed(1, &ending(say(NO, 10))), (2, ["no"; 10].join(" ")));
    // A network that keeps writing over the silence does not keep the thread.
    let writing = [1, 2, 3, 4, 5, 6].map(|total| say(NO, total));
    assert_eq!(flushed(8, &writing), (2, "no no no no no no".to_owned()));
}

#[test]
fn a_flush_pads_with_silence_after_the_sound() {
    let mut transducer = transducer(0);
    let mut state = transducer.open();
    transducer.feed(&mut state, &mel(&[QUIET])).unwrap();
    assert!(transducer.flush(&mut state, || true).unwrap());
    let sound = (0..8_u16).map(f32::from);
    let first: Vec<f32> = std::iter::repeat_n(SILENCE, 9)
        .chain(sound)
        .chain(std::iter::repeat_n(SILENCE, 48))
        .collect();
    assert_eq!(transducer.network.windows, [first, vec![SILENCE; WINDOW]]);
}

#[test]
fn a_turn_goes_on_after_a_copy_of_it_was_flushed() {
    let (start, rest) = NOTEPAD.split_at(5);
    let whole = heard(&mut transducer(3), &NOTEPAD);

    let mut transducer = transducer(3);
    let mut state = transducer.open();
    transducer.feed(&mut state, &mel(start)).unwrap();
    let mut copy = state.clone();
    assert!(transducer.flush(&mut copy, || true).unwrap());
    assert_eq!(words(&transducer, &copy), ("open the no".to_owned(), 100));
    assert_eq!(words(&transducer, &state), (String::new(), 0));

    transducer.feed(&mut state, &mel_from(40, rest)).unwrap();
    assert!(transducer.flush(&mut state, || true).unwrap());
    assert_eq!(words(&transducer, &state), whole);
}

#[test]
fn a_flush_gives_up_between_runs_when_told_to() {
    let mut transducer = transducer(0);
    let mut state = transducer.open();
    transducer.feed(&mut state, &mel(&[QUIET])).unwrap();
    for runs in 0..2 {
        let mut asked = 0;
        let go_on = || {
            asked += 1;
            asked <= runs
        };
        transducer.network.windows.clear();
        assert!(!transducer.flush(&mut state.clone(), go_on).unwrap(), "{runs} runs");
        assert_eq!(transducer.network.windows.len(), runs);
    }
}

/// The certainty of the best of `scores`.
fn certain(scores: &[f32]) -> f64 {
    certainty(scores, scores.iter().copied().fold(f32::NEG_INFINITY, f32::max))
}

#[test]
fn certainty_runs_from_an_even_guess_to_a_sure_thing() {
    let near = |scores: &[f32], wanted: f64| {
        let found = certain(scores);
        assert!((found - wanted).abs() < 1e-6, "{found} for {scores:?}, not {wanted}");
    };
    near(&[0.0; 16], 0.0);
    near(&[SURE, 0.0, 0.0, 0.0], 1.0);
    // An even choice between k of n is 1 - ln k / ln n.
    near(&[SURE, SURE, 0.0, 0.0], 0.5);
    near(&[SURE, SURE, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], 2.0 / 3.0);
    // NeMo's `entropy_renyi_lin` with an alpha of 1/3, worked out by its own formula.
    near(&[2.0, 0.5, -1.0, 0.0, -3.0], 0.190_203_476_333_671);
}

#[test]
fn certainty_holds_for_scores_of_any_size() {
    let scores = [2.0, 0.5, -1.0, 0.0, -3.0];
    // Softmax cannot tell scores from the same scores moved, nor from its own logarithm.
    for moved in [-4000.0, 4000.0] {
        assert_eq!(certain(&scores.map(|score| score + moved)), certain(&scores));
    }
    assert_eq!(certain(&[f32::MAX, f32::MIN, f32::MIN]), 1.0);
    assert!(certain(&[f32::MIN; 3]).abs() < 1e-9);
}

#[test]
fn one_doubtful_word_makes_the_turn_doubtful() {
    let mut script = NOTEPAD;
    // "te" stands three ahead of nine others.
    script[5].ahead = 3.0;
    let (text, doubtful) = heard(&mut transducer(0), &script);
    assert_eq!(text, "open the notepad.");
    let mut scores = [0.0; 10];
    scores[0] = 3.0;
    let word = certain(&scores);
    assert!(word < 0.3, "{word}");
    assert_eq!(f64::from(doubtful), (word * 100.0).round());
}

#[test]
fn a_doubtful_full_stop_does_not_make_the_words_doubtful() {
    let mut script = NOTEPAD;
    script[7].ahead = 0.5;
    assert_eq!(heard(&mut transducer(0), &script), ("open the notepad.".to_owned(), 100));
}

#[test]
fn a_piece_the_model_has_no_letters_for_counts() {
    let lost = Say { ahead: 1.0, ..say(0, 2) };
    let (text, confidence) = heard(&mut transducer(0), &[say(OPEN, 1), lost]);
    assert_eq!(text, "open");
    assert!(confidence < 30, "{confidence}");
}

#[test]
fn pieces_join_into_words() {
    let tokens = Tokens::read(TOKENS.as_bytes()).unwrap();
    for (ids, text) in [
        (vec![], ""),
        (vec![OPEN, THE, NO, TE, PAD], "open the notepad"),
        (vec![PAD, OPEN], "pad open"),
        // A lone word mark opens a word; two make one space, and one at the end makes none.
        (vec![OPEN, 7, PAD], "open pad"),
        (vec![7, OPEN, 7, THE, 7], "open the"),
        (vec![NO, 0, TE, 8], "note"),
        (vec![OPEN, BLANK, u16::MAX, DOT], "open."),
    ] {
        assert_eq!(tokens.text(&ids), text, "{ids:?}");
    }
}

#[test]
fn a_token_list_must_be_whole() {
    for list in ["▁a 0\n<blk> 1", "▁a 0\r\n<blk> 1\r\n"] {
        assert_eq!(Tokens::read(list.as_bytes()).unwrap().text(&[0]), "a");
    }
    for (list, wrong) in [
        // Out of order, a number missing, no number, no token, a space or a control inside.
        ("▁a 1\n▁b 0\n<blk> 2\n", 1),
        ("▁a 0\n▁b 2\n<blk> 3\n", 2),
        ("▁a 0\n▁b\n<blk> 2\n", 2),
        ("▁a 0\n 1\n<blk> 2\n", 2),
        ("▁a 0\n\n<blk> 1\n", 2),
        ("▁a 0\n▁b c 1\n<blk> 2\n", 2),
        ("▁a 0\n\u{7} 1\n<blk> 2\n", 2),
        ("▁a 0\n▁b +1\n<blk> 2\n", 2),
        // The blank anywhere but at the end.
        ("▁a 0\n<blk> 1\n▁b 2\n<blk> 3\n", 2),
        ("▁a 0\n<blk> 1\n▁b 2\n", 2),
    ] {
        let refused = Tokens::read(list.as_bytes()).map(|_| ());
        assert!(
            matches!(refused, Err(TransducerError::Token { line }) if line == wrong),
            "{refused:?} for {list:?}"
        );
    }
    let long = |length| format!("{} 0\n<blk> 1\n", "a".repeat(length));
    assert!(Tokens::read(long(64).as_bytes()).is_ok());
    let refused = Tokens::read(long(65).as_bytes()).map(|_| ());
    assert!(matches!(refused, Err(TransducerError::Token { line: 1 })), "{refused:?}");
    let many = (0..70_000).fold(String::new(), |list, id| list + &format!("a{id} {id}\n"));
    for list in [b"".as_slice(), b"<blk> 0\n", "▁a 0\n▁b 1\n".as_bytes(), b"\xff 0\n<blk> 1\n"]
    {
        let refused = Tokens::read(list).map(|_| ());
        assert!(matches!(refused, Err(TransducerError::TokenList)), "{refused:?}");
    }
    let refused = Tokens::read(many.as_bytes()).map(|_| ());
    assert!(matches!(refused, Err(TransducerError::Token { line: 65_537 })), "{refused:?}");
}

#[test]
fn the_longest_token_list_loads() {
    let mut list = (0..65_535).fold(String::new(), |list, id| list + &format!("a{id} {id}\n"));
    list.push_str("<blk> 65535\n");
    let tokens = Tokens::read(list.as_bytes()).unwrap();
    let mut transducer = Transducer::new(toy(0, u16::MAX, Fault::None), tokens).unwrap();
    assert_eq!(transducer.network.predicted, [u16::MAX]);
    let mut state = transducer.open();
    transducer.feed(&mut state, &mel(&[QUIET; FRAMES])).unwrap();
    assert!(state.tokens.is_empty(), "the blank is the last of all scores");
}

/// What the export writes for the pinned model, with `changes` made to it.
fn shape(changes: &[(&str, Option<&str>)]) -> Result<Shape, TransducerError> {
    Shape::read(|key| {
        if let Some((_, value)) = changes.iter().find(|(changed, _)| *changed == key) {
            return value.map(str::to_owned);
        }
        let value = match key {
            "window_size" => "65",
            "chunk_shift" => "56",
            "subsampling_factor" | "cache_last_time_dim3" => "8",
            "feat_dim" => "128",
            "normalize_type" => "",
            "cache_last_channel_dim1" | "cache_last_time_dim1" => "24",
            "cache_last_channel_dim2" => "70",
            "cache_last_channel_dim3" | "cache_last_time_dim2" => "1024",
            "pred_rnn_layers" => "2",
            "pred_hidden" => "640",
            _ => return None,
        };
        Some(value.to_owned())
    })
}

#[test]
fn the_pinned_models_shape_is_read() {
    let pinned = Shape { attention: [24, 70, 1024], convolution: [24, 1024, 8], memory: [2, 640] };
    assert_eq!(shape(&[]).unwrap(), pinned);
    for left_out in ["normalize_type", "feat_dim"] {
        assert_eq!(shape(&[(left_out, None)]).unwrap(), pinned);
    }
    assert_eq!(shape(&[("normalize_type", Some("NA"))]).unwrap(), pinned);
}

#[test]
fn a_model_of_another_shape_is_refused() {
    for (key, value) in [
        ("window_size", Some("121")),
        ("window_size", None),
        ("chunk_shift", Some("112")),
        ("subsampling_factor", Some("4")),
        ("feat_dim", Some("80")),
        ("normalize_type", Some("per_feature")),
        ("cache_last_channel_dim1", Some("0")),
        ("cache_last_channel_dim1", Some("23")),
        ("cache_last_channel_dim2", Some("0")),
        ("cache_last_channel_dim2", Some("-1")),
        ("cache_last_channel_dim2", Some("4096")),
        ("cache_last_channel_dim2", Some("18446744073709551615")),
        ("cache_last_channel_dim3", Some("512")),
        ("cache_last_time_dim1", Some("many")),
        ("cache_last_time_dim3", None),
        ("cache_last_time_dim3", Some("4097")),
        ("pred_rnn_layers", Some("")),
        ("pred_hidden", Some("99999999")),
        ("pred_hidden", Some("4194304")),
    ] {
        let refused = shape(&[(key, value)]);
        assert!(
            matches!(&refused, Err(TransducerError::Metadata { .. })),
            "{refused:?} for {key} {value:?}"
        );
    }
    // The most values one cache can have, 4 Mi, and one more.
    let attention = |frames, width| {
        shape(&[
            ("cache_last_channel_dim1", Some("1")),
            ("cache_last_channel_dim2", Some(frames)),
            ("cache_last_channel_dim3", Some(width)),
            ("cache_last_time_dim1", Some("1")),
            ("cache_last_time_dim2", Some(width)),
            ("cache_last_time_dim3", Some("1")),
        ])
    };
    assert_eq!(attention("4", "1048576").unwrap().attention, [1, 4, 1_048_576]);
    let refused = attention("5", "838861");
    assert!(matches!(&refused, Err(TransducerError::Metadata { .. })), "{refused:?}");
    // Sizes that each pass, but make 2^64 values together, which a usize counts as none.
    let (large, small) = (Some("4194304"), Some("1048576"));
    let refused = shape(&[
        ("cache_last_channel_dim1", large),
        ("cache_last_channel_dim2", large),
        ("cache_last_channel_dim3", small),
        ("cache_last_time_dim1", large),
        ("cache_last_time_dim2", small),
        ("cache_last_time_dim3", large),
    ]);
    assert!(matches!(&refused, Err(TransducerError::Metadata { .. })), "{refused:?}");
}

#[test]
fn a_network_that_does_not_fit_is_refused_at_load() {
    let load = |fault| load(0, fault).map(|_| ());
    assert!(load(Fault::None).is_ok());
    let broken = load(Fault::Broken);
    assert!(matches!(broken, Err(TransducerError::Failed(_))), "{broken:?}");
    let uneven = load(Fault::Encoder(1));
    assert!(matches!(uneven, Err(TransducerError::Size { found: 22, .. })), "{uneven:?}");
    let empty = load(Fault::Empty);
    assert!(matches!(empty, Err(TransducerError::Size { found: 0, .. })), "{empty:?}");
    let scores = load(Fault::Joiner);
    assert!(matches!(scores, Err(TransducerError::Size { found: 11, .. })), "{scores:?}");
    for score in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let refused = load(Fault::Score(score));
        assert!(matches!(refused, Err(TransducerError::NotScores)), "{refused:?} for {score}");
    }
}

#[test]
fn a_network_that_goes_wrong_later_ends_the_run() {
    let sound = mel(&[QUIET; FRAMES]);
    // Loading was the first run.
    let mut wider = load(0, Fault::Wider(2)).unwrap();
    let mut state = wider.open();
    let refused = wider.feed(&mut state, &sound);
    assert!(matches!(refused, Err(TransducerError::Size { found: 28, .. })), "{refused:?}");

    let mut later = transducer(0);
    later.network.fault = Fault::Score(f32::INFINITY);
    let mut state = later.open();
    let refused = later.feed(&mut state, &sound);
    assert!(matches!(refused, Err(TransducerError::NotScores)), "{refused:?}");
}
