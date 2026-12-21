//! Words the dictionary does not have, said the way words spelled like them are.
//!
//! [`Guesser::learn`] lines up every dictionary word's letters with its phones, where a letter
//! says none, one or two, and counts which of these pairs follow which, up to three back.
//! [`Guesser::guess`] finds the likeliest pairs for a new spelling. This is the joint n-gram
//! model of Phonetisaurus, small enough to learn from the dictionary at each start: there is no
//! second model with a license of its own to pin and download.
//!
//! It only adds, multiplies and divides, which every CPU rounds alike, and settles a tie by the
//! pairs' order, so that a word is guessed alike on every OS.

use std::cmp::Reverse;
use std::ops::Range;

use super::arpabet::{Phone, Sound, Stress};
use super::lexicon::Lexicon;

#[cfg(test)]
mod tests;

/// How often the letters are lined up again with what the last time taught.
const PASSES: usize = 3;

/// The longest word that is learned from or guessed. `normalize` gives no longer one.
const MAX_LETTERS: usize = 40;

/// The most ways to say one letter, the commonest ones.
const MAX_WAYS: usize = 40;

/// How many of the likeliest readings go on to the next letter.
const PATHS: usize = 16;

/// The chance of a letter and sounds that were never seen, while words are lined up.
const UNSEEN: f64 = 1e-6;

/// In place of a letter where a word ends. It sorts after every letter.
const END: u8 = u8::MAX;

/// Which pairs of a context count at each level, from none back to three. A context has the
/// last pair in its top 16 bits, the one before it below, and nothing in its last 16.
const LEVELS: [u64; 4] = [0, 0xffff << 48, 0xffff_ffff << 32, 0xffff_ffff_ffff << 16];

/// A letter and what it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Pair {
    letter: u8,
    says: [Option<Phone>; 2],
}

impl Pair {
    fn new(letter: u8, says: &[Phone]) -> Self {
        Self { letter, says: [says.first().copied(), says.get(1).copied()] }
    }

    fn phones(self) -> impl Iterator<Item = Phone> {
        self.says.into_iter().flatten()
    }
}

/// How often each pair follows each context of one length.
#[derive(Debug, Default)]
struct Level {
    /// In order: the context, where its followers start, and how often it was seen.
    contexts: Vec<(u64, usize, u32)>,
    /// Each context's followers in order, by their number, and how often each was seen.
    followers: Vec<(u16, u32)>,
}

impl Level {
    /// Counts `grams`, which are in order: a context with its follower in the last 16 bits.
    fn of(grams: &[(u64, u32)]) -> Self {
        let mut level = Self::default();
        for (gram, count) in grams {
            let [.., high, low] = gram.to_be_bytes();
            let context = gram & LEVELS[3];
            match level.contexts.last_mut() {
                Some((last, _, seen)) if *last == context => *seen = seen.saturating_add(*count),
                Some(_) | None => level.contexts.push((context, level.followers.len(), *count)),
            }
            level.followers.push((u16::from_be_bytes([high, low]), *count));
        }
        level
    }

    fn after(&self, context: u64) -> Option<(u32, &[(u16, u32)])> {
        let at = self.contexts.binary_search_by_key(&context, |(context, _, _)| *context).ok()?;
        let (_, start, seen) = self.contexts.get(at)?;
        let end = self.contexts.get(at + 1).map_or(self.followers.len(), |(_, start, _)| *start);
        Some((*seen, self.followers.get(*start..end)?))
    }
}

/// What the dictionary taught about spelling.
#[derive(Debug)]
pub(super) struct Guesser {
    /// Every pair, in order. A pair's number is its place here plus one; 0 is a word's start.
    pairs: Vec<Pair>,
    levels: [Level; 4],
}

/// One reading of a word's first letters.
struct Path {
    /// How likely it is next to the likeliest.
    score: f64,
    context: u64,
    said: Vec<Phone>,
}

impl Guesser {
    pub(super) fn learn(lexicon: &Lexicon) -> Self {
        let read = lined_up(lexicon);
        let mut grams = Vec::with_capacity(read.len());
        let pairs = usual(&read);
        for word in read.split_inclusive(|pair| pair.letter == END) {
            let numbers: Option<Vec<u16>> = word.iter().map(|pair| number(&pairs, *pair)).collect();
            let mut context = 0;
            for number in numbers.unwrap_or_default() {
                grams.push(context | u64::from(number));
                context = follow(context, number);
            }
        }
        let mut grams = count(grams.into_iter().map(|gram| (gram, 1)).collect());
        // From the longest context to none, each from the one before it.
        let mut levels = LEVELS.map(|_| Level::default());
        for (level, mask) in levels.iter_mut().zip(LEVELS).rev() {
            grams = count(grams.iter().map(|(gram, n)| (gram & (mask | 0xffff), *n)).collect());
            *level = Level::of(&grams);
        }
        Self { pairs, levels }
    }

