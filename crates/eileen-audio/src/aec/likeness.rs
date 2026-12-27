//! Whether what the microphone hears is an echo of the reference at all.
//!
//! AEC3 takes a voice over the reference for its echo until it has found that there is none, as
//! with headphones, which takes it 2 to 3 s, and again when two voices at once look like an echo
//! to it. [`Likeness`] tells the two apart sooner, by their waves. An echo has the reference's
//! wave, some time later: the signs of the two agree far more often than by chance at one lag, or
//! far less often if the microphone turns the wave over. A voice of its own does neither at any.
//! Signs need no scale, and the differences taken first leave out what any two voices share,
//! their pitch and their loud low end, and most of a room's hiss.
//!
//! It looks every 100 ms while the microphone is loud, at the last 300 ms and every lag up to
//! 500 ms, as far as AEC3 looks. A look that finds nothing where there is an echo, or an echo
//! where there is none, is not rare: a noisy room hides one, and two voices are alike by chance
//! for a syllable. So a sure look counts at once, and so does one that finds an echo where the
//! room's was before; the others count only a few in a row, and for a moment. And AEC3 is passed
//! by only for a sound that is loud beside a reference loud enough to compare, which a faint echo
//! is not.
//!
//! While the microphone stays quiet as the reference sounds, there is nothing to compare and no
//! echo either. And somebody who was talking before the reference first sounded goes on.
//!
//! The microphone comes without its steady noise, which would hide an echo.
//!
//! What this gets wrong ends by itself. After a change from speakers to headphones it still takes
//! the user's voice for an echo for 1 to 3 s of loud sound, and after one to speakers it lets the
//! first 0.4 s of the echo by.
//!
//! A look at one lag is 75 words, and one at all of them 1 to 2 ms. The latter comes when the
//! last echo's lag shows none, so at most ten times a second: while the user talks over a
//! reference that the microphone does not hear, and when an echo is new.
//!
//! The sign correlation is an old one ("polarity coincidence": Wolff, Thomas and Williams, 1962);
//! WebRTC's delay estimator for phones compares bits the same way, of spectra and not of samples.
//! docs/wp/WP4-voice.md has the measurements behind the constants.

use std::cmp::Ordering;

use super::{CHUNK, SILENT_MEAN_SQUARE};

/// Samples compared: 300 ms.
const WINDOW: usize = 30 * CHUNK;

/// The longest lag looked at: 500 ms.
const REACH: usize = 50 * CHUNK;

/// The bits of the chunks in [`WINDOW`], the newest lowest.
const NEWEST: u32 = (1 << (WINDOW / CHUNK)) - 1;

/// Chunks in [`REACH`].
const REACH_CHUNKS: usize = 50;

/// Bits in a word.
const WORD: usize = 64;

/// How far from half the signs that agree must be for an echo at any lag: 6 of 100.
const LIKE: u32 = 288;

/// The same at the lag of the last echo, where there is little room for chance: 3.5 of 100.
const LIKE_AGAIN: u32 = 168;

/// Two voices are never this much alike: 10 of 100.
const SURE: u32 = 480;

/// A reference whose loudest chunk within reach is under this mean square (-35 dBFS) shows
/// nothing: its echo could hide in the room's noise.
const LOUD_REFERENCE: f32 = 3e-4;

/// The microphone is quiet under this part of the reference's loudest chunk (-30 dB).
const QUIET: f32 = 1e-3;

/// A sound over this part of it (-20 dB) may be a voice in the room; under it, AEC3 keeps
/// what little echo there is out.
const VOICE: f32 = 1e-2;

/// Sounding chunks in a row with a quiet microphone that show there is no echo: 500 ms, so that
/// one of any lag would have come.
const SHOWN_CHUNKS: u32 = 50;

/// The same once an echo was found: 2 s, since a small speaker plays some words' low sounds too
/// quietly to hear.
const SHOWN_AGAIN_CHUNKS: u32 = 200;

