//! The streaming greedy search of the speech recognizer (BUILD.md section 2.8's recognizer row):
//! from log-mel frames to words with a confidence, over the three networks of a cache-aware
//! transducer, Nemotron speech streaming 0.6B at 560 ms.
//!
//! **Windows.** The encoder takes [`WINDOW`] mel frames: [`CACHED`] it has already seen and
//! [`SHIFT`] new ones. It makes one encoder frame of every [`SUBSAMPLING`], and the exported graph
//! always drops the two that the old frames make, so a run gives [`FRAMES`]. A turn has no old
//! frames when it starts. They are silence here, as `NeMo` pads (`pad_and_drop_preencoded`), so
//! the first 80 ms of a word have an encoder frame of their own.
//!
//! **Search.** On every encoder frame the joiner scores all tokens and the best one is taken,
//! until it is the blank or [`MAX_SYMBOLS`] were written. The blank is the last token. It starts
//! the prediction network at the start of a turn and never reaches it again.
//!
//! **Confidence.** A turn is as certain as its least certain word. How certain a token is comes
//! from all the scores it won against, not from its own probability: one minus the Rényi entropy
//! of order 1/3, divided by that of an even guess. A transducer gives its mistakes a high
//! probability too: on `LibriSpeech`, NVIDIA told wrong words from right ones about twice as well
//! by this order and the minimum as by probabilities (docs/wp/WP4-voice.md has the numbers). A
//! mean of any kind also hides the one wrong word of a short command among the right ones.
//! Punctuation does not count. The percent ranks turns and is no probability, so a threshold on
//! it has to be measured with the model it is for. Words the model left out leave no trace in it.
//!
//! **The end.** [`Transducer::flush`] decodes a turn to its end over silence. At a pause that is
//! done on a copy, so the turn can go on as if nothing had happened. A word can come out some
//! frames after its sound, so a flush ends when a run of silence alone gave nothing, after two
//! runs at most. The real model writes some words later still: `nemotron` measured how late,
//! and its flush decodes the runs of silence they need before this one.
//!
//! **Trust.** A model file is checked before a turn runs on it: [`Shape::read`] and
//! [`Tokens::read`] refuse what does not fit, and [`Transducer::new`] runs all three networks
//! once. After that every run's sizes and scores are checked again, and a turn's memory has a
//! maximum.
//!
//! **Prior art.** The search and its constants are those of NVIDIA `NeMo`
//! ([rnnt_greedy_decoding.py](https://github.com/NVIDIA-NeMo/NeMo/blob/8e1deee609bf5cbf59f993c51c7d15378ec9d5f9/nemo/collections/asr/parts/submodules/rnnt_greedy_decoding.py))
//! and sherpa-onnx
//! ([its NeMo greedy search](https://github.com/k2-fsa/sherpa-onnx/blob/bf08db5e635a17e2b16fb44fddc115a0c7b87dff/sherpa-onnx/csrc/online-transducer-greedy-search-nemo-decoder.cc)),
//! whose export made the graphs. The silent start, the end on a copy and the confidence differ
//! from sherpa-onnx's; docs/wp/WP4-voice.md says how and why, with the rest of what was read.

#![cfg_attr(not(test), expect(dead_code, reason = "the recognizer's networks run in it next"))]

use crate::listen::Heard;

/// The mel bands of a frame.
pub(crate) const MELS: usize = 128;

/// The new mel frames of a run, 560 ms.
pub(crate) const SHIFT: usize = 56;

/// The mel frames before them that a run sees again.
pub(crate) const CACHED: usize = 9;

/// The mel frames of a run.
pub(crate) const WINDOW: usize = CACHED + SHIFT;

/// The mel frames behind one encoder frame.
const SUBSAMPLING: usize = 8;

/// The encoder frames of a run, 80 ms each.
pub(crate) const FRAMES: usize = SHIFT / SUBSAMPLING;

/// The most tokens one encoder frame gives, the model's own setting (`max_symbols_per_step`).
const MAX_SYMBOLS: usize = 10;

/// The most tokens of a turn: at two a word, 500 words a minute for 120 s, the longest a turn gets
/// ([`LONGEST_MS`](crate::turn::LONGEST_MS)). More is a model that has lost its way. So many of the
/// longest tokens still fit the event that ends a turn, at most 256 KiB of JSON, where a quote
/// takes two bytes.
const MAX_TOKENS: usize = 2_000;