    /// The likeliest phones of a word in lower case, or nothing if no vowel is in them.
    pub(super) fn guess(&self, word: &str) -> Option<Vec<Phone>> {
        let mut paths = vec![Path { score: 1.0, context: 0, said: Vec::new() }];
        let mut odds = Vec::new();
        for letter in word.bytes().take(MAX_LETTERS).chain([END]) {
            let ways = self.ways(letter);
            let mut next = Vec::with_capacity(paths.len() * ways.len());
            for (from, path) in paths.iter().enumerate() {
                self.odds(path.context, &ways, &mut odds);
                let scores = odds.iter().zip(ways.clone());
                next.extend(scores.map(|(odds, way)| (path.score * odds, from, way)));
            }
            // A letter the dictionary never had is silent.
            if !next.is_empty() {
                paths = self.best(&paths, next);
            }
        }
        let mut phones = paths.into_iter().next()?.said;
        stress(&mut phones).then_some(phones)
    }

    /// The numbers of the pairs with this letter.
    fn ways(&self, letter: u8) -> Range<u16> {
        let at = |end: usize| u16::try_from(end + 1).unwrap_or(u16::MAX);
        at(self.pairs.partition_point(|pair| pair.letter < letter))
            ..at(self.pairs.partition_point(|pair| pair.letter <= letter))
    }

    /// How likely each of `ways` is after `context`. What a longer context saw counts most, and
    /// the more kinds of followers it had, the more the shorter ones count (Witten and Bell).
    /// Without any context every pair is as likely, so that none is impossible.
    fn odds(&self, context: u64, ways: &Range<u16>, odds: &mut Vec<f64>) {
        odds.clear();
        odds.resize(ways.len(), 1.0 / u32::try_from(self.pairs.len()).map_or(1.0, f64::from));
        for (level, mask) in self.levels.iter().zip(LEVELS) {
            let Some((seen, followers)) = level.after(context & mask) else { break };
            let kinds = u32::try_from(followers.len()).map_or(0.0, f64::from);
            let all = f64::from(seen) + kinds;
            for odds in odds.iter_mut() {
                *odds *= kinds / all;
            }
            let first = followers.partition_point(|(way, _)| *way < ways.start);
            let among = followers.iter().skip(first).take_while(|(way, _)| *way < ways.end);
            for (way, count) in among {
                if let Some(odds) = odds.get_mut(usize::from(way - ways.start)) {
                    *odds += f64::from(*count) / all;
                }
            }
        }
    }

    /// The likeliest of `next`, each a score, the path it goes on from and its next pair.
    fn best(&self, paths: &[Path], mut next: Vec<(f64, usize, u16)>) -> Vec<Path> {
        next.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let top = next.first().map_or(1.0, |(score, _, _)| *score);
        let mut best: Vec<Path> = Vec::with_capacity(PATHS);
        for (score, from, way) in next {
            let pair = usize::from(way).checked_sub(1).and_then(|at| self.pairs.get(at));
            let (Some(path), Some(pair)) = (paths.get(from), pair) else { continue };
            let said = path.said.iter().copied().chain(pair.phones()).collect();
            // The score is next to the top one, so that a long word's does not shrink to zero.
            let path = Path { score: score / top, context: follow(path.context, way), said };
            if !best.iter().any(|b| b.context == path.context && b.said == path.said) {
                best.push(path);
            }
            if best.len() == PATHS {
                break;
            }
        }
        best
    }
}

/// The context after one more pair.
fn follow(context: u64, number: u16) -> u64 {
    ((context >> 16) & LEVELS[3]) | (u64::from(number) << 48)
}

/// `grams` in order, equal ones as one.
fn count(mut grams: Vec<(u64, u32)>) -> Vec<(u64, u32)> {
    grams.sort_unstable();
    grams.dedup_by(|next, kept| {
        let same = next.0 == kept.0;
        if same {
            kept.1 = kept.1.saturating_add(next.1);
        }
        same
    });
    grams
}

fn number(pairs: &[Pair], pair: Pair) -> Option<u16> {
    u16::try_from(pairs.binary_search(&pair).ok()? + 1).ok()
}

/// Every pair in `read`, in order, without the rarest of a letter that has very many.
fn usual(read: &[Pair]) -> Vec<Pair> {
    let mut sorted = read.to_vec();
    sorted.sort_unstable();
    let mut counted: Vec<(Pair, usize)> = sorted
        .chunk_by(|a, b| a == b)
        .filter_map(|same| Some((*same.first()?, same.len())))
        .collect();
    counted.sort_unstable_by_key(|(pair, count)| (pair.letter, Reverse(*count), *pair));
    let letters = counted.chunk_by(|(a, _), (b, _)| a.letter == b.letter);
    let mut pairs: Vec<Pair> =
        letters.flat_map(|ways| ways.iter().take(MAX_WAYS).map(|(pair, _)| *pair)).collect();
    pairs.sort_unstable();
    pairs
}

