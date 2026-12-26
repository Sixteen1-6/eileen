//! Where a reply is cut to be spoken (BUILD.md section 2.8, the TTS row): where a person would
//! pause, never inside a name, a date or an amount, since what is cut apart is read apart.
//!
//! - `!`, `?`, `;`, `:` and a full stop with a space after it end a clause at once, and so does a
//!   new line. A comma does from three words on, or twenty in a later clause, but not inside "Dec.
//!   21, 2026".
//! - Only after a word that may be shortened does a full stop wait for what follows. A small
//!   letter or a digit goes on with the clause ("Dec. 21", "3 p.m. in Room 5"). A capital ends it,
//!   but not after a title ("Dr. Smith"), after "a.m." or "p.m." only when the whole next word is
//!   no day or month ("3 p.m. Tuesday", "10 a.m. Anna will"), and after other initials ("U.S.
//!   Senate", "Elm St. It opens") only when it is a small one, such as "it", which starts a
//!   sentence there. Marks
//!   that close a quote or a bracket after the stop wait for a letter too: `"Is it?" she asked`.
//! - With no such end, a clause is cut near its most words, at the latest place where a person
//!   would pause: before a small word that leads a new phrase, never after one, and never beside
//!   a number or inside a name.
//!
//! What waiting costs. After an ordinary word: nothing. After one that may be shortened ("Dec",
//! "kg", or a short name such as "Anna") or a closing mark: one letter, which comes in the same
//! delta as the space before it when a model's tokens start with their space. After initials: one
//! word. A cut by words comes when the sixteenth word is over, if a phrase begins within the first
//! thirteen; otherwise with the seventeenth, or the nineteenth at most, or the twentieth when the
//! nineteenth ends in initials and must wait for the next word (the thirty-third or thirty-fourth
//! in a later clause). So at least four words follow every such cut.
//!
//! Why so many words. The voice reads each clause as a sentence of its own: it starts anew after a
//! cut and lets its tone fall before one. It makes sound within a frame, whatever the length of the
//! clause, so all that a longer first clause costs is the brain's time to write it, and the brain
//! writes far faster than anyone speaks. A clause of three to six words, as it was cut before, was
//! right for a voice that gave nothing until the whole clause was done. Later clauses are written
//! while the first is heard, so they end with their sentence. A sentence that the brain breaks off
//! for a tool call does not wait here: the harness ends each of its texts with an empty line.
//!
//! There is no timer here: when the brain pauses right after "at 3 p.m." and a space, that clause
//! waits for its next word or the end of the turn. Any sentence waits so when the pause comes
//! before the space after its full stop, since "3." may become "3.5".
//!
//! Every answer rests on the text up to there and is the same whatever follows, so a reply gives
//! the same clauses however it is split into deltas.
//!
//! What it gets wrong: "No." that opens a clause is taken for an answer, so "No. 5 won" is cut;
//! a shortened word that looks whole ("3 in. of rain") is cut before a small letter; and a
//! sentence that ends in initials or a short name before a name or a number ("Elm St. Anna has",
//! "vitamin C. Doctors say", "Anna. 3 friends") runs on into the next. Together under about sixteen
//! words (thirty after the first clause) that only delays them; past that, the cut by words may
//! fall after the next sentence's first words ("Elm St. Anna / is here."). Ranking the place after
//! such a stop first would cut inside names instead ("J. K. / Rowling", "St. / Mary's",
//! "No. / 5"), which is worse.
//!
//! Read first, and no code taken: Pipecat's `utils/text/simple_text_aggregator.py` (commit
//! f5ebf3e39d, BSD-2-Clause) looks one letter ahead after every full stop, and to the end of the
//! next word where that does not tell; `LiveKit` Agents' `tokenize/_basic_sent.py` (14f22c9bf4,
//! Apache-2.0) splits after initials before a list of words that start sentences; stream2sentence's
//! `quick_yield_boundary.py` and `avoid_pause_words.py` (0d94b786cf, Apache-2.0) force a first
//! fragment by words and list the ones not to stop at; Home Assistant's `sentence_stream.py`
//! (OHF-Voice/sentence-stream ba166de913, Apache-2.0) asks for a capital after a full stop. Rules
//! SB6 to SB8 of Unicode's UAX 29 do the same with a small letter or a digit. Here only a doubtful
//! word waits, the reply's own small words serve as that list, and the cut by words looks for the
//! start of a phrase.