/// Loud chunks among the window's 30 that make a look worth it.
const LOUD_CHUNKS: u32 = 20;

/// Chunks between two looks.
const LOOK_CHUNKS: u32 = 10;

/// Looks in a row that must find an echo at one lag once there was none, if none of them is sure
/// of it, and one more until it is as good as sure: two voices are alike by chance for a syllable.
const FOUND_LOOKS: u32 = 3;

/// Looks in a row without an echo that rule one out while none was found yet, since a noisy room
/// hides an echo from some.
const NEW_LOOKS: u32 = 3;

/// The same once one was found: a second of them.
const RULED_OUT_LOOKS: u32 = 10;

/// Samples by which the lag of one echo may differ from look to look: 2 ms, a room's first
/// reflections.
const SAME_LAG: usize = 32;

/// Chunks for which a voice goes on after its last loud one: 300 ms, past a word's quiet end.
const VOICE_CHUNKS: u32 = 30;

/// A microphone chunk of at least this mean square may hold the user's voice: -40 dBFS, the energy
/// detector's least level of speech.
const SPEECH: f32 = 1e-4;

/// Such chunks among the last 30 before the reference first sounds that are somebody talking, and
/// no click: 50 ms.
const TALKING_CHUNKS: u32 = 5;

/// See the module doc.
pub(super) struct Likeness {
    /// The signs of the last samples' second differences, oldest first.
    mic: Signs<WINDOW>,
    reference: Signs<{ REACH + WINDOW }>,
    /// The reference's last chunks' energies, oldest overwritten first.
    energies: [f32; REACH_CHUNKS],
    next: usize,
    /// One bit for each of the last chunks, the newest lowest: the microphone was not quiet.
    loud: u32,
    /// One bit for each chunk before the reference first sounded: the microphone was as loud as
    /// speech. `None` since then.
    before: Option<u32>,
    /// Sounding chunks in a row in which the microphone was quiet.
    row: u32,
    /// Chunks until the next look.
    wait: u32,
    /// The lag at which a look last found one.
    lag: usize,
    /// Looks in a row that found an echo there.
    found: u32,
    /// The lag of the last echo that was sure, the room's: one found there again is that one, and
    /// two voices are hardly ever alike by chance at the same lag.
    known: Option<usize>,
    /// Looks without an echo still needed to rule one out: 0 while there is none.
    doubt: u32,
    /// Chunks for which the voice still goes on.
    voice: u32,
}

impl Likeness {
    pub(super) const fn new() -> Self {
        Self {
            // Silence at the microphone is then like nothing, the reference's silence least of all.
            mic: Signs::new(true),
            reference: Signs::new(false),
            energies: [0.0; REACH_CHUNKS],
            next: 0,
            loud: 0,
            before: Some(0),
            row: 0,
            wait: 0,
            lag: 0,
            found: 0,
            known: None,
            doubt: NEW_LOOKS,
            voice: 0,
        }
    }