/// The dictionary's plain words as pairs, with [`END`] after each word.
fn lined_up(lexicon: &Lexicon) -> Vec<Pair> {
    let plain = |word: &str, phones: &[Phone]| {
        (2..=MAX_LETTERS).contains(&word.len())
            && word.bytes().all(|letter| letter.is_ascii_lowercase())
            && phones.len() <= 2 * word.len()
    };
    let words: Vec<_> = lexicon.words().filter(|(word, phones)| plain(word, phones)).collect();
    let (mut chances, mut grid, mut read) = (Chances::first(), Vec::new(), Vec::new());
    for pass in 0..PASSES {
        if pass > 0 {
            chances = Chances::of(&read);
        }
        read.clear();
        for (word, phones) in &words {
            chances.line_up(word, phones, &mut grid, &mut read);
        }
    }
    read
}

/// How likely each letter says each one or two sounds, whatever their stress.
struct Chances(Vec<f64>);

/// The 39 sounds and none.
const SAID: usize = 40;

impl Chances {
    const SIZE: usize = 26 * SAID * SAID;

    /// Where the chance of `letter` saying `says` is.
    fn at(letter: u8, says: &[Phone]) -> usize {
        let sound = |at: usize| says.get(at).map_or(0, |phone| usize::from(phone.sound as u8) + 1);
        (usize::from(letter.saturating_sub(b'a')) * SAID + sound(0)) * SAID + sound(1)
    }

    /// Before anything is known: a letter says one sound, a vowel if it is one itself.
    fn first() -> Self {
        let mut chances = vec![0.08; Self::SIZE];
        let mut set = |at: usize, chance: f64| {
            if let Some(slot) = chances.get_mut(at) {
                *slot = chance;
            }
        };
        for letter in b'a'..=b'z' {
            set(Self::at(letter, &[]), 0.3);
            for sound in Sound::all() {
                let alike = is_vowel_letter(letter) == sound.is_vowel();
                let phone = Phone { sound, stress: Stress::None };
                set(Self::at(letter, &[phone]), if alike { 1.0 } else { 0.2 });
            }
        }
        Self(chances)
    }

    /// As `read` has them.
    fn of(read: &[Pair]) -> Self {
        let mut counts = vec![0_u32; Self::SIZE];
        for pair in read.iter().filter(|pair| pair.letter != END) {
            let says: Vec<Phone> = pair.phones().collect();
            if let Some(count) = counts.get_mut(Self::at(pair.letter, &says)) {
                *count = count.saturating_add(1);
            }
        }
        let chances = counts.chunks(SAID * SAID).flat_map(|letter| {
            let all = letter.iter().copied().map(f64::from).sum::<f64>().max(1.0);
            letter.iter().map(move |count| (f64::from(*count) / all).max(UNSEEN))
        });
        Self(chances.collect())
    }

    /// Adds the likeliest pairs of `word` and `phones` to `read`. `grid` is only kept to be
    /// filled again: for each letter and each number of phones said so far, the best chance and
    /// how many of them the letter says.
    fn line_up(
        &self,
        word: &str,
        phones: &[Phone],
        grid: &mut Vec<(f64, usize)>,
        read: &mut Vec<Pair>,
    ) {
        let width = phones.len() + 1;
        grid.clear();
        grid.push((1.0, 0));
        grid.resize(width, (0.0, 0));
        for (row, letter) in word.bytes().enumerate() {
            for end in 0..width {
                let mut best = (0.0, 0);
                for size in 0..=end.min(2) {
                    let start = end - size;
                    let before = grid.get(row * width + start).map_or(0.0, |(chance, _)| *chance);
                    let says = phones.get(start..end).unwrap_or_default();
                    let chance = before * self.0.get(Self::at(letter, says)).unwrap_or(&0.0);
                    if chance > best.0 {
                        best = (chance, size);
                    }
                }
                grid.push(best);
            }
        }
        let (mut end, from) = (phones.len(), read.len());
        for (row, letter) in word.bytes().enumerate().rev() {
            let size = grid.get((row + 1) * width + end).map_or(0, |(_, size)| *size);
            let start = end.saturating_sub(size);
            read.push(Pair::new(letter, phones.get(start..end).unwrap_or_default()));
            end = start;
        }
        if let Some(word) = read.get_mut(from..) {
            word.reverse();
        }
        read.push(Pair::new(END, &[]));
    }
}

pub(super) const fn is_vowel_letter(letter: u8) -> bool {
    matches!(letter, b'a' | b'e' | b'i' | b'o' | b'u' | b'y')
}

/// Gives a guess the one full stress every word has. False if it has no vowel to bear it.
fn stress(phones: &mut [Phone]) -> bool {
    let place = |phones: &[Phone], wanted: Stress| {
        phones.iter().position(|phone| phone.is_vowel() && phone.stress == wanted)
    };
    let main = place(phones, Stress::Primary)
        .or_else(|| place(phones, Stress::Secondary))
        .or_else(|| place(phones, Stress::None));
    for (at, phone) in phones.iter_mut().enumerate() {
        if Some(at) == main {
            phone.stress = Stress::Primary;
        } else if phone.stress == Stress::Primary {
            phone.stress = Stress::Secondary;
        }
    }
    main.is_some()
}