/// The longest token in bytes: `SentencePiece` makes pieces of at most 16 characters unless told
/// otherwise, and a character takes 4 bytes at most.
const TOKEN_MAX: usize = 64;

/// The most values in one cache, over twice what the pinned model's largest one holds.
const MAX_CACHE: usize = 4 << 20;

/// What the log-mel makes of no sound at all: the logarithm of its guard, 2^-24.
const SILENCE: f32 = -24.0 * std::f32::consts::LN_2;

/// The most encoder runs of a flush: one for the sound that waits, one for its late words, which
/// then have at least [`FRAMES`] encoder frames of silence, 560 ms, to come out in.
const FLUSH_RUNS: usize = 2;

/// The order of the entropy: of the three NVIDIA compared, the one that finds most wrong words.
const ORDER: f64 = 1.0 / 3.0;

/// The token that ends every token list.
const BLANK: &str = "<blk>";

/// The token for a character the model has no piece for.
const UNKNOWN: &str = "<unk>";

/// `SentencePiece`'s mark for the space before a word.
const WORD_MARK: char = '\u{2581}';

/// Why there are no words.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TransducerError {
    #[error("the encoder's `{key}` is {found:?}, not {wanted}")]
    Metadata { key: &'static str, found: Option<String>, wanted: String },
    #[error("line {line} of the token list is not the next token and its number")]
    Token { line: usize },
    #[error("the token list is not text that ends with {BLANK}")]
    TokenList,
    #[error("the {network} gave {found} values, not {wanted}")]
    Size { network: &'static str, found: usize, wanted: usize },
    #[error("the joiner gave a score that is not a number")]
    NotScores,
    #[error("{0} values are not whole mel frames")]
    Frames(usize),
    #[error("the recognizer wrote over {MAX_TOKENS} tokens in one turn")]
    Runaway,
    #[error("the recognizer's model failed: {0}")]
    Failed(String),
}

/// The three networks. Their arrays are laid out as the exported graphs have them, so what runs
/// the graphs only copies.
pub(crate) trait Network {
    /// The encoder's caches after the runs so far.
    type Caches: Clone;
    /// The prediction network's output and its own state after the tokens so far.
    type Memory: Clone;

    /// The caches a turn starts with.
    fn caches(&self) -> Self::Caches;

    /// The memory before any token.
    fn memory(&self) -> Self::Memory;

    /// Encodes one window, [`MELS`] rows of [`WINDOW`] values, all of them valid. Gives a row of
    /// [`FRAMES`] values for each value of an encoder frame. After an error the caches may hold
    /// anything.
    fn encode(
        &mut self,
        window: &[f32],
        caches: &mut Self::Caches,
    ) -> Result<Vec<f32>, TransducerError>;

    /// Takes the next token.
    fn predict(&mut self, token: u16, memory: &mut Self::Memory) -> Result<(), TransducerError>;

    /// Scores every token after one encoder frame. Logits and their logarithmic softmax, which
    /// `NeMo`'s joiner may give instead, do equally well.
    fn join(&mut self, frame: &[f32], memory: &Self::Memory) -> Result<Vec<f32>, TransducerError>;
}

/// The sizes of a model's caches, once its metadata has shown that it is one this loop fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shape {
    /// The attention's cache: layers, encoder frames, width.
    pub(crate) attention: [usize; 3],
    /// The convolutions' cache: layers, width, encoder frames.
    pub(crate) convolution: [usize; 3],
    /// Each of the prediction network's two states: layers, width.
    pub(crate) memory: [usize; 2],
}

