//! The addressee gate in its minimal form (BUILD.md section 2.8, rules 1, 3 and 4): the name,
//! the conversation window, and a full built-in command. The score of rule 5 and the speech level
//! come with the full core: until then a follow-up that resolves is the score, worth the two points
//! it needs (rule 5), so it passes as unsure. During a call the name must come first, even for a
//! built-in command, and while other audio plays only a few commands pass without it (`beside`).
//! What these rules leave undecided in quiet waits for the judge (`judge`).
//!
//! The name matches phonetically: a word matches when its Soundex code equals the name's
//! (two leading vowels count as one letter, since recognizers swap them) and its normalised
//! Levenshtein distance from the name is under one third, so "Aileen" is Eileen and "Ellen"
//! is not. The calibration's name aliases match the same way.
//!
//! A recognizer also writes the name's sounds in ways that rule refuses: "Iolen", "Ilene", "I
//! lean" (docs/wp/WP1-core.md has the measure). So a word that spells the same sounds is the
//! name too ([`sounds`]). Two words that do ("I lean") are ordinary English as well, so at the
//! start of an utterance they are a near miss: it goes to the brain marked unsure, which may
//! ignore it. In a call, where only the name counts, a near miss is nothing.
//!
//! A pause ends a turn, often in the middle of a request, and what comes after it has no name of
//! its own. So speech that starts soon after a turn that was for Eileen goes on with it
//! ([`GoesOn`]), also when she has begun to answer, and the name said alone calls her: what is said
//! next is for her.

use eileen_contracts::ids::{MonoTime, TurnId};

/// Words that, said alone during a barge-in, are a backchannel and resume playback.
const BACKCHANNELS: &[&str] =
    &["mm-hm", "mhm", "mm", "mmm", "uh-huh", "yeah", "yep", "right", "okay", "ok", "sure", "uh"];

/// Words left out of the content words of Eileen's last turn.
const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "but", "for", "from", "has", "have", "her", "his", "into", "its",
    "it's", "not", "now", "of", "on", "or", "our", "she", "that", "the", "their", "them", "then",
    "there", "they", "this", "to", "was", "were", "what", "when", "with", "you", "your",
];

/// Words people say before the name to call someone ("hey Eileen") or while they start to speak.
/// Words that also start talk about her ("so Eileen said", "yeah Eileen did that") are left out.
const OPENERS: &[&str] =
    &["hey", "hi", "hello", "okay", "ok", "alright", "um", "uh", "no", "please"];

/// Words that only call when they are all that is said with the name ("Hey Eileen"). The other
/// [`OPENERS`] can be an answer ("Okay, Eileen") or a greeting to give back.
const CALLS: &[&str] = &["hey", "um", "uh"];

/// Nanoseconds in a second.
const NS_PER_S: u64 = 1_000_000_000;

/// How long after a request's turn speech may start and still go on with it, in seconds. The turn
/// ends 0.2 to 1.2 s into a pause, or 2.5 s after a word such as "and", and speech is known to have
/// started 0.3 s into it, so this takes pauses of about two seconds.
const GOES_ON_S: u16 = 2;

/// How many turns in a row may go on with one request, so that talk in the room right after it
/// does not reach the brain for long.
const GOES_ON_MAX: u8 = 3;

/// Milliseconds in an audio frame.
const FRAME_MS: u64 = 32;

/// An utterance's words, lower case, with punctuation stripped from each end of each word
/// (an apostrophe or hyphen inside a word stays).
pub(crate) fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .filter(|word| !word.is_empty())
        .collect()
}

/// An utterance with the assistant's name taken off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stripped {
    /// Whether it has the name.
    pub(crate) called: Called,
    /// Its other words, lower case, for the resolver.
    pub(crate) rest: String,
}

/// Whether an utterance calls Eileen by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Called {
    /// It began, after any [`OPENERS`], or ended with the name (rule 1).
    ByName,
    /// It began, after any [`OPENERS`], with two words that together spell the name's sounds, and
    /// said more after them.
    Near,
    No,
}

