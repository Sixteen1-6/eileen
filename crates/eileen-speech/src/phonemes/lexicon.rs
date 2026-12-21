//! The pronouncing dictionary: `CMUdict`, read once into a few flat arrays.

use super::arpabet::{Phone, Sound, Stress};

#[cfg(test)]
mod tests;

/// The most text a dictionary may have. `CMUdict` has 3.6 MB.
const MAX_TEXT: usize = 8 << 20;

/// The most phones in one entry. `CMUdict`'s longest has 32.
const MAX_PHONES: usize = 64;

/// Why a dictionary could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum LexiconError {
    /// It is larger than any dictionary this front end is made for.
    #[error("the pronouncing dictionary has {bytes} bytes; at most {MAX_TEXT} are read")]
    TooLarge { bytes: usize },
    /// A line is not a word and its phones.
    #[error("line {line} of the pronouncing dictionary is not a word and its phones")]
    BadLine { line: usize },
    /// It has no word.
    #[error("the pronouncing dictionary has no word")]
    Empty,
}

/// Which of a word's pronunciations is wanted, for a word that is said in two ways.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    /// A noun or an adjective: a record, a close friend, a separate room.
    Name,
    /// A verb: to record, to close, to separate.
    Act,
}

/// One pronunciation: where its word and its phones are.
#[derive(Debug, Clone, Copy)]
struct Entry {
    word: Span,
    phones: Span,
}

#[derive(Debug, Clone, Copy)]
struct Span {
    start: u32,
    length: u8,
}

impl Span {
    /// The part of `all` that was just added after its first `start` elements.
    fn since(start: usize, all: usize) -> Option<Self> {
        let length = u8::try_from(all.checked_sub(start)?).ok()?;
        Some(Self { start: u32::try_from(start).ok()?, length })
    }

    fn range(self) -> Option<std::ops::Range<usize>> {
        let start = usize::try_from(self.start).ok()?;
        Some(start..start + usize::from(self.length))
    }
}

/// The dictionary's words, in order, each with every pronunciation it has.
#[derive(Debug, Default)]
pub(super) struct Lexicon {
    letters: String,
    phones: Vec<Phone>,
    entries: Vec<Entry>,
}

impl Lexicon {
    /// Reads `CMUdict`'s own format: a word and its phones apart by spaces, "word(2)" for a
    /// second pronunciation, and a comment after "#".
    pub(super) fn read(text: &str) -> Result<Self, LexiconError> {
        if text.len() > MAX_TEXT {
            return Err(LexiconError::TooLarge { bytes: text.len() });
        }
        let mut lexicon = Self::default();
        for (index, line) in text.lines().enumerate() {
            let line = line.split_once('#').map_or(line, |(entry, _)| entry).trim();
            if !line.is_empty() {
                lexicon.add(line).ok_or(LexiconError::BadLine { line: index + 1 })?;
            }
        }
        if lexicon.entries.is_empty() {
            return Err(LexiconError::Empty);
        }
        let mut entries = std::mem::take(&mut lexicon.entries);
        // A stable sort: a word's pronunciations keep their order, the usual one first.
        entries.sort_by(|a, b| lexicon.word(a).cmp(lexicon.word(b)));
        lexicon.entries = entries;
        Ok(lexicon)
    }

    fn add(&mut self, line: &str) -> Option<()> {
        let (word, phones) = line.split_once(' ')?;
        let word = word.split_once('(').map_or(word, |(word, _)| word);
        let (letters, sounds) = (self.letters.len(), self.phones.len());
        self.letters.push_str(word);
        for name in phones.split_ascii_whitespace() {
            self.phones.push(Phone::read(name)?);
        }
        let count = self.phones.len() - sounds;
        let entry = Entry {
            word: Span::since(letters, self.letters.len())?,
            phones: Span::since(sounds, self.phones.len())?,
        };
        self.entries.push(entry);
        (!word.is_empty() && (1..=MAX_PHONES).contains(&count)).then_some(())
    }

    fn word(&self, entry: &Entry) -> &str {
        entry.word.range().and_then(|range| self.letters.get(range)).unwrap_or_default()
    }

    fn sounds(&self, entry: &Entry) -> &[Phone] {
        entry.phones.range().and_then(|range| self.phones.get(range)).unwrap_or_default()
    }

    /// Every word with its usual pronunciation, in order.
    pub(super) fn words(&self) -> impl Iterator<Item = (&str, &[Phone])> {
        let mut before = "";
        self.entries.iter().filter_map(move |entry| {
            let word = self.word(entry);
            let first = word != before;
            before = word;
            first.then(|| (word, self.sounds(entry)))
        })
    }

    fn all(&self, word: &str) -> impl Iterator<Item = &[Phone]> {
        let start = self.entries.partition_point(|entry| self.word(entry) < word);
        let entries = self.entries.iter().skip(start);
        entries.take_while(move |entry| self.word(entry) == word).map(|entry| self.sounds(entry))
    }

    pub(super) fn has(&self, word: &str) -> bool {
        self.all(word).next().is_some()
    }

    /// How `word` is said. `role` picks among the pronunciations of a word that has several.
    pub(super) fn phones(&self, word: &str, role: Option<Role>) -> Option<&[Phone]> {
        let usual = self.all(word).next()?;
        let wanted = role.and_then(|role| {
            let mut best = usual;
            for other in self.all(word) {
                if fits(other, best, role) {
                    best = other;
                }
            }
            (best != usual).then_some(best)
        });
        Some(wanted.or_else(|| self.rounded(word, usual)).unwrap_or(usual))
    }

    /// The pronunciation with the vowel of "off" where the first one has that of "hot" and the
    /// spelling asks for the other: "awful", "strong". Kokoro's voices have both vowels.
    fn rounded(&self, word: &str, usual: &[Phone]) -> Option<&[Phone]> {
        let spelled = ["au", "aw", "al", "ough", "oss", "off", "oft", "ost", "ong", "og"];
        let same =
            |(a, b): (&Phone, &Phone)| a == b || (a.sound == Sound::Aa && b.sound == Sound::Ao);
        spelled.iter().any(|spelling| word.contains(spelling)).then(|| {
            self.all(word)
                .skip(1)
                .find(|other| other.len() == usual.len() && usual.iter().zip(*other).all(same))
        })?
    }
}

/// Whether `other` fits `role` better than `best` does. Two-way words differ in one of three
/// ways: the noun is stressed earlier (a record, to record), its last vowel is weak (an estimate,
/// to estimate), or it ends without voice (the use, to use).
fn fits(other: &[Phone], best: &[Phone], role: Role) -> bool {
    let (name, act) = match role {
        Role::Name => (other, best),
        Role::Act => (best, other),
    };
    let stressed = |phones: &[Phone]| {
        phones.iter().filter(|p| p.is_vowel()).position(|p| p.stress == Stress::Primary)
    };
    let full = |phones: &[Phone]| phones.iter().rev().find(|p| p.is_vowel()).map(|p| p.sound);
    let voiced = |phones: &[Phone]| phones.iter().filter(|p| p.sound == Sound::Z).count();
    match stressed(name).cmp(&stressed(act)) {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Greater => false,
        std::cmp::Ordering::Equal => {
            (full(act) == Some(Sound::Ey) && full(name) != Some(Sound::Ey))
                || (voiced(act) > voiced(name) && act.len() == name.len())
        }
    }
}
