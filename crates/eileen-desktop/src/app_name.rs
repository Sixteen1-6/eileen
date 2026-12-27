//! Which app somebody means by a name (BUILD.md section 2.6, "App index").
//!
//! The name can come from speech, and nobody looks at a list before the app opens. So:
//!
//! - **How it is written counts for nothing.** Letters and digits alone are compared, in any case and
//!   without accents, and a number is the same as its word: `da vinci` is `DaVinci`, and `one password`
//!   is `1Password`.
//! - **Nobody says the maker or the year.** An app is called by the last words of its name, and the
//!   first ones say whose it is. So `chrome` is `Google Chrome` and not `Chrome Remote Desktop`, and
//!   `photoshop` is `Adobe Photoshop 2026`.
//! - **Only what was said opens an app.** That is its name, words of it, or how one of them begins, from
//!   three letters on. So `word` opens `WordPress` where nothing is called Word. One whose name merely
//!   resembles it is a suggestion, and so is each of several that it can mean equally well.
//! - **Nobody who opens an app wants to be rid of it.** One that takes another away stands beside it
//!   with its name, and is meant only when somebody says what it does.
//!
//! An app has as many entries as it has names, all with the same identifier and path, and is shown
//! under the first. Copies of one app in two places share their identifier. The first of those counts,
//! unless a name tells them apart, as it does for two versions, or the path of one was said.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use eileen_platform::AppEntry;

/// The most suggestions.
pub const MOST: usize = 5;

/// The best score of a name that only resembles what was said.
const RESEMBLES: u16 = 150;

/// By how much an app has to be ahead of the next one to be the one that is meant.
const LEAD: u16 = 100;

/// The most letters of a name that count. Nobody says a longer one.
const LONGEST: usize = 64;

/// The fewest letters in which one that is wrong still leaves a name to be known.
const ENOUGH: usize = 5;

/// The fewest letters that open an app by a part of its name. At the end of a name one less does, as for
/// `Adobe XD`.
const PART: usize = 3;

/// What is said around a name: `the calculator app`.
const BEFORE: [&str; 2] = ["the", "my"];
const AFTER: [&str; 3] = ["app", "application", "program"];

/// How the word begins that says of an app that it takes another one away: in English, and in the
/// languages that make it as English does. Accents count for nothing.
const REMOVES: [&str; 10] = [
    "uninstall",
    "remove",
    "removal",
    "removing",
    "deinstall",
    "desinstal",
    "disinstall",
    "avinstall",
    "afinstall",
    "odinstal",
];

/// The numbers that a name can have as a digit and as a word.
const NUMBERS: [&str; 10] =
    ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];

/// The apps that a name can mean, the likeliest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found<'a> {
    likely: Vec<(&'a AppEntry, u16)>,
}

impl<'a> Found<'a> {
    /// The app that is meant, or nothing where somebody has to say it.
    #[must_use]
    pub fn one(&self) -> Option<&'a AppEntry> {
        let (&(app, score), others) = self.likely.split_first()?;
        let next = others.first().map_or(0, |&(_, score)| score);
        (score > RESEMBLES && score.saturating_sub(next) >= LEAD).then_some(app)
    }

    /// The likeliest apps, [`MOST`] at most, by the entry that each is shown under, and how well what was
    /// said fits it: 1000 for its very name.
    #[must_use]
    pub fn likely(&self) -> &[(&'a AppEntry, u16)] {
        &self.likely
    }
}