/// The most text held back waiting for a boundary, in bytes; past it the text is cut anyway.
const MAX_BUFFER: usize = 4_096;
/// How many words more than its most a clause may have when no place before was a good one.
const STRETCH: usize = 2;
/// How many words are known to follow a cut by words, so that the rest is no scrap of a sentence,
/// such as "at noon.", which the voice would read as one of its own.
const REST: usize = 4;

/// How many words a clause has.
struct Length {
    /// From here a comma may end it.
    comma: usize,
    /// The fewest before a cut by words.
    least: usize,
    /// The most, if there is a good place to cut among them.
    most: usize,
}

const FIRST: Length = Length { comma: 3, least: 6, most: 16 };
const LATER: Length = Length { comma: 20, least: 20, most: 30 };

/// Shortened words that never end a sentence.
const TITLES: &str =
    "Mr Mrs Ms Dr Prof Mt Ft Lt Gen Capt Col Sgt Gov Sen Rep Rev vs e.g i.e cf approx";
/// Shortened words that [`kind`] would take for whole ones at a clause's start or in small letters.
const SHORTENED: &str = "Jan Feb Mar Apr Jun Jul Aug Sep Sept Oct Nov Dec Fig Vol fig vol no sec min max est etc \
    dept incl ext al";

/// Capital words that go on with a time, as in "3 p.m. Tuesday".
const DATES: &str = "Monday Tuesday Wednesday Thursday Friday Saturday Sunday Mon Tue Tues Wed \
    Thu Thur Thurs Fri Sat Sun January February March April June July August September \
    October November December Jan Feb Mar Apr Jun Jul Aug Sep Sept Oct Nov Dec";

/// Where the next clause of `text` ends, if one is complete. The first one of a reply needs a
/// letter or digit, or its most words: punctuation alone, such as a quote or code fence, may open
/// the ignore marker, and is no answer then.
pub(super) fn next_cut(text: &str, first: bool) -> Option<usize> {
    let most = text.floor_char_boundary(MAX_BUFFER);
    let cut = text.get(..most).and_then(|text| natural_cut(text, first));
    cut.or_else(|| (most < text.len()).then_some(most))
}

/// The same, for text no longer than [`MAX_BUFFER`].
fn natural_cut(text: &str, first: bool) -> Option<usize> {
    let length = if first { FIRST } else { LATER };
    let mut best: Option<(Place, usize)> = None;
    // The places too near to the last word to cut at yet, the oldest first.
    let mut near = [None; REST - 1];
    let mut last: Option<Word<'_>> = None;
    // Whether the text so far may be a clause, and whether this clause has said nothing yet.
    let (mut says, mut fresh) = (!first, true);
    for (word, count) in words(text).zip(1_usize..) {
        let before = last.replace(word).filter(|_| says && count > length.least);
        let spoken = word.text.contains(char::is_alphanumeric);
        says |= spoken;
        if says && word.ends(fresh, count >= length.comma)? {
            return Some(word.end);
        }
        fresh &= !spoken;
        near.rotate_left(1);
        let [.., newest] = &mut near;
        let far = std::mem::replace(newest, before.map(|b| (place(b.text, word.text), b.end)));
        best = best.max(far);
        let wanted = match count.checked_sub(length.most) {
            None => None,
            Some(0) if !says => return Some(word.end),
            Some(0) => Some(Place::Phrase),
            Some(1..=STRETCH) => Some(Place::Part),
            Some(_) => Some(Place::Never),
        };
        if let Some((_, at)) = best.filter(|(place, _)| wanted.is_some_and(|w| *place >= w)) {
            return Some(at);
        }
        if let Some(line) = word.gap().find('\n').filter(|_| says) {
            return Some(word.end + line + 1);
        }
    }
    None
}