impl Shape {
    /// Reads the encoder's metadata through `value`, under the keys sherpa-onnx's export writes.
    ///
    /// # Errors
    ///
    /// When the model takes other windows or normalised features, or its caches do not fit
    /// together or are larger than any this loop is for.
    pub(crate) fn read(value: impl Fn(&str) -> Option<String>) -> Result<Self, TransducerError> {
        let wrong =
            |key, wanted: String| TransducerError::Metadata { key, found: value(key), wanted };
        let size = |key| {
            let size = value(key).and_then(|size| size.parse::<usize>().ok());
            size.filter(|size| (1..=MAX_CACHE).contains(size))
                .ok_or_else(|| wrong(key, format!("a size up to {MAX_CACHE}")))
        };
        let exactly = |key, wanted: usize| {
            if size(key)? == wanted { Ok(()) } else { Err(wrong(key, wanted.to_string())) }
        };
        exactly("window_size", WINDOW)?;
        exactly("chunk_shift", SHIFT)?;
        exactly("subsampling_factor", SUBSAMPLING)?;
        // sherpa-onnx does not read the mel bands here but from the graph's input.
        if value("feat_dim").is_some() {
            exactly("feat_dim", MELS)?;
        }
        if value("normalize_type").is_some_and(|kind| !matches!(kind.as_str(), "" | "NA")) {
            return Err(wrong("normalize_type", "empty".to_owned()));
        }

        let attention = [
            size("cache_last_channel_dim1")?,
            size("cache_last_channel_dim2")?,
            size("cache_last_channel_dim3")?,
        ];
        let [layers, _, width] = attention;
        exactly("cache_last_time_dim1", layers)?;
        exactly("cache_last_time_dim2", width)?;
        let convolution = [layers, width, size("cache_last_time_dim3")?];
        let memory = [size("pred_rnn_layers")?, size("pred_hidden")?];
        for (key, sizes) in [
            ("cache_last_channel_dim2", attention.as_slice()),
            ("cache_last_time_dim3", &convolution),
            ("pred_hidden", &memory),
        ] {
            let values = sizes.iter().try_fold(1_usize, |values, size| values.checked_mul(*size));
            if values.is_none_or(|values| values > MAX_CACHE) {
                return Err(wrong(key, format!("a cache of at most {MAX_CACHE} values")));
            }
        }
        Ok(Self { attention, convolution, memory })
    }
}

/// One token's part of the text.
struct Piece {
    /// What it writes, with [`WORD_MARK`] for the space before a word; empty for a special token.
    text: Box<str>,
    /// Whether it is part of a word, rather than punctuation or a mark.
    word: bool,
}

/// The model's tokens in the order of their numbers, without the blank at the end.
pub(crate) struct Tokens(Box<[Piece]>);

impl Tokens {
    /// Reads a `tokens.txt` as sherpa-onnx's export writes it: a token, a space and its number on
    /// each line, counted from 0, with the blank last.
    ///
    /// # Errors
    ///
    /// When it is anything else. sherpa-onnx takes the lines in any order, and a line with a
    /// number alone as a space; this export writes neither.
    pub(crate) fn read(file: &[u8]) -> Result<Self, TransducerError> {
        let list = str::from_utf8(file).map_err(|_| TransducerError::TokenList)?;
        let mut pieces = Vec::new();
        let mut ended = false;
        for (id, line) in list.lines().enumerate() {
            if ended {
                // The line before this one is a blank with tokens after it.
                return Err(TransducerError::Token { line: id });
            }
            let token = line.rsplit_once(' ').and_then(|(token, number)| {
                let next = u16::try_from(id).is_ok() && number == id.to_string();
                let sized = (1..=TOKEN_MAX).contains(&token.len());
                let clean = !token.contains(|c: char| c == ' ' || c.is_control());
                (next && sized && clean).then_some(token)
            });
            let token = token.ok_or(TransducerError::Token { line: id + 1 })?;
            if token == BLANK {
                ended = true;
                continue;
            }
            let special = token.len() > 2 && token.starts_with('<') && token.ends_with('>');
            let text = if special { "" } else { token };
            let word = token == UNKNOWN || text.contains(char::is_alphanumeric);
            pieces.push(Piece { text: text.into(), word });
        }
        if !ended || pieces.is_empty() {
            return Err(TransducerError::TokenList);
        }
        Ok(Self(pieces.into_boxed_slice()))
    }

    fn get(&self, token: u16) -> Option<&Piece> {
        self.0.get(usize::from(token))
    }

    /// The words `tokens` spell, one space between them.
    fn text(&self, tokens: &[u16]) -> String {
        let mut text = String::new();
        for piece in tokens.iter().filter_map(|&token| self.get(token)) {
            for character in piece.text.chars() {
                if character != WORD_MARK {
                    text.push(character);
                } else if !text.is_empty() && !text.ends_with(' ') {
                    text.push(' ');
                }
            }
        }
        text.truncate(text.trim_end_matches(' ').len());
        text
    }
}

