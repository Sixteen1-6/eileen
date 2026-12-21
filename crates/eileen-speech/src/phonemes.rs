//! Kokoro's front end: English text to the phoneme ids the model reads, without espeak-ng.
//!
//! [`FrontEnd::runs`] takes one clause and gives the ids of each run of the model:
//! 1. `normalize` turns text into words, letters to spell, and marks.
//! 2. `words` says the small words, the two-way words and the names a dictionary gets wrong.
//! 3. `lexicon` looks the rest up in `CMUdict`, `guess` says what is not in it from what it
//!    teaches about spelling, and `arpabet` turns the phones of both into the notation Kokoro
//!    was trained on, misaki's.
//! 4. `tokens` maps phonemes to ids and cuts them where the model's length ends.
//!
//! It is the same on every OS, does no I/O and keeps no state between clauses. The caller reads
//! the dictionary file, which `models.toml` pins.

mod arpabet;
mod guess;
mod lexicon;
mod normalize;
#[cfg(test)]
mod tests;
mod tokens;
mod words;

use guess::Guesser;
use lexicon::Lexicon;
pub(crate) use lexicon::LexiconError;
use normalize::{Spoken, normalize};
pub(crate) use tokens::MAX_IDS;
use words::{Around, Next};

/// Reads English clauses for Kokoro.
#[derive(Debug)]
pub(crate) struct FrontEnd {
    lexicon: Lexicon,
    guesser: Guesser,
}

impl FrontEnd {
    /// Reads `dictionary`, a pronouncing dictionary in `CMUdict`'s format.
    pub(crate) fn new(dictionary: &str) -> Result<Self, LexiconError> {
        let lexicon = Lexicon::read(dictionary)?;
        let guesser = Guesser::learn(&lexicon);
        Ok(Self { lexicon, guesser })
    }

    /// The model's input for one clause: the ids of each run, none longer than
    /// [`MAX_IDS`] and without the pads the model wants around them. A clause with
    /// nothing to say has no run.
    pub(crate) fn runs(&self, clause: &str) -> Vec<Vec<i64>> {
        tokens::runs(&self.phonemes(clause))
    }

    /// One clause in Kokoro's phonemes.
    pub(crate) fn phonemes(&self, clause: &str) -> String {
        let parts = normalize(clause, &|word| self.knows(word));
        // From the end, since how a word is said can depend on the sound after it.
        let mut sounds = Vec::with_capacity(parts.len());
        let mut next = Next::Pause;
        for (index, part) in parts.iter().enumerate().rev() {
            let before = index.checked_sub(1).and_then(|before| parts.get(before));
            let sound = match part {
                Spoken::Mark(mark) => mark.to_string(),
                Spoken::Letters { letters, plural } => {
                    let name = words::spelled(letters);
                    if *plural { with_s(&name) } else { name }
                }
                Spoken::Word(word) => {
                    let starts = matches!(before, None | Some(Spoken::Mark(_)));
                    let (before, after) = (text(before), text(parts.get(index + 1)));
                    self.word(word, Around { before, after, starts, next })
                }
            };
            next = match sound.chars().find(|c| !matches!(c, 'ˈ' | 'ˌ')) {
                // A quotation mark is no pause.
                Some('\u{201c}' | '\u{201d}') => next,
                Some(first) if tokens::is_vowel(first) => Next::Vowel,
                Some(first) if first.is_alphabetic() => Next::Consonant,
                Some(_) | None => Next::Pause,
            };
            sounds.push(sound);
        }
        sounds.reverse();
        join(&sounds)
    }

    /// Whether a word in lower case has a sound of its own here.
    fn knows(&self, word: &str) -> bool {
        words::house(word).is_some() || self.lexicon.has(word)
    }

    /// One word where it stands. The parts of a hyphenated word are said as one word.
    fn word(&self, word: &str, around: Around<'_>) -> String {
        let parts: Vec<&str> = word.split('-').filter(|part| !part.is_empty()).collect();
        // "wi-fi" is in the dictionary and its parts are not; "well-known" is better in parts.
        let whole = self.lexicon.has(word) && !parts.iter().all(|part| self.knows(part));
        if parts.len() < 2 || whole {
            return self.single(word, around);
        }
        let sounds = parts.iter().enumerate().map(|(index, part)| {
            let near = |index: Option<usize>| index.and_then(|i| parts.get(i)).copied();
            let (before, after) = (near(index.checked_sub(1)), near(Some(index + 1)));
            let next = match after {
                Some(after) if after.starts_with(['a', 'e', 'i', 'o', 'u']) => Next::Vowel,
                Some(_) => Next::Consonant,
                None => around.next,
            };
            let (before, after) = (before.unwrap_or_default(), after.unwrap_or_default());
            self.single(part, Around { before, after, starts: index == 0, next })
        });
        compound(&sounds.collect::<Vec<_>>())
    }

    fn single(&self, word: &str, around: Around<'_>) -> String {
        if let Some(small) = words::small(word, around) {
            return small;
        }
        let fixed = words::heteronym(word, around).or_else(|| words::house(word));
        if let Some(fixed) = fixed {
            return fixed.to_owned();
        }
        let phones = self.lexicon.phones(word, words::role(word, around));
        let sound = phones.map(|phones| arpabet::phonemes(phones, word));
        sound.or_else(|| self.inflected(word, around)).unwrap_or_else(|| self.unknown(word, around))
    }