/// A word that white space follows, so it is complete.
#[derive(Clone, Copy)]
struct Word<'t> {
    text: &'t str,
    /// Where it ends.
    end: usize,
    /// What follows it, from the space on.
    after: &'t str,
}

fn words(text: &str) -> impl Iterator<Item = Word<'_>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let rest = text.get(at..)?;
        let start = at + rest.len() - rest.trim_start().len();
        at = start + text.get(start..)?.find(char::is_whitespace)?;
        Some(Word { text: text.get(start..at)?, end: at, after: text.get(at..)? })
    })
}

impl Word<'_> {
    /// The white space after it, as far as it has come.
    fn gap(&self) -> &str {
        self.after.get(..self.after.len() - self.after.trim_start().len()).unwrap_or_default()
    }

    /// What the next word starts with, past the marks that open it. `None` until it comes.
    fn next(&self) -> Option<(char, &str)> {
        let next = self.after.trim_start().trim_start_matches(opens);
        next.chars().next().map(|c| (c, next))
    }

    /// Whether its own punctuation ends the clause; `None` until the text after it tells. `fresh`
    /// when the clause says nothing before it, `comma` when a comma may end it.
    fn ends(&self, fresh: bool, comma: bool) -> Option<bool> {
        let open = self.text.trim_end_matches(closes);
        let closed = open.len() < self.text.len();
        match open.chars().next_back() {
            _ if self.after.starts_with('\n') => Some(true),
            Some(';' | ':') => Some(!closed),
            Some(',') if closed || !comma => Some(false),
            Some(',') if has_digit(open) => self.next().map(|(c, _)| !c.is_numeric()),
            Some(',') => Some(true),
            Some('.') if !open.ends_with("..") => self.stops(kind(core(open), fresh), closed),
            Some('.' | '!' | '?') => self.stops(Kind::Whole, closed),
            _ => Some(false),
        }
    }

    /// Whether the mark at its end is the sentence's, for a word of this `kind`. `closed` when a
    /// quote or bracket closes after the mark.
    fn stops(&self, kind: Kind, closed: bool) -> Option<bool> {
        match kind {
            Kind::Item => return Some(false),
            Kind::Whole if !closed => return Some(true),
            Kind::Whole | Kind::Short | Kind::Initials | Kind::Title | Kind::Clock => {}
        }
        if self.gap().contains('\n') {
            return Some(true);
        }
        let (c, next) = self.next()?;
        if c.is_lowercase() || c.is_numeric() {
            return Some(c.is_numeric() && kind == Kind::Whole);
        }
        match kind {
            Kind::Title => Some(!c.is_uppercase()),
            Kind::Initials if c.is_uppercase() => {
                next.split_once(char::is_whitespace).map(|(next, _)| small(next).is_some())
            }
            Kind::Clock if c.is_uppercase() => {
                next.split_once(char::is_whitespace).map(|(next, _)| !lists(DATES, core(next)))
            }
            Kind::Whole | Kind::Item | Kind::Short | Kind::Initials | Kind::Clock => Some(true),
        }
    }
}

/// What a word before a full stop may be.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A whole word: the stop is the sentence's.
    Whole,
    /// The number or letter of a list's item, as in "1. Do this".
    Item,
    /// One that may be shortened and may end a sentence: "Dec", "Inc", "kg".
    Short,
    /// Initials, or "St", which is a street or a saint.
    Initials,
    /// One of [`TITLES`].
    Title,
    /// "a.m." or "p.m.": a capital starts a sentence after it, but for a day or a month.
    Clock,
}