impl Stripped {
    /// Whether it began or ended with the name itself.
    pub(crate) const fn named(&self) -> bool {
        matches!(self.called, Called::ByName)
    }

    /// Whether it only calls her: the name, and nothing said to it.
    pub(crate) fn only_calls(&self) -> bool {
        self.named() && self.rest.split_whitespace().all(|word| CALLS.contains(&word))
    }
}

/// Takes the name, or one of its aliases, off the start or the end of `text`, with any
/// [`OPENERS`] before it. With `leading_only`, in a call, nothing may come before the name: the
/// others in the call greet each other that way.
pub(crate) fn strip_name(text: &str, names: &[String], leading_only: bool) -> Stripped {
    let said = words(text);
    let openers = if leading_only {
        0
    } else {
        said.iter().take_while(|word| OPENERS.contains(&word.as_str())).count()
    };
    for name in names {
        let name_words = words(name);
        let count = name_words.len();
        if count == 0 || said.len() < count {
            continue;
        }
        // From the first word on, so an alias that begins like an opener ("hi lean") matches.
        for start in 0..=openers {
            let end = start.saturating_add(count);
            if said.get(start..end).is_some_and(|lead| matches_name(lead, &name_words)) {
                let after = said.get(end..).unwrap_or_default();
                // Only openers and the name ("okay, Eileen"): the openers are what was said.
                let rest = if after.is_empty() { said.get(..start) } else { Some(after) };
                let rest = rest.unwrap_or_default().join(" ");
                return Stripped { called: Called::ByName, rest };
            }
        }
        if leading_only {
            continue;
        }
        let tail_at = said.len() - count;
        let tail = said.get(tail_at..).is_some_and(|tail| matches_name(tail, &name_words));
        if tail {
            return Stripped {
                called: Called::ByName,
                rest: said.get(..tail_at).unwrap_or_default().join(" "),
            };
        }
    }
    let near = if leading_only { None } else { near_miss(&said, openers, names) };
    let called = if near.is_some() { Called::Near } else { Called::No };
    Stripped { called, rest: near.unwrap_or(&said).join(" ") }
}

/// What follows a near miss of one of `names` in `said`, whose first `openers` words are openers.
fn near_miss<'a>(said: &'a [String], openers: usize, names: &[String]) -> Option<&'a [String]> {
    (0..=openers).find_map(|start| match said.get(start..)? {
        // "I'll lean on" is not her name.
        [first, second, rest @ ..] if !rest.is_empty() && !first.contains('\'') => {
            let heard = sounds(&format!("{first}{second}"));
            let near = heard.is_some() && names.iter().any(|name| sounds(name) == heard);
            near.then_some(rest)
        }
        _ => None,
    })
}

fn matches_name(said: &[String], name: &[String]) -> bool {
    said.len() == name.len() && said.iter().zip(name).all(|(word, part)| sounds_like(word, part))
}

/// Whether one lower-case word sounds like one part of the assistant's name. The simulator
/// shares this pronunciation test but checks the position of the name independently.
#[must_use]
pub fn sounds_like(word: &str, name: &str) -> bool {
    if word == name {
        return true;
    }
    let (Some(a), Some(b)) = (soundex(word), soundex(name)) else { return false };
    let longest = word.chars().count().max(name.chars().count());
    a == b
        && (levenshtein(word, name).saturating_mul(3) < longest
            || sounds(name).is_some_and(|name| sounds(word) == Some(name)))
}

/// The fewest letters of a name whose other spellings are looked for. A shorter one's are mostly
/// words of their own ("Ann" and "an").
const SPELLED_FROM: usize = 5;