    /// Takes one chunk of the microphone and of the reference, with the mean squares of both, the
    /// microphone's without its steady noise, and says whether the microphone's sound is a voice
    /// and no echo.
    pub(super) fn update(
        &mut self,
        (mic, mic_energy): (&[f32; CHUNK], f32),
        (reference, energy): (&[f32; CHUNK], f32),
    ) -> bool {
        self.mic.push(mic);
        self.reference.push(reference);
        if let Some(slot) = self.energies.get_mut(self.next) {
            *slot = energy;
        }
        self.next = (self.next + 1) % REACH_CHUNKS;
        let loudest = self.energies.iter().copied().fold(0.0, f32::max);
        let quiet = mic_energy < QUIET * loudest;
        self.loud = (self.loud << 1) | u32::from(!quiet && loudest >= LOUD_REFERENCE);
        self.wait = self.wait.saturating_sub(1);
        if let Some(before) = self.before {
            // Somebody who was talking before the reference first sounded goes on: until a look
            // finds an echo, their words matter more than one under them.
            if energy < SILENT_MEAN_SQUARE {
                self.before = Some((before << 1) | u32::from(mic_energy >= SPEECH));
            } else {
                self.before = None;
                if (before & NEWEST).count_ones() >= TALKING_CHUNKS {
                    self.doubt = 0;
                    self.voice = VOICE_CHUNKS;
                }
            }
        }
        if loudest >= LOUD_REFERENCE {
            if !quiet {
                self.row = 0;
            } else if energy >= SILENT_MEAN_SQUARE {
                self.row = self.row.saturating_add(1);
            }
            let window = self.loud & NEWEST;
            let shown = if self.doubt > NEW_LOOKS { SHOWN_AGAIN_CHUNKS } else { SHOWN_CHUNKS };
            if self.row >= shown {
                self.doubt = 0;
            } else if self.wait == 0 && window.count_ones() >= LOUD_CHUNKS {
                self.wait = LOOK_CHUNKS;
                self.take(self.look());
            }
        }
        self.voice = if self.doubt > 0 {
            0
        } else if loudest >= LOUD_REFERENCE && mic_energy >= VOICE * loudest {
            VOICE_CHUNKS
        } else {
            self.voice.saturating_sub(1)
        };
        self.voice > 0
    }

    /// Takes what a look found: the lag and how much is alike there.
    const fn take(&mut self, echo: Option<(usize, u32)>) {
        let Some((lag, alike)) = echo else {
            self.found = 0;
            self.doubt = self.doubt.saturating_sub(1);
            return;
        };
        let same = lag.abs_diff(self.lag) <= SAME_LAG;
        let again = match self.known {
            Some(known) => lag.abs_diff(known) <= SAME_LAG,
            None => false,
        };
        self.found = if same { self.found.saturating_add(1) } else { 1 };
        self.lag = lag;
        if again || alike >= SURE || self.found > FOUND_LOOKS {
            self.known = Some(lag);
            self.doubt = RULED_OUT_LOOKS;
        } else if self.doubt > NEW_LOOKS {
            self.doubt = RULED_OUT_LOOKS;
        } else if self.doubt > 0 || self.found == FOUND_LOOKS {
            // The looks overlap, so one syllable that is alike by chance can fill this many: this
            // echo is gone again after a few looks without it.
            self.doubt = NEW_LOOKS;
        }
    }

    /// Where the window's signs are most like the reference's, if they are enough for an echo:
    /// near the lag of the last one, or else anywhere.
    fn look(&self) -> Option<(usize, u32)> {
        let mic: [u64; WINDOW / WORD] = self.mic.words();
        let reference: [u64; (REACH + WINDOW) / WORD] = self.reference.words();
        let half = u32::try_from(WINDOW / 2).unwrap_or(u32::MAX);
        let alike = |lag: usize| {
            let from = REACH - lag;
            let (word, bit) = (from / WORD, from % WORD);
            let later = reference.iter().skip(word + 1).copied().chain(std::iter::once(0));
            let differing: u32 = mic
                .iter()
                .zip(reference.iter().skip(word).zip(later))
                .map(|(mic, (low, high))| {
                    let shifted = (low >> bit) | (high << 1 << (WORD - 1 - bit));
                    (mic ^ shifted).count_ones()
                })
                .sum();
            (lag, differing.abs_diff(half))
        };
        let last = self.known.unwrap_or(self.lag);
        let near = last.saturating_sub(SAME_LAG)..=(last + SAME_LAG).min(REACH);
        let most = |lags: std::ops::RangeInclusive<usize>, least: u32| {
            lags.map(alike).max_by_key(|(_, alike)| *alike).filter(|(_, alike)| *alike >= least)
        };
        most(near, if self.doubt > NEW_LOOKS { LIKE_AGAIN } else { LIKE })
            .or_else(|| most(0..=REACH, LIKE))
    }
}

