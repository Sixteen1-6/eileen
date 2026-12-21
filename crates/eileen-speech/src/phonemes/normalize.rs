//! Text to what is said: the first step of Kokoro's front end.
//!
//! [`normalize`] turns one clause as an assistant writes it into words in lower case, letters
//! said one by one, and the marks the voice pauses on. Numbers, times, dates, money, units,
//! versions, file names, links and abbreviations become words here; `clean` first makes the
//! characters plain, `quantity` reads what holds a number, `names` reads the rest and `tables`
//! has the fixed lists.
//!
//! What is written to be seen and not heard is kept short: a link is its host, a path its last
//! part, a commit or a random ID its first four characters, and the text a Markdown link shows
//! stands for the link. Text in other scripts than Latin is left out: this voice reads English.
//!
//! The text is a model's, so anything may be in it. A clause is read up to 4,096 bytes and gives
//! at most [`MAX_SPOKEN`] parts, and nothing here fails.

mod clean;
mod names;
mod numbers;
mod quantity;
mod tables;
#[cfg(test)]
mod tests;

use std::borrow::Cow;

/// The most parts one clause becomes. A clause of 30 words has about 60.
pub(crate) const MAX_SPOKEN: usize = 1_024;

/// One part of what is said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Spoken {
    /// A word in lower case, perhaps with an apostrophe. Hyphens join the parts of a word that
    /// is said as one, such as "well-known".
    Word(Cow<'static, str>),
    /// Capital letters said one by one, with an s after them for more than one or for what
    /// belongs to one.
    Letters { letters: String, plural: bool },
    /// A mark the voice pauses on or changes its tone for.
    Mark(char),
}

/// What one clause says. `known` tells whether the dictionary has a word in lower case, which
/// decides how names in capitals and in mixed case are read.
pub(crate) fn normalize(text: &str, known: &dyn Fn(&str) -> bool) -> Vec<Spoken> {
    let text = clean::clean(text);
    let pieces: Vec<Piece<'_>> = text.split_whitespace().flat_map(Piece::all).collect();
    let mut speaker =
        Speaker { known, out: Vec::new(), brackets: 0, quotes: 0, stop: Stop::Sentence };
    let mut next = 0;
    while let Some(piece) = pieces.get(next) {
        speaker.open(piece.lead);
        next += speaker.piece(Place::of(&pieces, next)) + 1;
        let trail = next.checked_sub(1).and_then(|last| pieces.get(last)).unwrap_or(piece).trail;
        speaker.close(trail, pieces.get(next).map(|piece| piece.core));
    }
    speaker.finish()
}

/// A run of characters without a space, apart from the marks around it.
#[derive(Debug, Clone, Copy, Default)]
struct Piece<'t> {
    lead: &'t str,
    core: &'t str,
    trail: &'t str,
}

impl<'t> Piece<'t> {
    /// The pieces of one token: most often one, more when marks stand inside it, as in
    /// "one,two" and "f(x)".
    fn all(token: &'t str) -> Vec<Self> {
        // Links and addresses hold marks that are not pauses.
        let whole = token.contains("://") || token.contains('@');
        let inside = token.trim_end_matches(|c| closes(c) || opens(c)).len();
        let mut pieces = Vec::new();
        let mut rest = token;
        while !rest.is_empty() {
            let (lead, after) = split_while(rest, |_, c| opens(c));
            let start = token.len() - after.len();
            let mut previous = ' ';
            let (core, after) = split_while(after, |at, c| {
                let next = token.get(start + at + c.len_utf8()..).and_then(|t| t.chars().next());
                let keep = start + at < inside && (whole || !breaks(previous, c, next));
                previous = c;
                keep
            });
            let (trail, after) = split_while(after, |_, c| closes(c));
            // A bracket that holds nothing, as after a function's name, is not said.
            let (trail, after) = after
                .strip_prefix("()")
                .map_or((trail, after), |after| split_while(after, |_, c| closes(c)));
            pieces.push(Self { lead, core, trail });
            rest = after;
        }
        pieces
    }
}

/// `text` before and from the first character that `keep` refuses.
fn split_while(text: &str, mut keep: impl FnMut(usize, char) -> bool) -> (&str, &str) {
    let end = text.char_indices().find(|&(at, c)| !keep(at, c)).map_or(text.len(), |(at, _)| at);
    text.split_at_checked(end).unwrap_or((text, ""))
}

const fn opens(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '"' | '\'')
}

const fn closes(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '\u{2026}' | '\u{2014}')
        || matches!(c, ')' | ']' | '}' | '"' | '\'')
}

/// Whether `c` ends a word although more follows in the same token.
fn breaks(previous: char, c: char, next: Option<char>) -> bool {
    let letter = next.is_some_and(|next| next.is_ascii_alphabetic());
    match c {
        ',' => !(previous.is_ascii_digit() && next.is_some_and(|next| next.is_ascii_digit())),
        '!' | '?' => letter,
        '\u{2014}' | '\u{2026}' | ';' | '"' | '(' | '[' | '{' | ')' | ']' | '}' => true,
        _ => false,
    }
}

/// One piece and what stands around it.
#[derive(Debug, Clone, Copy, Default)]
struct Place<'t> {
    /// What opens the piece, such as the apostrophe of "'90s".
    lead: &'t str,
    core: &'t str,
    /// The word before, empty where a sentence starts.
    before: &'t str,
    /// The next word, when no mark stands between.
    after: Option<&'t str>,
    /// The next word, when at most a full stop or a bracket stands between.
    beyond: &'t str,
    /// Whether a full stop follows at once.
    stopped: bool,
}