/// The sounds `word` spells, for telling spellings of one name apart from other names: its
/// letters, with each doubled consonant written once, no silent "e" at the end, and one spelling
/// for each of the two vowel sounds that English writes in the most ways, the long "i" that
/// starts "Eileen" and the long or short "e" and "i" inside a word. An "i" that a silent "e" makes
/// long stays an "i", so "eyeline" is another word. `None` under [`SPELLED_FROM`] letters, and for
/// anything that is not one word.
fn sounds(word: &str) -> Option<String> {
    const LONG_I: [&str; 11] = ["i", "y", "ei", "ey", "eye", "ai", "ay", "aye", "ie", "ia", "io"];
    const LONG_E: [&str; 6] = ["e", "ee", "ea", "ei", "ie", "i"];
    if word.contains(char::is_whitespace) {
        return None;
    }
    let letters: Vec<char> = word
        .chars()
        .filter(char::is_ascii_alphabetic)
        .map(|letter| letter.to_ascii_lowercase())
        .collect();
    if letters.len() < SPELLED_FROM {
        return None;
    }
    let mut out = String::new();
    let mut first = true;
    let mut end = 0;
    for run in letters.chunk_by(|a, b| is_vowel(*a) == is_vowel(*b)) {
        end += run.len();
        let after = letters.get(end..).unwrap_or_default();
        let last = after.is_empty();
        let text: String = run.iter().collect();
        let long_by_e = text == "i" && matches!(after, [c, 'e'] if !is_vowel(*c));
        if !run.first().copied().is_some_and(is_vowel) {
            let mut letters = run.to_vec();
            letters.dedup();
            out.extend(letters);
        } else if first && LONG_I.contains(&text.as_str()) {
            out.push('I');
        } else if !first && last && text == "e" {
            // Silent, as in "Ilene".
        } else if !first && !long_by_e && LONG_E.contains(&text.as_str()) {
            out.push('E');
        } else {
            out.push_str(&text);
        }
        first = false;
    }
    Some(out)
}

/// The Soundex code of a word's letters: its first letter (any vowel counts as `a`) and
/// three digits. `None` for a word with no letters.
pub(crate) fn soundex(word: &str) -> Option<(char, [u8; 3])> {
    let mut letters =
        word.chars().filter(char::is_ascii_alphabetic).map(|c| c.to_ascii_lowercase());
    let first = letters.next()?;
    let lead = if is_vowel(first) { 'a' } else { first };
    let mut digits = [0_u8; 3];
    let mut filled = 0_usize;
    let mut last = code(first);
    for letter in letters {
        let digit = code(letter);
        if digit != 0
            && digit != last
            && let Some(slot) = digits.get_mut(filled)
        {
            *slot = digit;
            filled += 1;
        }
        if letter != 'h' && letter != 'w' {
            last = digit;
        }
    }
    Some((lead, digits))
}

const fn is_vowel(letter: char) -> bool {
    matches!(letter, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}

/// A letter's Soundex digit; 0 for vowels, `h`, `w` and anything else.
const fn code(letter: char) -> u8 {
    match letter {
        'b' | 'f' | 'p' | 'v' => 1,
        'c' | 'g' | 'j' | 'k' | 'q' | 's' | 'x' | 'z' => 2,
        'd' | 't' => 3,
        'l' => 4,
        'm' | 'n' => 5,
        'r' => 6,
        _ => 0,
    }
}

/// The Levenshtein distance between two words, by characters.
pub(crate) fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row.first().copied().unwrap_or(i);
        if let Some(first) = row.first_mut() {
            *first = i + 1;
        }
        for (j, cb) in b.iter().enumerate() {
            let above = row.get(j + 1).copied().unwrap_or(usize::MAX);
            let left = row.get(j).copied().unwrap_or(usize::MAX);
            let cost = usize::from(ca != *cb);
            let best = diagonal
                .saturating_add(cost)
                .min(above.saturating_add(1))
                .min(left.saturating_add(1));
            diagonal = above;
            if let Some(cell) = row.get_mut(j + 1) {
                *cell = best;
            }
        }
    }
    row.last().copied().unwrap_or(0)
}

/// Whether the words, said alone, are a backchannel ("mm-hm", "yeah", "right").
pub(crate) fn is_backchannel(rest: &str) -> bool {
    let said = words(rest);
    !said.is_empty() && said.len() <= 2 && said.iter().all(|w| BACKCHANNELS.contains(&w.as_str()))
}