/// One turn: what the networks carry on from, the sound that waits and the words so far. Most of
/// it is the encoder's caches, 7.7 MB for the pinned model. After an error it is of no more use.
#[derive(Clone)]
pub(crate) struct State<C, M> {
    caches: C,
    memory: M,
    /// The last [`CACHED`] mel frames encoded, then those that wait, frame by frame. Never a
    /// whole [`WINDOW`] between calls.
    mel: Vec<f32>,
    /// Whether it has had any sound.
    begun: bool,
    tokens: Vec<u16>,
    /// The certainty of the least certain part of a word so far.
    certainty: f64,
}

/// The turn a network's loop works on.
pub(crate) type Turn<N> = State<<N as Network>::Caches, <N as Network>::Memory>;

/// The search over one model, shared by every turn.
pub(crate) struct Transducer<N: Network> {
    network: N,
    tokens: Tokens,
    /// The prediction network's memory after the blank that starts every turn.
    start: N::Memory,
    /// The values of one run of the encoder.
    encoded: usize,
}

impl<N: Network> Transducer<N> {
    /// The search over `network`, which writes `tokens`.
    ///
    /// # Errors
    ///
    /// When one of the three networks does not run, or gives another size than the loop takes.
    pub(crate) fn new(mut network: N, tokens: Tokens) -> Result<Self, TransducerError> {
        let mut start = network.memory();
        network.predict(blank(&tokens), &mut start)?;
        let silence = vec![SILENCE; MELS * WINDOW];
        let encoded = network.encode(&silence, &mut network.caches())?.len();
        if encoded == 0 || !encoded.is_multiple_of(FRAMES) {
            let wanted = encoded.next_multiple_of(FRAMES).max(FRAMES);
            return Err(TransducerError::Size { network: "encoder", found: encoded, wanted });
        }
        let mut transducer = Self { network, tokens, start, encoded };
        transducer.best(&vec![0.0; encoded / FRAMES], &transducer.start.clone())?;
        Ok(transducer)
    }

    /// A new turn.
    pub(crate) fn open(&self) -> Turn<N> {
        State {
            caches: self.network.caches(),
            memory: self.start.clone(),
            mel: vec![SILENCE; CACHED * MELS],
            begun: false,
            tokens: Vec::new(),
            certainty: 1.0,
        }
    }

    /// Takes the next `frames` of the turn's log-mel, each [`MELS`] values, and decodes every
    /// window they fill.
    ///
    /// # Errors
    ///
    /// When a network fails, or writes without end; the turn is then lost.
    pub(crate) fn feed(
        &mut self,
        turn: &mut Turn<N>,
        frames: &[f32],
    ) -> Result<(), TransducerError> {
        if !frames.len().is_multiple_of(MELS) {
            return Err(TransducerError::Frames(frames.len()));
        }
        turn.begun |= !frames.is_empty();
        let mut rest = frames;
        while !rest.is_empty() {
            let room = (WINDOW * MELS).saturating_sub(turn.mel.len());
            let (now, later) = rest.split_at_checked(room).unwrap_or((rest, &[]));
            turn.mel.extend_from_slice(now);
            rest = later;
            if now.len() == room {
                self.run(turn)?;
            }
        }
        Ok(())
    }

    /// Decodes `turn` to its end, with silence after its sound, and says whether it got there.
    /// `go_on` is asked before each encoder run; after a no the words are not whole. No sound may
    /// follow either way, so a turn that may go on is flushed on a copy.
    ///
    /// # Errors
    ///
    /// When a network fails, or writes without end.
    pub(crate) fn flush(
        &mut self,
        turn: &mut Turn<N>,
        mut go_on: impl FnMut() -> bool,
    ) -> Result<bool, TransducerError> {
        if !turn.begun {
            return Ok(true);
        }
        for _ in 0..FLUSH_RUNS {
            if !go_on() {
                return Ok(false);
            }
            let silence = turn.mel.len() == CACHED * MELS;
            let written = turn.tokens.len();
            turn.mel.resize(WINDOW * MELS, SILENCE);
            self.run(turn)?;
            if silence && turn.tokens.len() == written {
                break;
            }
        }
        Ok(true)
    }