impl std::fmt::Debug for Likeness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Likeness")
            .field("doubt", &self.doubt)
            .field("lag", &self.lag)
            .field("voice", &self.voice)
            .finish_non_exhaustive()
    }
}

/// The signs of the last `N` samples' second differences two samples apart, oldest first.
struct Signs<const N: usize> {
    last: [bool; N],
    /// The last two samples and their differences, the older ones first.
    samples: [f32; 2],
    differences: [f32; 2],
    /// The sign a sample gets that has none, as in digital silence, and whether the next such
    /// sample gets the other one.
    even: bool,
    alternate: bool,
}

impl<const N: usize> Signs<N> {
    const fn new(alternate: bool) -> Self {
        Self { last: [false; N], samples: [0.0; 2], differences: [0.0; 2], even: false, alternate }
    }

    fn push(&mut self, chunk: &[f32; CHUNK]) {
        self.last.rotate_left(CHUNK);
        for (sign, sample) in self.last.iter_mut().skip(N - CHUNK).zip(chunk) {
            let ([before, after], [older, newer]) = (self.samples, self.differences);
            let difference = sample - before;
            self.even ^= self.alternate;
            *sign = match difference.total_cmp(&older) {
                Ordering::Greater => true,
                Ordering::Equal => self.even,
                Ordering::Less => false,
            };
            self.samples = [after, *sample];
            self.differences = [newer, difference];
        }
    }

    /// The signs as bits, the oldest lowest in the first word.
    fn words<const W: usize>(&self) -> [u64; W] {
        let mut words = [0; W];
        for (word, signs) in words.iter_mut().zip(self.last.as_chunks::<WORD>().0) {
            *word = signs.iter().rev().fold(0, |bits: u64, sign| (bits << 1) | u64::from(*sign));
        }
        words
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aec::mean_square;
    use crate::aec::tests::{command, eileen};

    const RATE: usize = 16_000;

    /// White noise of `rms`.
    fn noise(len: usize, rms: f32) -> Vec<f32> {
        let mut state = 1_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let [_, _, low, high, ..] = state.to_le_bytes();
            f32::from(i16::from_le_bytes([low, high])) / f32::from(i16::MAX)
        };
        (0..len).map(|_| next() * 3_f32.sqrt() * rms).collect()
    }

    /// `sound` from sample `at` on, `gain` as loud, over `len` samples.
    fn later(sound: &[f32], gain: f32, at: usize, len: usize) -> Vec<f32> {
        let from = |n: usize| n.checked_sub(at).and_then(|from| sound.get(from));
        (0..len).map(|n| from(n).map_or(0.0, |sample| gain * sample)).collect()
    }

    fn mixed(sounds: &[Vec<f32>]) -> Vec<f32> {
        let len = sounds.iter().map(Vec::len).max().unwrap();
        (0..len).map(|n| sounds.iter().filter_map(|sound| sound.get(n)).sum()).collect()
    }

    fn chunk(samples: &[f32], k: usize) -> [f32; CHUNK] {
        samples[k * CHUNK..(k + 1) * CHUNK].try_into().unwrap()
    }

    /// A second of silence and 5 s of her reply.
    fn her() -> Vec<f32> {
        later(&eileen(), 1.0, RATE, 6 * RATE)
    }

    /// The chunks in which a voice was told from an echo, from her first word on.
    fn voice_chunks(her: &[f32], mic: &[f32]) -> Vec<usize> {
        let mut likeness = Likeness::new();
        (0..her.len() / CHUNK)
            .filter(|k| {
                let (mic, her) = (chunk(mic, *k), chunk(her, *k));
                let voice = likeness.update((&mic, mean_square(&mic)), (&her, mean_square(&her)));
                voice && *k >= RATE / CHUNK
            })
            .collect()
    }