/// Finds the apps that `said` can mean. An identifier means its app and no other, and so does the path of
/// one of several copies: whoever was told of two with one name has it from there.
#[must_use]
pub fn find<'a>(apps: &'a [AppEntry], said: &str) -> Found<'a> {
    let is_there = |app: &&AppEntry| app.path.as_ref().is_some_and(|path| path.get() == said);
    let exact = apps.iter().find(|app| app.id == said).or_else(|| apps.iter().find(is_there));
    if let Some(app) = exact {
        return Found { likely: vec![(app, 1000)] };
    }
    let said = said_names(&words(said));
    let is_removal = said.iter().any(Name::removes);
    let mut fits: BTreeMap<_, (usize, u16, bool)> = BTreeMap::new();
    for (at, app) in apps.iter().enumerate() {
        let written = words(&app.name);
        let names = [false, true].map(|has_digits| Name::new(&written, has_digits));
        let scores = said.iter().flat_map(|said| names.iter().map(|name| said.fits(name)));
        let place = app.path.as_ref().map(|path| path.get().as_str());
        let (_, best, removes) = fits.entry((app.id.as_str(), place)).or_insert((at, 0, false));
        *best = scores.fold(*best, u16::max);
        *removes |= names.iter().any(Name::removes);
    }
    let fits = fits.into_values().map(|(at, score, removes)| {
        // So it neither opens nor leaves open whether the app beside it is meant.
        (at, if removes && !is_removal { score / 10 } else { score })
    });
    let mut fits: Vec<_> = fits.filter(|&(_, score)| score > 0).collect();
    fits.sort_unstable_by_key(|&(at, score)| (Reverse(score), at));
    let mut likely: Vec<(&AppEntry, u16)> = Vec::new();
    for (at, score) in fits {
        let Some(app) = apps.get(at) else { continue };
        if likely.len() < MOST && likely.iter().all(|(other, _)| other.id != app.id) {
            likely.push((app, score));
        }
    }
    Found { likely }
}

/// What was said, once as it is and once without what stands around a name.
fn said_names(all: &[Word]) -> Vec<Name> {
    let mut bare = all;
    if let [first, rest @ ..] = bare
        && !rest.is_empty()
        && BEFORE.iter().any(|word| first.is(word))
    {
        bare = rest;
    }
    if let [rest @ .., last] = bare
        && !rest.is_empty()
        && AFTER.iter().any(|word| last.is(word))
    {
        bare = rest;
    }
    let forms = [all, bare].into_iter().flat_map(|words| [(words, false), (words, true)]);
    let mut names: Vec<Name> = forms.map(|(words, digits)| Name::new(words, digits)).collect();
    names.dedup();
    names.retain(|name| !name.letters.is_empty());
    names
}

/// One word of a name.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    /// In lower case and without accents.
    letters: Vec<char>,
    /// Whether a space or a sign stands before it. Else only a capital letter or a number begins it.
    stands_apart: bool,
}

impl Word {
    fn is(&self, word: &str) -> bool {
        self.letters.iter().copied().eq(word.chars())
    }
}

/// The words of a name: `Da` and `Vinci`, or `i`, `Term` and `2`.
fn words(name: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut before: Option<char> = None;
    let mut letters = name.chars().filter(|&letter| !is_accent(letter)).peekable();
    while let Some(letter) = letters.next() {
        if !letter.is_alphanumeric() {
            before = None;
            continue;
        }
        let ends_capitals = letters.peek().is_some_and(|after| after.is_lowercase());
        let begins = before.is_none_or(|before| {
            before.is_numeric() != letter.is_numeric()
                || (letter.is_uppercase() && (before.is_lowercase() || ends_capitals))
        });
        if begins {
            words.push(Word { letters: Vec::new(), stands_apart: before.is_none() });
        }
        if let Some(word) = words.last_mut() {
            for small in letter.to_lowercase().filter(|&small| !is_accent(small)) {
                match plain(small) {
                    Some(plain) => word.letters.extend(plain.chars()),
                    None => word.letters.push(small),
                }
            }
        }
        before = Some(letter);
    }
    words
}

/// Whether this is an accent of its own, which stands behind its letter.
const fn is_accent(letter: char) -> bool {
    matches!(letter, '\u{300}'..='\u{36f}')
}