/// The kind of `word`, without the marks around it. `fresh` when it starts its clause: what looks
/// shortened there, as "No" or "Sure" may, is an answer.
fn kind(word: &str, fresh: bool) -> Kind {
    let letters = |text: &str| text.chars().all(|c| c.is_ascii_alphabetic());
    let single = word.len() == 1 && letters(word);
    let number = word.len() <= 2 && has_digit(word);
    let dotted = word.contains('.')
        && word.split('.').all(|part| (1..=2).contains(&part.len()) && letters(part));
    let named = word.starts_with(char::is_uppercase);
    if fresh && (single || number) {
        Kind::Item
    } else if matches!(word.to_ascii_lowercase().as_str(), "a.m" | "p.m") {
        Kind::Clock
    } else if lists(TITLES, word) {
        Kind::Title
    } else if word == "St" || dotted || (single && named && word != "I") {
        Kind::Initials
    } else if lists(SHORTENED, word) {
        Kind::Short
    } else if fresh || !letters(word) || !(1..=5).contains(&word.len()) {
        Kind::Whole
    } else {
        // "Prof" and "Inc", or no vowel, as in "kg" and "Blvd", but not "GB".
        let small = word.chars().skip(1).all(|c| c.is_ascii_lowercase());
        let vowel = word.to_ascii_lowercase().contains(['a', 'e', 'i', 'o', 'u', 'y']);
        if small && ((named && word.len() <= 4) || !vowel) { Kind::Short } else { Kind::Whole }
    }
}

/// How good a place between two words is to pause at, the worst first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    /// Beside a number, inside a name or after a title.
    Never,
    /// After a small word, which leads what follows it.
    Led,
    /// Between two other words, or before a small word that clings to the one before it.
    Plain,
    /// Before "to", "the" and the like: a part of the phrase begins.
    Part,
    /// Before a small word that begins a phrase, or after a dash.
    Phrase,
}

/// How good the place between `before` and `after` is.
fn place(before: &str, after: &str) -> Place {
    let numbers = has_digit(before) || has_digit(after) || core(after) == "No";
    let names = starts_large(before) && starts_large(after);
    match (small(before), small(after)) {
        _ if numbers || lists(TITLES, core(before)) => Place::Never,
        (Some(_), _) => Place::Led,
        _ if before.ends_with(['-', '\u{2013}', '\u{2014}']) => Place::Phrase,
        (None, None) if names => Place::Never,
        (None, None) => Place::Plain,
        // "Romeo and Juliet".
        (None, Some(_)) if starts_large(before) && matches!(after, "and" | "or") => Place::Plain,
        (None, Some(place)) => place,
    }
}

/// How good the place before `word` is, if it is a small word, one that leads what follows it: an
/// article, a preposition, a conjunction, a pronoun or an auxiliary verb.
fn small(word: &str) -> Option<Place> {
    let word = core(word).split(['\'', '\u{2019}']).next().unwrap_or_default().to_ascii_lowercase();
    Some(match word.as_str() {
        "and" | "or" | "but" | "nor" | "so" | "because" | "if" | "when" | "while" | "where"
        | "which" | "who" | "what" | "how" | "whether" | "since" | "until" | "unless"
        | "although" | "though" | "that" | "then" | "with" | "without" | "for" | "from" | "in"
        | "into" | "on" | "onto" | "at" | "by" | "about" | "over" | "under" | "after"
        | "before" | "through" | "during" | "between" | "i" | "he" | "she" | "we" | "they"
        | "is" | "are" | "was" | "were" | "has" | "have" | "had" | "do" | "does" | "did"
        | "will" | "would" | "can" | "could" | "should" | "may" | "might" | "must" => Place::Phrase,
        "to" | "the" | "my" | "your" | "his" | "its" | "our" | "their" | "this" | "these"
        | "those" => Place::Part,
        "a" | "an" | "of" | "than" | "as" | "am" | "be" | "been" | "not" | "no" | "it" | "you"
        | "her" | "there" => Place::Plain,
        _ => return None,
    })
}