    #[test]
    fn an_echo_is_no_voice_at_any_delay_and_level() {
        let her = her();
        for delay in [0, 1, 320, 1_600, 4_000] {
            for gain in [1.0, -0.3, 0.1, 0.03] {
                let voice = voice_chunks(&her, &later(&her, gain, delay, her.len()));
                assert!(voice.is_empty(), "{gain} of her {delay} samples later: {voice:?}");
            }
        }
    }

    #[test]
    fn a_look_finds_the_exact_lag_of_an_echo_in_noise() {
        let her = her();
        let noise = noise(her.len(), 3e-3);
        for lag in [0, 1, 63, 64, 65, 4_001, REACH - 1, REACH] {
            let mic = mixed(&[later(&her, 0.3, lag, her.len()), noise.clone()]);
            // The last echo was at none of these, so the look goes on to every lag.
            let mut likeness = Likeness { lag: 2_000, ..Likeness::new() };
            for k in 0..3 * RATE / CHUNK {
                likeness.mic.push(&chunk(&mic, k));
                likeness.reference.push(&chunk(&her, k));
            }
            assert_eq!(likeness.look().map(|(lag, _)| lag), Some(lag));
        }
    }

    /// Her echo as a hard room gives it: a hundred reflections over 0.3 s, together nearly twice as
    /// loud as the sound that comes straight, and noise some 20 dB under it all.
    #[test]
    fn an_echo_of_many_reflections_in_a_noisy_room_is_no_voice() {
        let her = her();
        let reflections = noise(200, 0.25);
        let mut sounds = vec![later(&her, 0.15, 480, her.len()), noise(her.len(), 2e-3)];
        sounds.extend(reflections.as_chunks::<2>().0.iter().enumerate().map(|(k, of)| {
            let fall = 0.96_f32.powi(i32::try_from(k).unwrap());
            let at = 500 + 48 * k + if of[1] > 0.0 { 23 } else { 0 };
            later(&her, 0.3 * of[0] * fall, at, her.len())
        }));
        assert_eq!(voice_chunks(&her, &mixed(&sounds)), [0_usize; 0]);
    }

    #[test]
    fn a_voice_that_begins_with_her_reply_is_told_from_its_echo_within_600_ms() {
        let her = her();
        let voice = voice_chunks(&her, &later(&command(), 1.0, RATE, her.len()));
        let first = voice.first().copied();
        assert!(first.is_some_and(|k| (110..=160).contains(&k)), "{first:?}");
    }

    #[test]
    fn a_voice_after_half_a_second_of_a_quiet_microphone_is_told_at_once() {
        let her = her();
        let voice = voice_chunks(&her, &later(&command(), 1.0, 2 * RATE, her.len()));
        let first = voice.first().copied();
        assert!(first.is_some_and(|k| (200..=202).contains(&k)), "{first:?}");
    }

    #[test]
    fn a_voice_that_was_there_before_her_goes_on_and_a_click_is_none() {
        let her = her();
        let talking = voice_chunks(&her, &later(&command(), 1.0, RATE / 2, her.len()));
        assert_eq!(talking.first(), Some(&100), "from her first chunk on");
        let click = later(&noise(3 * CHUNK, 0.2), 1.0, RATE - 10 * CHUNK, her.len());
        let echo = later(&her, 0.3, 480, her.len());
        assert_eq!(voice_chunks(&her, &mixed(&[click, echo])), [0_usize; 0]);
    }

    #[test]
    fn a_voice_over_her_echo_leaves_it_to_aec3() {
        let her = her();
        let echo = later(&her, 0.3, 480, her.len());
        let voice = later(&command(), 1.0, 2 * RATE, her.len());
        assert_eq!(voice_chunks(&her, &mixed(&[echo, voice])), [0_usize; 0]);
    }