impl<'t> Place<'t> {
    fn of(pieces: &[Piece<'t>], at: usize) -> Self {
        let piece = pieces.get(at).copied().unwrap_or_default();
        let before = at.checked_sub(1).and_then(|before| pieces.get(before));
        let next = pieces.get(at + 1).filter(|next| next.lead.is_empty()).map(|next| next.core);
        let next = next.filter(|core| !core.is_empty());
        Self {
            lead: piece.lead,
            core: piece.core,
            before: before.filter(|b| !b.trail.contains(['.', '!', '?'])).map_or("", |b| b.core),
            after: next.filter(|_| piece.trail.is_empty()),
            beyond: next.filter(|_| matches!(piece.trail, "" | "." | ")")).unwrap_or_default(),
            stopped: piece.trail.starts_with('.'),
        }
    }

    /// `core` on its own, as one half of a range.
    fn alone(self, core: &'t str) -> Self {
        Self { core, before: self.before, ..Self::default() }
    }
}

/// Writes what is said.
struct Speaker<'k> {
    known: &'k dyn Fn(&str) -> bool,
    out: Vec<Spoken>,
    /// The brackets and quotes open now.
    brackets: usize,
    quotes: usize,
    /// Whose the full stop after the piece just read is.
    stop: Stop,
}

/// Whether a full stop after a piece ends the sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Sentence,
    /// It is part of an abbreviation, unless nothing follows: "Dr. Lee", "No. 5".
    Word,
    /// As [`Self::Word`], but a capital after it starts a sentence: "etc.", "5 p.m."
    Either,
}

impl Speaker<'_> {
    /// Reads one piece, and tells how many of the pieces after it were read with it.
    fn piece(&mut self, at: Place<'_>) -> usize {
        self.stop = Stop::Sentence;
        if let Some(extra) = self.abbreviation(at) {
            return extra;
        }
        let said = self.out.len();
        // A link or path of signs alone, such as "http://", is read as any other name.
        if (self.link(at.core) || self.file(at.core)) && self.out.len() > said {
            return 0;
        }
        self.quantity(at).unwrap_or_else(|| {
            self.name(at);
            0
        })
    }

    fn push(&mut self, spoken: Spoken) {
        if self.out.len() < MAX_SPOKEN {
            self.out.push(spoken);
        }
    }

    /// Fixed words apart by spaces: in lower case, or in capitals to be spelled.
    fn say(&mut self, words: &'static str) {
        for word in words.split_ascii_whitespace() {
            if word.starts_with(|c: char| c.is_ascii_uppercase()) {
                self.letters(word, false);
            } else {
                self.push(Spoken::Word(Cow::Borrowed(word)));
            }
        }
    }

    fn letters(&mut self, letters: &str, plural: bool) {
        /// Longer runs of letters are no name anyone spells.
        const MAX: usize = 12;
        let letters = letters.chars().filter(char::is_ascii_alphabetic).take(MAX);
        let letters: String = letters.map(|c| c.to_ascii_uppercase()).collect();
        if !letters.is_empty() {
            self.push(Spoken::Letters { letters, plural });
        }
    }

    fn open(&mut self, lead: &str) {
        for c in lead.chars() {
            match c {
                '"' => {
                    self.quotes += 1;
                    self.push(Spoken::Mark('\u{201c}'));
                }
                '\'' => {}
                _ => {
                    self.brackets += 1;
                    self.push(Spoken::Mark('('));
                }
            }
        }
    }

    /// The marks after a piece. One that closes what nothing opened is not said.
    fn close(&mut self, trail: &str, next: Option<&str>) {
        let owned = next.is_some_and(|next| match self.stop {
            Stop::Sentence => false,
            Stop::Word => true,
            Stop::Either => !next.starts_with(|c: char| c.is_ascii_uppercase()),
        });
        for c in trail.strip_prefix('.').filter(|_| owned).unwrap_or(trail).chars() {
            match c {
                '\'' => {}
                '"' if self.quotes == 0 => {}
                '"' => {
                    self.quotes -= 1;
                    self.push(Spoken::Mark('\u{201d}'));
                }
                ')' | ']' | '}' if self.brackets == 0 => {}
                ')' | ']' | '}' => {
                    self.brackets -= 1;
                    self.push(Spoken::Mark(')'));
                }
                _ => self.pause(c),
            }
        }
    }

    /// A pause, unless nothing is said yet or the last part is one: "..," is one pause, and
    /// "!?!?" is a question.
    fn pause(&mut self, c: char) {
        match self.out.last_mut() {
            None | Some(Spoken::Mark('(' | '\u{201c}')) => {}
            Some(Spoken::Mark(before)) if !matches!(before, ')' | '\u{201d}') => {
                if c == '?' {
                    *before = c;
                }
            }
            Some(Spoken::Mark(_) | Spoken::Word(_) | Spoken::Letters { .. }) => {
                self.push(Spoken::Mark(c));
            }
        }
    }

    /// What was said, or nothing when it is marks alone.
    fn finish(self) -> Vec<Spoken> {
        let said = self.out.iter().any(|part| !matches!(part, Spoken::Mark(_)));
        if said { self.out } else { Vec::new() }
    }
}