/// The letter that has this accent.
const fn plain(letter: char) -> Option<&'static str> {
    Some(match letter {
        'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ğ' => "g",
        'ì'..='ï' | 'ī' | 'į' | 'ı' => "i",
        'ł' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => "o",
        'œ' => "oe",
        'ř' => "r",
        'ś' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ť' | 'ț' => "t",
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

/// A name in the form in which it is compared.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Name {
    /// Its letters and digits alone.
    letters: Vec<char>,
    /// Where in those each of its words begins, and whether that one stands apart.
    starts: Vec<(usize, bool)>,
    /// How many of the letters are left without the numbers at its end, such as a year.
    own: usize,
}

impl Name {
    /// `has_digits` has numbers as digits, and else they stay as they are written.
    fn new(words: &[Word], has_digits: bool) -> Self {
        let mut name = Self { letters: Vec::new(), starts: Vec::new(), own: 0 };
        for word in words {
            if name.letters.len() + word.letters.len() > LONGEST {
                break;
            }
            let digit = NUMBERS.iter().zip('0'..='9').find(|(number, _)| word.is(number));
            let digit = digit.filter(|_| has_digits).map(|(_, digit)| digit);
            let begins = name.letters.len();
            match digit {
                Some(digit) => name.letters.push(digit),
                None => name.letters.extend_from_slice(&word.letters),
            }
            name.starts.push((begins, word.stands_apart));
            // The number that begins a name is not its version.
            if name.own == 0 || !word.letters.first().is_some_and(|first| first.is_numeric()) {
                name.own = name.letters.len();
            }
        }
        name
    }

    /// Its letters without the numbers at the end.
    fn own(&self) -> &[char] {
        self.letters.get(..self.own).unwrap_or(&self.letters)
    }

    /// Whether it says that something is taken away. A capital can stand within that word too, as in
    /// `UnInstall`.
    fn removes(&self) -> bool {
        self.starts.iter().any(|&(start, _)| {
            let letters = self.letters.iter().skip(start).copied();
            REMOVES.iter().any(|word| word.chars().eq(letters.clone().take(word.len())))
        })
    }

    /// Whether one of its words begins or ends there.
    fn has_edge(&self, at: usize) -> bool {
        at == self.letters.len() || self.starts.iter().any(|&(start, _)| start == at)
    }

    /// Its words without the numbers at the end.
    fn own_words(&self) -> impl Iterator<Item = &[char]> {
        let ends = self.starts.iter().skip(1).map(|&(start, _)| start).chain([self.letters.len()]);
        let words = self.starts.iter().zip(ends).filter(|&(_, end)| end <= self.own);
        words.filter_map(|(&(start, _), end)| self.letters.get(start..end))
    }

    /// How well this, which was said, fits the name of an app, 0 for not at all. Where a part of the name
    /// was said, the share that it makes tells two of a kind apart.
    ///
    /// | Score | What was said |
    /// |---|---|
    /// | 1000 | The name: `final cut pro` |
    /// | 980 | All but the numbers at its end: `visual studio` for `Visual Studio 2022` |
    /// | 950 | The same but for an `s` at the end: `photo` for `Photos` |
    /// | 800 | Each word or its first letter: `vs code`, `fcp` |
    /// | 700 to 900 | The words at its end: `chrome` |
    /// | 400 to 600 | Other words of it: `premiere` for `Adobe Premiere Pro` |
    /// | 200 to 350 | The beginning of a word: `calc` |
    /// | 100 to 150 | Too few letters of it: `ca` |
    /// | 100 to 150 | Its words with one wrong letter, or more than its name: `disc utility` |
    /// | 1 to 50 | Its letters, with others left out: `phtshp` |
    fn fits(&self, name: &Self) -> u16 {
        let (said, own) = (self.letters.as_slice(), name.own());
        if self.letters == name.letters {
            1000
        } else if said == own {
            980
        } else if said.strip_suffix(&['s']) == Some(own) || own.strip_suffix(&['s']) == Some(said) {
            950
        } else {
            let words = self.is_part_of(name);
            if words > 0 {
                words
            } else if self.spells(name) {
                800
            } else {
                self.resembles(name)
            }
        }
    }

    /// Whether this is the first letter of each word of a name, or the word itself.
    fn spells(&self, name: &Self) -> bool {
        // How many letters can be spelled by the words so far.
        let mut spelled = BTreeSet::from([0]);
        for word in name.own_words() {
            let goes_on = |at: usize, form: &[char]| {
                self.letters.get(at..)?.starts_with(form).then_some(at + form.len())
            };
            let first = word.get(..1).unwrap_or_default();
            spelled = spelled
                .iter()
                .flat_map(|&at| [goes_on(at, word), goes_on(at, first)])
                .flatten()
                .collect();
        }
        self.letters.len() > 2 && spelled.contains(&self.letters.len())
    }

    /// The best score for words of a name, or for the beginning of one.
    fn is_part_of(&self, name: &Self) -> u16 {
        let said = self.letters.as_slice();
        let share = share(said.len(), name.own);
        let begun = name.starts.iter().filter(|&&(start, _)| {
            name.letters.get(start..).is_some_and(|rest| rest.starts_with(said))
        });
        let scores = begun.map(|&(start, stands_apart)| {
            let end = start + said.len();
            let is_last = stands_apart && (end == name.own || end == name.letters.len());
            if said.len() + usize::from(is_last) < PART {
                100 + share / 4
            } else if is_last {
                700 + share
            } else if name.has_edge(end) {
                400 + share
            } else {
                200 + share * 3 / 4
            }
        });
        scores.max().unwrap_or(0)
    }

    /// The score for a name that only resembles this, up to [`RESEMBLES`].
    fn resembles(&self, name: &Self) -> u16 {
        let (said, own) = (self.letters.as_slice(), name.own());
        if said.len() < ENOUGH {
            return 0;
        }
        let starts = || name.starts.iter().map(|&(start, _)| start);
        let ends = || starts().skip(1).chain([name.letters.len()]);
        let has_a_slip = starts().any(|start| {
            ends().any(|end| {
                name.letters.get(start..end).is_some_and(|words| is_a_slip_away(said, words))
            })
        });
        if has_a_slip {
            return 100 + share(said.len(), name.own) / 4;
        }
        let holds_it = self.starts.iter().any(|&(start, _)| {
            self.has_edge(start + own.len())
                && self.letters.get(start..).is_some_and(|rest| rest.starts_with(own))
        });
        if holds_it && own.len() > 2 {
            return 100 + share(own.len(), said.len()) / 4;
        }
        let in_order = starts().any(|start| {
            let mut letters = name.letters.iter().skip(start);
            let mut said = said.iter();
            letters.next() == said.next() && said.all(|wanted| letters.any(|it| it == wanted))
        });
        if in_order { (share(said.len(), name.own) / 4).max(1) } else { 0 }
    }
}

/// How large a part of a whole this is, 200 for all of it.
fn share(part: usize, whole: usize) -> u16 {
    let share = part.saturating_mul(200).checked_div(whole).unwrap_or(0).min(200);
    u16::try_from(share).unwrap_or(200)
}

/// Whether one wrong, missing or superfluous letter, or two that changed places, tell the two apart.
fn is_a_slip_away(one: &[char], other: &[char]) -> bool {
    let same = one.iter().zip(other).take_while(|(one, other)| one == other).count();
    let one = one.get(same..).unwrap_or_default();
    let other = other.get(same..).unwrap_or_default();
    let same = one.iter().rev().zip(other.iter().rev()).take_while(|(one, other)| one == other);
    let same = same.count();
    let one = one.get(..one.len() - same).unwrap_or_default();
    let other = other.get(..other.len() - same).unwrap_or_default();
    match (one, other) {
        ([] | [_], [] | [_]) => true,
        ([first, second], [third, fourth]) => first == fourth && second == third,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