    /// Nothing to compare with is no reason to take what may be her echo for a voice.
    #[test]
    fn an_echo_of_a_reference_too_quiet_to_compare_is_no_voice() {
        // With headphones over her loud words, and speakers turned up over the quiet ones.
        let mut her = her();
        for sample in her.iter_mut().skip(3 * RATE) {
            *sample *= 0.05;
        }
        let quiet = her.iter().enumerate().map(|(n, s)| if n < 3 * RATE { 0.0 } else { *s });
        let mic = later(&quiet.collect::<Vec<_>>(), 4.0, 480, her.len());
        let voice = voice_chunks(&her, &mic);
        // Her last loud chunk is within reach for 0.5 s, and a voice goes on for 0.3 s.
        assert!(voice.iter().all(|k| *k < 380), "{voice:?}");
    }

    #[test]
    fn a_change_between_headphones_and_speakers_is_found_out() {
        let her = later(&eileen(), 1.0, RATE, 11 * RATE);
        let echo = later(&her, 0.3, 480, her.len());
        let (before, after) = (4 * RATE, 7 * RATE);
        // Speakers from 4 s to 7 s, and the user talks from 7 s on.
        let speakers: Vec<f32> = echo
            .iter()
            .enumerate()
            .map(|(n, s)| if (before..after).contains(&n) { *s } else { 0.0 })
            .collect();
        let voice = later(&command(), 1.0, after, her.len());
        let voice = [voice, later(&command(), 1.0, after + 2 * RATE, her.len())];
        let voice = voice_chunks(&her, &mixed(&[&[speakers][..], &voice].concat()));
        let echo = voice.iter().filter(|k| **k < 700).max();
        assert!(echo.is_none_or(|k| *k < 480), "the echo passed until {echo:?}");
        let first = voice.iter().find(|k| **k >= 700);
        assert!(first.is_some_and(|k| *k < 900), "the voice was heard from {first:?} on");
    }

    /// The looks without an echo still needed to rule one out, after each of `looks` from `doubt`.
    fn doubts(doubt: u32, looks: &[Option<(usize, u32)>]) -> Vec<u32> {
        let mut likeness = Likeness { doubt, lag: 480, ..Likeness::new() };
        looks
            .iter()
            .map(|look| {
                likeness.take(*look);
                likeness.doubt
            })
            .collect()
    }

    #[test]
    fn an_echo_is_ruled_out_only_by_looks_in_a_row_without_one() {
        let echo = Some((480, LIKE));
        let new = Likeness::new().doubt;
        assert_eq!(doubts(new, &[None, None, echo, None, None, None]), [2, 1, 3, 2, 1, 0]);
        let ten = [10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0];
        assert_eq!(doubts(new, &[&[Some((480, SURE))][..], &[None; 10]].concat()), ten);
        assert_eq!(doubts(4, &[echo, None]), [10, 9], "a known echo needs no sure look to stay");
    }

    #[test]
    fn a_voice_is_an_echo_after_all_only_once_looks_agree_or_one_is_sure() {
        let (echo, elsewhere) = (Some((480, LIKE)), Some((900, LIKE)));
        assert_eq!(doubts(0, &[echo, echo, echo, echo]), [0, 0, 3, 10]);
        assert_eq!(doubts(0, &[echo, echo, elsewhere, echo, None]), [0; 5]);
        assert_eq!(doubts(0, &[Some((480, SURE))]), [10]);
    }

    #[test]
    fn an_echo_found_again_where_the_room_has_it_counts_at_once() {
        let mut likeness = Likeness::new();
        likeness.take(Some((480, SURE)));
        for _ in 0..RULED_OUT_LOOKS {
            likeness.take(None);
        }
        likeness.take(Some((900, LIKE)));
        assert_eq!(likeness.doubt, 0, "somewhere else it may be chance");
        likeness.take(Some((490, LIKE)));
        assert_eq!(likeness.doubt, RULED_OUT_LOOKS);
    }

    #[test]
    fn silence_is_like_nothing() {
        let mut likeness = Likeness::new();
        for _ in 0..80 {
            likeness.mic.push(&[0.0; CHUNK]);
            likeness.reference.push(&[0.0; CHUNK]);
        }
        assert_eq!(likeness.look(), None, "digital silence at both");
    }
}