/// Whether `said` may be Eileen's own voice, come back through the microphone while she said
/// `hers`: at least two in three of its words are hers, in her order. A recognizer writes some of
/// them wrong, and a user's own words share only a few with hers, scattered.
pub(crate) fn is_echo(said: &str, hers: &str) -> bool {
    let (said, hers) = (words(said), words(hers));
    // The most words that both have in the same order, one row of `hers` for each word of `said`.
    let mut row = vec![0_usize; hers.len()];
    for word in &said {
        let (mut left, mut diagonal) = (0, 0);
        for (cell, her) in row.iter_mut().zip(&hers) {
            let above = *cell;
            *cell = if word == her { diagonal + 1 } else { above.max(left) };
            (left, diagonal) = (*cell, above);
        }
    }
    let shared = row.last().copied().unwrap_or(0);
    !said.is_empty() && shared.saturating_mul(3) >= said.len().saturating_mul(2)
}

/// The content words of something Eileen said, for the follow-up feature: lower case, short
/// and stop words dropped, each once, at most 24.
pub(crate) fn content_words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in words(text) {
        let keep = word.chars().count() > 2 && !STOP_WORDS.contains(&word.as_str());
        if keep && !out.contains(&word) && out.len() < 24 {
            out.push(word);
        }
    }
    out
}

/// What the gate decided, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Rule 1: it began, after any [`OPENERS`], or ended with the name.
    Named,
    /// Rule 3: inside the conversation window, a full built-in command.
    Window,
    /// Rules 3 and 5: inside the conversation window, a follow-up that resolves against
    /// Eileen's last turn. It passes on a score, so the brain has the last word.
    Unsure,
    /// Rule 1, almost: it began with two words that spell the name's sounds ("I lean"). The
    /// brain has the last word, as for [`Self::Unsure`].
    Near,
    /// The name was said alone just before it, so it is what she was called for.
    Called,
    /// It goes on with a request that a pause cut. Its words join that request while nothing of
    /// the answer has come, and otherwise the brain has the last word, as for [`Self::Unsure`].
    GoesOn,
    /// Rule 4: a full built-in command, outside the window.
    Command,
    /// Nothing addressed it, and the judge of unnamed speech said yes. The brain has the last word.
    JudgeYes,
    /// The same, and the judge could not tell or did not answer in time.
    JudgeUnsure,
    /// Nothing addressed it, and the user lets the brain hear all such speech.
    Unjudged,
    /// Typed in Eileen's own UI or sent from the command line: no gate.
    Typed,
    /// The judge said that it was not for Eileen: shown greyed, as [`Self::Greyed`].
    JudgeNo,
    /// Nothing addressed it: shown greyed, never stored, never a bus event.
    Greyed,
}

impl Decision {
    /// Whether the turn was addressed.
    pub(crate) const fn addressed(self) -> bool {
        !matches!(self, Self::Greyed | Self::JudgeNo)
    }

    /// Whether the brain decides if it was meant for Eileen.
    pub(crate) const fn unsure(self) -> bool {
        matches!(self, Self::Unsure | Self::Near | Self::GoesOn | Self::Unjudged) || self.judged()
    }

    /// Whether the judge of unnamed speech let it through.
    pub(crate) const fn judged(self) -> bool {
        matches!(self, Self::JudgeYes | Self::JudgeUnsure)
    }

    /// Whether it may well be talk in the room, which Eileen does not answer with a sound before the
    /// brain has said that it was for her.
    pub(crate) const fn silent(self) -> bool {
        matches!(self, Self::JudgeUnsure | Self::Unjudged)
    }