/// `word` without the marks around it.
fn core(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

fn has_digit(word: &str) -> bool {
    word.contains(char::is_numeric)
}

fn starts_large(word: &str) -> bool {
    core(word).starts_with(char::is_uppercase)
}

/// Whether a list of words with spaces between them has `word`.
fn lists(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|listed| listed == word)
}

/// Marks that may close a quote, a bracket or Markdown after a full stop.
const fn closes(c: char) -> bool {
    matches!(c, '"' | '\'' | '\u{201d}' | '\u{2019}' | '\u{bb}' | ')' | ']' | '}' | '*' | '_' | '`')
}

/// Marks that may stand before a word's first letter or digit.
const fn opens(c: char) -> bool {
    matches!(c, '"' | '\'' | '\u{201c}' | '\u{2018}' | '\u{ab}' | '(' | '[' | '{' | '*' | '_' | '`')
        || matches!(c, '$' | '\u{20ac}' | '\u{a3}' | '#' | '~')
}

#[cfg(test)]
mod tests {
    use super::super::Cutter;

    /// The clauses of `text`, given to the cutter whole or one character at a time.
    fn cut(text: &str, split: bool) -> Vec<String> {
        let mut cutter = Cutter::default();
        let mut clauses = Vec::new();
        if split {
            for c in text.chars() {
                clauses.extend(cutter.push(&c.to_string()));
            }
        } else {
            clauses.extend(cutter.push(text));
        }
        clauses.extend(cutter.finish());
        clauses
    }