    /// The words so far. Without a letter or a digit there are none, and the confidence is 0.
    pub(crate) fn heard(&self, turn: &Turn<N>) -> Heard {
        let text = self.tokens.text(&turn.tokens);
        if text.contains(char::is_alphanumeric) {
            Heard { text, confidence_pct: percent(turn.certainty) }
        } else {
            Heard { text: String::new(), confidence_pct: 0 }
        }
    }

    /// Decodes the window that `turn` holds.
    fn run(&mut self, turn: &mut Turn<N>) -> Result<(), TransducerError> {
        let window = turned(&turn.mel, MELS);
        turn.mel.drain(..SHIFT * MELS);
        let encoded = self.network.encode(&window, &mut turn.caches)?;
        if encoded.len() != self.encoded {
            let (found, wanted) = (encoded.len(), self.encoded);
            return Err(TransducerError::Size { network: "encoder", found, wanted });
        }
        for frame in turned(&encoded, FRAMES).chunks(self.encoded / FRAMES) {
            self.search(frame, turn)?;
        }
        Ok(())
    }

    /// Writes the tokens of one encoder frame.
    fn search(&mut self, frame: &[f32], turn: &mut Turn<N>) -> Result<(), TransducerError> {
        for _ in 0..MAX_SYMBOLS {
            let (token, scores, score) = self.best(frame, &turn.memory)?;
            let Some(piece) = self.tokens.get(token) else {
                return Ok(());
            };
            if turn.tokens.len() == MAX_TOKENS {
                return Err(TransducerError::Runaway);
            }
            if piece.word {
                turn.certainty = turn.certainty.min(certainty(&scores, score));
            }
            turn.tokens.push(token);
            self.network.predict(token, &mut turn.memory)?;
        }
        Ok(())
    }

    /// The token with the highest score, the first of equals, then all scores and its own.
    fn best(
        &mut self,
        frame: &[f32],
        memory: &N::Memory,
    ) -> Result<(u16, Vec<f32>, f32), TransducerError> {
        let scores = self.network.join(frame, memory)?;
        let (found, wanted) = (scores.len(), self.tokens.0.len() + 1);
        if found != wanted {
            return Err(TransducerError::Size { network: "joiner", found, wanted });
        }
        // Among scores that are not numbers there is no highest.
        if !scores.iter().all(|score| score.is_finite()) {
            return Err(TransducerError::NotScores);
        }
        let mut best = (0, f32::MIN);
        for (token, &score) in (0..=u16::MAX).zip(&scores) {
            if score > best.1 {
                best = (token, score);
            }
        }
        Ok((best.0, scores, best.1))
    }
}

/// The blank's number: the one after the last token that writes something.
fn blank(tokens: &Tokens) -> u16 {
    u16::try_from(tokens.0.len()).unwrap_or(u16::MAX)
}

/// `values`, rows of `width`, with rows and columns changed over.
fn turned(values: &[f32], width: usize) -> Vec<f32> {
    let columns = (0..width).map(|column| values.iter().skip(column).step_by(width));
    columns.flatten().copied().collect()
}

/// How certain a choice of the highest of `scores`, `best`, is: 1 when no other comes near it and
/// 0 when all are equal. This is `entropy_renyi_lin` in `NeMo`'s `asr_confidence_utils.py`.
///
/// The scores are taken from the highest before the exponential, so none can overflow and at
/// least one term of each sum is 1: whatever the scores are, the logarithms are of numbers from 1
/// up. The sums are in f64, where a thousand small shares are not lost beside a large one.
fn certainty(scores: &[f32], best: f32) -> f64 {
    let (mut choices, mut whole, mut spread) = (0.0_f64, 0.0_f64, 0.0_f64);
    for &score in scores {
        let below = f64::from(score) - f64::from(best);
        choices += 1.0;
        whole += below.exp();
        spread += (ORDER * below).exp();
    }
    // ln of the sum of p^ORDER, where p is each score's share of the whole.
    let entropy = (spread.ln() - ORDER * whole.ln()) / (1.0 - ORDER);
    (1.0 - entropy / choices.ln()).clamp(0.0, 1.0)
}

/// A share of 1 in whole percent.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0 to 100, which a u8 holds"
)]
fn percent(share: f64) -> u8 {
    (share * 100.0).round().clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests;