    /// The decision as the `addressee` span records it.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Named => "name",
            Self::Window => "window",
            Self::Unsure => "unsure",
            Self::Near => "near",
            Self::Called => "called",
            Self::GoesOn => "goes_on",
            Self::Command => "command",
            Self::JudgeYes => "judge_yes",
            Self::JudgeUnsure => "judge_unsure",
            Self::Unjudged => "unjudged",
            Self::Typed => "typed",
            Self::JudgeNo => "judge_no",
            Self::Greyed => "greyed",
        }
    }

    /// Why, in a few words, for the `addressee` span.
    pub(crate) const fn reason(self) -> &'static str {
        match self {
            Self::Named => "it began or ended with the name",
            Self::Window => "a command inside the conversation window",
            Self::Unsure => "a follow-up inside the conversation window",
            Self::Near => "it began with two words that sound like the name",
            Self::Called => "the name was said alone just before",
            Self::GoesOn => "it goes on with the request just before",
            Self::Command => "a full built-in command",
            Self::JudgeYes => "the judge says that it was meant for Eileen",
            Self::JudgeUnsure => "the judge cannot tell, or was late",
            Self::Unjudged => "the user lets the brain hear all that is said",
            Self::Typed => "typed or sent, not spoken",
            Self::JudgeNo => "the judge says that it was not meant for Eileen",
            Self::Greyed => "not addressed",
        }
    }
}

/// What the gate knows about one spoken utterance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Facts {
    /// Whether it has the name.
    pub(crate) called: Called,
    /// The conversation window is open (or Eileen is speaking).
    pub(crate) in_window: bool,
    /// It is a full match of a built-in command.
    pub(crate) command: bool,
    /// What it goes on with.
    pub(crate) after: Option<GoesOn>,
}

/// Rules 1, 3 and 4, first match wins. `follow_up` is asked only inside the window, for an
/// unnamed utterance that is not a command.
pub(crate) fn decide(facts: Facts, follow_up: impl FnOnce() -> bool) -> Decision {
    if facts.called == Called::ByName {
        Decision::Named
    } else if facts.after == Some(GoesOn::Call) {
        Decision::Called
    } else if facts.in_window && facts.command {
        Decision::Window
    } else if facts.in_window && follow_up() {
        Decision::Unsure
    } else if facts.command {
        Decision::Command
    } else if facts.after == Some(GoesOn::Request) {
        Decision::GoesOn
    } else if facts.called == Called::Near {
        Decision::Near
    } else {
        Decision::Greyed
    }
}

/// What speech that starts soon after a turn for Eileen goes on with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GoesOn {
    /// The name said alone ([`Stripped::only_calls`]).
    Call,
    /// A request, which the brain has.
    Request,
}

/// Whether the user may still be talking to Eileen after a pause: what they said to her last, how
/// long speech may take to go on with it, and the turn that did.
///
/// The time is measured twice, when the events arrive and by the audio frames they were heard in.
/// The first alone would take words said long after a request that both come from a replay of the
/// ring at once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Floor {
    last: Option<Said>,
    turn: Option<(TurnId, Option<GoesOn>)>,
    /// The last frame of the turn that ended last.
    ended: u64,
    /// How many turns in a row went on with the last request.
    count: u8,
    /// Whether Eileen has spoken since it was said.
    answered: bool,
}

/// Something said to Eileen that speech may go on with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Said {
    what: GoesOn,
    until: MonoTime,
    /// The first frame that is too late.
    frame: u64,
}

impl Floor {
    /// A turn ended with audio frame `frame`.
    pub(crate) const fn ended(&mut self, frame: u64) {
        self.ended = frame;
    }

    /// The user called Eileen at `now`: what they say within `follow_up_s` is for her.
    pub(crate) const fn called(&mut self, now: MonoTime, follow_up_s: u16) {
        self.last = Some(self.said(GoesOn::Call, now, follow_up_s));
    }

    /// The brain got a request at `now`, or, when it `goes_on`, more of the last one.
    pub(crate) const fn asked(&mut self, now: MonoTime, goes_on: bool) {
        self.count = if goes_on { self.count.saturating_add(1) } else { 0 };
        if self.count < GOES_ON_MAX {
            self.last = Some(self.said(GoesOn::Request, now, GOES_ON_S));
        }
    }

    const fn said(&self, what: GoesOn, now: MonoTime, seconds: u16) -> Said {
        let frames = seconds as u64 * 1_000 / FRAME_MS;
        Said { what, until: after(now, seconds), frame: self.ended.saturating_add(frames) }
    }