    /// Each row is a reply with ` / ` where it is to be cut. All wrong rows are shown at once.
    fn check(rows: &[&str]) {
        let mut wrong = Vec::new();
        for row in rows {
            let text = row.replace(" / ", " ").replace(" /\n", "\n");
            let expected = row.replace(" /\n", " / ");
            for split in [false, true] {
                let got = cut(&text, split).join(" / ");
                if got != expected {
                    wrong.push(format!("split {split}\n  gave {got:?}\n  want {expected:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
    }

    /// The same, with words around each row that offer no place to cut, so that the cut by words
    /// falls in the row.
    fn check_long(rows: &[&str]) {
        let long = |row: &&str| {
            let row = row.trim_end_matches(['.', '?']);
            format!(
                "Anna Bella Clara Dora Emma Fiona Greta {row} Hanna Irma Julia Karla Lena Mona."
            )
        };
        let rows: Vec<String> = rows.iter().map(long).collect();
        check(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    }

    #[test]
    fn names_dates_and_amounts_stay_whole() {
        check_long(&[
            "Your next meeting / is with St. Mary's Hospital.",
            "Your meeting with Dr. Smith / is on Dec. 21 at 3 p.m. in Room 5.",
            "The disk now / has about 12 GB free.",
            "That would cost / about $5 million a year.",
            // Titles and initials.
            "Mr. and Mrs. Jones / are at the door.",
            "I emailed Prof. Lee / about the exam.",
            "The trail up Mt. Whitney / is closed.",
            "That book / is by J. K. Rowling and her editor.",
            "The U.S. Senate has voted / on it.",
            "Lakers vs. Celtics / is on at seven.",
            "The weather in San Francisco / is cloudy today.",
            "The play Romeo and Juliet starts / at eight tonight.",
            "Tonight Manchester United plays / Real Madrid Football Club Reserve Team again.",
            // Dates and times.
            "We met at 9 a.m. / on Monday and talked for an hour.",
            "My flight lands / at 10:45 in Paris.",
            "It is a quarter past three / in the afternoon.",
            "It is a quarter to five / in the morning there.",
            // Amounts, versions and references.
            "Last train rides home usually take us / approx. fifty minutes today.",
            "The new build uses / about 3.5 GB of memory.",
            "Please update Node / to version 22.4 before Friday.",
            "The chart / is in Fig. 3 on p. 12.",
            "It works / on iPhone 15 and later.",
            "Your account number / is 4 8 15 16 23 42.",
            "You can find / it in suite No. 5 on the left.",
        ]);
        check(&[
            "See No. 5",
            "On Dec. 21, 2026, / we leave for Rome.",
            "Jan. 4 is free all day.",
            "The call is at 3 p.m. Tuesday.",
            "It costs $5.99 a month.",
            "The trip takes approx. five hours.",
            "It is 12 km. / Anna runs there every day.",
        ]);
    }

    #[test]
    fn a_sentence_ends_where_it_did() {
        check(&[
            "Sure. / Anna's call is at five.",
            "Done. / I moved it to Friday.",
            "No. / 3 tests failed in main.rs.",
            "Yes. / 12 of them are new.",
            "Your build is done. / 3 tests failed in main.rs.",
            "Paris is the capital of France. / It has two million people.",
            "Version 1.2.3 is out. / It fixes the crash.",
            "I saved it in notes.txt. / Do you want it open?",
            "The meeting is in Room 5. / Bring your laptop.",
            "It opened in 2026. / The owner is Greek.",
            "You have 12 GB. / That is enough.",
            "You have 12 GB. / 8 are in use.",
            "I sent it to Anna. / Nothing else is due.",
            "He works at Acme Inc. / His desk is upstairs.",
            // After initials a small word starts a sentence.
            "It is 3 p.m. / You have a call with Anna at four.",
            "He lives in the U.S. / They moved there in 2019.",
            "He was older than I. / Nobody knew.",
            // After a time a capital starts a sentence, but for a day or a month.
            "Your appointment is at 10 a.m. / Anna will meet you there.",
            "Your train leaves at 9 a.m. / Tickets are in your email inbox already.",
            "Your flight is at 6 a.m. / Tomorrow you land in Rome.",
            "Meet me at 9 a.m. / Today we fly to Rome and then on to Paris.",
            "Come at 8 p.m. / May I bring a friend along to the dinner?",
            "It starts at 7 p.m. Friday, / so leave early.",
            "We land at 6 a.m. December 3rd.",
            // Known misses, as the module doc says.
            "The shop is on Elm St. Anna has the key and will open it soon.",
            "Take vitamin C. Doctors say it helps with colds in the winter months.",
            "I met Anna. 3 friends came along with us to the beach that day.",
            "The shop is on Elm St. / It opens at nine.",
            "Take vitamin C. / It may help.",
            "Is it late? / Yes, it is past ten.",
            "Great news! / the tests pass.",
            "Two things: / the build is green, and Anna called.",
            "It rained; / the game is off.",
            "Bring pens, paper, / ink, etc. / The room is booked.",
        ]);
    }

    #[test]
    fn lists_quotes_markdown_and_other_scripts_read_as_well_as_before() {
        check(&[
            "1. Open the app. /\n2. Press start. /\n3. Wait a minute.",
            "A. Open the app. / B. Wait a minute.",
            "Two ways: / 1. Call them. / 2. Write to them.",
            "- Milk. /\n- Eggs, two dozen. /\n- Bread",
            "Use a faster model, / e.g. Qwen or Llama.",
            "Hmm... / let me check that.",
            "Wait... / Anna is calling.",
            "I called Ben... / then Anna.",
            "He said \"I am late.\" / Then he left.",
            "The log says \"it failed.\" / 3 tests are red.",
            "\"Are you coming?\" she asked. / I said yes.",
            "(It is open.) / Shall I close it?",
            "It is ready (see Fig. 3). / Anything else?",
            "**Done.** / The build passed.",
            "`main.rs` is fixed. / **Next:** the docs.",
            "All done! / \u{1f389} The tests pass.",
            "It is done \u{1f389}. / Next, the docs.",
            "Look at example.com/a.b. / It has more.",
            "done. / i moved it. / anything else?",
            "Le train part \u{e0} 5 h. / Vous avez le temps.",
            "Der Zug f\u{e4}hrt um 5 Uhr ab. / Sie haben noch Zeit.",
            "\u{92f}\u{939} \u{920}\u{940}\u{915} \u{939}\u{948}. / \u{905}\u{917}\u{932}\u{93e} \u{915}\u{93e}\u{92e}.",
            "\u{5df2}\u{5b8c}\u{6210}. / \u{4e0b}\u{4e00}\u{6b65}.",
            "The file is ready - I put it in the shared folder.",
            "- - - Rivers carry water to the sea.",
            "Please call your mother at five /\nThen call Anna.",
        ]);
    }

    #[test]
    fn a_long_sentence_is_cut_where_a_phrase_begins() {
        check_long(&[
            "I put the file / in the shared folder.",
            "I can set a timer / for ten minutes if you like.",
            "She will call you back / at half past two.",
            "The build passed today - / nothing else is left.",
            "What time works best / for you on Friday?",
            "Rivers carry water / to the sea.",
            "Rivers carry fresh water / to the salty sea.",
            // No phrase begins, so the latest plain place is taken, but never before a number.
            "Rivers carry cold fresh water toward salty / seas 12 times yearly.",
            "The first step is quick, / the second one takes a while, and the last one is up to you.",
            "The plan is simple: / first we copy every photo from the old laptop to the new drive while \
                the laptop is still plugged in near the window / and then we check that nothing \
                is missing before the old disk is wiped",
            "The plan is simple: / first we copy every photo from the old laptop to the new drive while \
                the laptop is still plugged in near one big window / until somebody finally finds \
                another plug socket upstairs",
        ]);
    }

    /// A sentence that is not too long is spoken whole, so the voice reads it as one.
    #[test]
    fn a_first_sentence_is_whole_unless_it_is_long() {
        check(&[
            "I put the file in the shared folder.",
            "It's about seventy degrees and sunny right now in New York.",
            "I'd start with the login page because that's where most of the errors come from.",
            "I have moved your dentist appointment to Friday at noon.",
            "It looks like the build failed / because the disk ran out of space while it was linking \
                the final binary.",
            // What is left over is never a scrap.
            "The build failed because the disk ran out of space / while linking the final binary at \
                noon.",
            // A cut in the first five words saves nothing.
            "Our newest office down town has / Anna Bella Clara Dora Emma Fiona Greta Hanna Irma \
                Julia Karla Lena Mona Nora.",
            // A comma ends a later clause from its twentieth word on.
            "Paris, I think. / After that, I'd look at the slow query on the dashboard, which takes \
                nine seconds.",
            "Sure. / I'd copy the photos from the laptop to the drive while it is still plugged in \
                near the window, then check that nothing is missing.",
            "Sure. / I'd copy the photos from the old laptop to the drive while it is still plugged \
                in near the window, / then check that nothing is missing.",
        ]);
    }

    /// No place to cut comes, so the count ends it.
    #[test]
    fn numbers_and_names_without_end_are_cut_all_the_same() {
        let numbers: Vec<String> = (1..=60).map(|n| format!("{n}{n}{n}")).collect();
        let clauses = cut(&numbers.join(" "), false);
        let words: Vec<_> = clauses.iter().map(|clause| clause.split(' ').count()).collect();
        assert_eq!(words, [15, 29, 16]);
        let clauses = cut(&"x".repeat(3 * super::MAX_BUFFER - 1), true);
        assert_eq!(clauses.iter().map(String::len).collect::<Vec<_>>(), [4_096, 4_096, 4_095]);
        // The space before it is no part of it, whenever it comes.
        for start in ["It is late. ", "---ignore--- "] {
            let text = format!("{start}{}", "x".repeat(super::MAX_BUFFER + 1));
            for split in [false, true] {
                assert_eq!(cut(&text, split).last().map(String::len), Some(1), "{start:?} {split}");
            }
        }
    }
}