    /// A word that is not known: said as it is spelled, or in letters if it has no vowel.
    fn unknown(&self, word: &str, around: Around<'_>) -> String {
        if let Some(owner) = word.strip_suffix("'s") {
            return with_s(&self.single(owner, around));
        }
        let letters: String = word.chars().filter(char::is_ascii_lowercase).collect();
        let guess = if letters.bytes().any(guess::is_vowel_letter) {
            self.guesser.guess(&letters)
        } else {
            None
        };
        guess.map_or_else(|| words::spelled(word), |phones| arpabet::phonemes(&phones, &letters))
    }

    /// A known word with an ending: "webhooks", "GitHub's", "refactored", "regexes".
    fn inflected(&self, word: &str, around: Around<'_>) -> Option<String> {
        let stem =
            |stem: &str| (stem.len() > 2 && self.knows(stem)).then(|| self.single(stem, around));
        // "refactored", "merged", "chatted"
        let base = |cut: &str| {
            stem(cut).or_else(|| stem(&format!("{cut}e"))).or_else(|| undoubled(cut).and_then(stem))
        };
        if let Some(cut) = word.strip_suffix("'s").or_else(|| word.strip_suffix('s')) {
            let cut = cut.strip_suffix('\'').unwrap_or(cut);
            let es = || cut.strip_suffix('e').and_then(stem);
            return stem(cut).or_else(es).map(|sound| with_s(&sound));
        }
        if let Some(cut) = word.strip_suffix("ed") {
            return base(cut).map(|sound| with_ed(&sound));
        }
        word.strip_suffix("ing").and_then(base).map(|sound| with_ing(&sound))
    }
}

/// "chat" of "chatt", whose last letter was doubled for an ending.
fn undoubled(cut: &str) -> Option<&str> {
    let last = cut.chars().last().filter(char::is_ascii_lowercase)?;
    cut.strip_suffix(last).filter(|short| short.ends_with(last))
}

/// A part's word, or nothing where a mark or letters stand.
fn text(part: Option<&Spoken>) -> &str {
    match part {
        Some(Spoken::Word(word)) => word,
        Some(Spoken::Letters { .. } | Spoken::Mark(_)) | None => "",
    }
}

/// Puts spaces between words and none around the marks that touch them.
fn join(sounds: &[String]) -> String {
    let mut out = String::new();
    let mut tight = true;
    for sound in sounds {
        let opens = matches!(sound.as_str(), "(" | "\u{201c}");
        let dash = sound == "\u{2014}";
        let closes = !opens && !sound.contains(char::is_alphabetic);
        if !tight && !closes {
            out.push(' ');
        }
        out.push_str(sound);
        tight = opens || dash;
    }
    out
}

/// The parts of one word, the lighter half of them with less stress when most have a full one:
/// "well-known" is stressed on its second part.
fn compound(parts: &[String]) -> String {
    let weight = |part: &str| -> usize {
        part.chars().map(|c| if matches!(c, 'A' | 'I' | 'O' | 'W' | 'Y') { 2 } else { 1 }).sum()
    };
    let stressed = parts.iter().filter(|part| part.contains('ˈ')).count();
    let mut order: Vec<(bool, usize, usize)> = parts
        .iter()
        .enumerate()
        .map(|(index, part)| (part.contains('ˈ'), weight(part), index))
        .collect();
    order.sort_unstable();
    let lighter = if stressed > parts.len().div_ceil(2) { parts.len() / 2 } else { 0 };
    let light: Vec<usize> = order.into_iter().take(lighter).map(|(_, _, index)| index).collect();
    let said = parts.iter().enumerate().map(|(index, part)| {
        if light.contains(&index) {
            part.replace('ˌ', "").replace('ˈ', "ˌ")
        } else {
            part.clone()
        }
    });
    said.collect()
}

/// More than one of a word, or what belongs to it.
fn with_s(sound: &str) -> String {
    let end = match sound.chars().last() {
        Some('p' | 't' | 'k' | 'f' | 'θ') => "s",
        Some('s' | 'z' | 'ʃ' | 'ʒ' | 'ʧ' | 'ʤ') => "ᵻz",
        Some(_) | None => "z",
    };
    format!("{sound}{end}")
}

/// A verb in the past.
fn with_ed(sound: &str) -> String {
    match sound.chars().last() {
        Some('p' | 'k' | 'f' | 'θ' | 'ʃ' | 's' | 'ʧ') => format!("{sound}t"),
        Some('d') => format!("{sound}ᵻd"),
        Some('t') => format!("{}ᵻd", tapped(sound)),
        Some(_) | None => format!("{sound}d"),
    }
}

fn with_ing(sound: &str) -> String {
    format!("{}ɪŋ", tapped(sound))
}

/// A last T between vowels as the tap it is: "chatting".
fn tapped(sound: &str) -> String {
    let body = sound.strip_suffix('t');
    let after = |c: char| c == 'ɹ' || tokens::is_vowel(c);
    body.filter(|body| body.ends_with(after))
        .map_or_else(|| sound.to_owned(), |body| format!("{body}T"))
}