    /// She begins to speak. An answer may cut in on a request that the user is still in the middle
    /// of, so what starts soon enough after the request still goes on with it. A call is over, since
    /// she speaks of something else, and so is a request when she does not answer.
    pub(crate) fn speaks(&mut self, answers: bool) {
        self.last = self.last.filter(|said| answers && said.what == GoesOn::Request);
        self.answered = true;
    }

    /// Whether Eileen has spoken since the last request, so that speech may be her own voice, back
    /// through the microphone.
    pub(crate) const fn answered(&self) -> bool {
        self.answered
    }

    /// What went on with a request was not for Eileen, so what follows it goes on with nothing. If
    /// the user called her since, that stays.
    pub(crate) fn ignored(&mut self) {
        self.last = self.last.filter(|said| said.what == GoesOn::Call);
    }

    /// Something else was said to Eileen, or she was muted: nothing that starts from here on goes
    /// on with what came before.
    pub(crate) const fn over(&mut self) {
        self.last = None;
        self.answered = false;
    }

    /// The user starts to speak as `turn` at `now`, in `frame`. A turn that has started already
    /// stays what it was, since each pause in it is followed by another start. A sound that turns
    /// out to have no words uses nothing up.
    pub(crate) fn started(&mut self, turn: TurnId, now: MonoTime, frame: u64) {
        if self.turn.is_some_and(|(started, _)| started == turn) {
            return;
        }
        let goes_on = self.last.filter(|said| now < said.until && frame < said.frame);
        self.turn = Some((turn, goes_on.map(|said| said.what)));
    }

    /// What `turn` goes on with.
    pub(crate) fn before(&self, turn: TurnId) -> Option<GoesOn> {
        self.turn.filter(|(started, _)| *started == turn).and_then(|(_, what)| what)
    }

    /// Until when a user who called Eileen by name may still say what for, if that is after `now`.
    pub(crate) fn open_call(&self, now: MonoTime) -> Option<MonoTime> {
        self.last
            .filter(|said| said.what == GoesOn::Call && now < said.until)
            .map(|said| said.until)
    }
}

/// `seconds` after `now`.
const fn after(now: MonoTime, seconds: u16) -> MonoTime {
    MonoTime(now.0.saturating_add((seconds as u64).saturating_mul(NS_PER_S)))
}

/// The conversation window: open 8 s (`conversation.follow_up_s`) after Eileen spoke, and
/// `conversation.window_s` after it while the user is engaged (they addressed her within that
/// long).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Window {
    until: Option<MonoTime>,
    last_addressed: Option<MonoTime>,
}

impl Window {
    /// A window resumed from a snapshot.
    pub(crate) const fn resumed(until: Option<MonoTime>) -> Self {
        Self { until, last_addressed: None }
    }

    /// When it closes (or closed), for the snapshot.
    pub(crate) const fn closes_at(&self) -> Option<MonoTime> {
        self.until
    }

    /// Whether it is open at `now`.
    pub(crate) fn is_open(&self, now: MonoTime) -> bool {
        self.until.is_some_and(|until| now < until)
    }

    /// The user addressed Eileen at `now`.
    pub(crate) const fn addressed(&mut self, now: MonoTime) {
        self.last_addressed = Some(now);
    }

    /// Eileen finished speaking at `now`: the window opens, or stays open, until the instant
    /// returned.
    pub(crate) fn spoke(&mut self, now: MonoTime, follow_up_s: u16, window_s: u16) -> MonoTime {
        let full_ns = u64::from(window_s).saturating_mul(NS_PER_S);
        let engaged = self.last_addressed.is_some_and(|at| now.0.saturating_sub(at.0) <= full_ns);
        let seconds = if engaged { window_s.max(follow_up_s) } else { follow_up_s };
        let until = after(now, seconds);
        let until = self.until.filter(|old| *old > until && now < *old).unwrap_or(until);
        self.until = Some(until);
        until
    }

    /// Closes it if it has run out by `now`; true when it closed.
    pub(crate) fn expire(&mut self, now: MonoTime) -> bool {
        if self.until.is_some_and(|until| until <= now) {
            self.until = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests;
