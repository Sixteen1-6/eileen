//! The words of her question about paid credits, and of an answer to it.

use std::fmt;

use eileen_contracts::ids::{MonoTime, WallTime};

use super::{Credits, Limit};
use crate::Core;
use crate::addressee::words;
use crate::announce::capitalised;
use crate::clock::{LocalTime, spoken_end};
use crate::control::spoken_list;

/// The most jobs that she names in it.
const NAMED_MAX: usize = 2;

/// Words that say yes to going on, words that say no, and words that say neither. "Okay" is among
/// the last: it is as often said to have heard something.
const YES: &[&[&str]] = &[
    &["yes"],
    &["yeah"],
    &["yep"],
    &["yup"],
    &["sure"],
    &["of", "course"],
    &["go", "on"],
    &["go", "ahead"],
    &["keep", "going"],
    &["continue"],
    &["do", "it"],
    &["please", "do"],
];
const NO: &[&[&str]] =
    &[&["no"], &["nope"], &["nah"], &["don't"], &["do", "not"], &["not", "now"], &["not", "yet"]];
const NEITHER: &[&[&str]] = &[
    &["okay"],
    &["ok"],
    &["alright"],
    &["all", "right"],
    &["right"],
    &["fine"],
    &["that's", "fine"],
    &["good"],
    &["great"],
    &["got", "it"],
    &["i", "see"],
    &["please"],
    &["thanks"],
    &["thank", "you"],
    &["with", "them"],
    &["with", "it"],
    &["with", "credits"],
    &["with", "the", "credits"],
    &["with", "usage", "credits"],
    &["with", "the", "usage", "credits"],
    &["for", "now"],
];

/// What `said` answers to her question, when it is nothing but an answer. Whatever comes after a no
/// is what she is not to do ("no, don't go on"), and a yes that a no follows is neither.
pub(crate) fn yes_or_no(said: &str) -> Option<bool> {
    let mut answers = reactions(said)?.into_iter().flatten();
    let first = answers.next()?;
    (!first || answers.all(|yes| yes)).then_some(first)
}

/// Whether `said` is nothing but such words, so that there is nothing in it to ask the brain.
pub(crate) fn only_reacts(said: &str) -> bool {
    reactions(said).is_some_and(|said| !said.is_empty())
}

/// What each phrase of `said` answers, when there is nothing else in it.
fn reactions(said: &str) -> Option<Vec<Option<bool>>> {
    let said = words(&said.replace('\u{2019}', "'"));
    let mut rest = said.as_slice();
    let mut answers = Vec::new();
    while !rest.is_empty() {
        let begins = |phrases: &[&[&str]]| {
            let fits = phrases.iter().filter(|phrase| {
                rest.get(..phrase.len()).is_some_and(|start| start.iter().eq(phrase.iter()))
            });
            fits.map(|phrase| phrase.len()).max()
        };
        let (length, means) = match (begins(NO), begins(YES), begins(NEITHER)) {
            (Some(length), ..) => (length, Some(false)),
            (None, Some(length), _) => (length, Some(true)),
            (None, None, Some(length)) => (length, None),
            (None, None, None) => return None,
        };
        answers.push(means);
        rest = rest.get(length..).unwrap_or_default();
    }
    Some(answers)
}

/// Whose work waits for the answer to her question.
pub(super) struct Waits {
    /// The brain's, and with it every question of the user's.
    pub(super) brain: bool,
    /// The names of the jobs that go on with a yes.
    pub(super) jobs: Vec<String>,
}

impl Waits {
    /// The jobs as the subject of a sentence, and whether they are several.
    fn jobs(&self) -> Option<(String, bool)> {
        match self.jobs.as_slice() {
            [] => None,
            [one] => Some((one.clone(), false)),
            some if some.len() <= NAMED_MAX => Some((spoken_list(some), true)),
            many => Some((format!("{} of your jobs", many.len()), true)),
        }
    }
}

/// Until when calls wait, or cost extra after a yes.
pub(super) enum End {
    /// The last of the resets, each of which was told.
    At(String),
    /// Nobody has told the reset of the one limit, or of one of `several`.
    Unknown { several: bool },
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::At(end) => end,
            Self::Unknown { several: false } => "it resets",
            Self::Unknown { several: true } => "they reset",
        })
    }
}

impl Credits {
    /// Until when calls to `model` wait, as said at `now`. A yes holds for all of their limits, so
    /// one whose reset nobody has told can be the last of them.
    pub(super) fn end(&self, model: &str, now: WallTime, local: &LocalTime) -> End {
        let held = || self.limits.iter().filter(|limit| !limit.allowed && limit.counts(model));
        let told: Option<Vec<WallTime>> = held().map(|limit| limit.resets_at).collect();
        match told.and_then(|resets| resets.into_iter().max()) {
            Some(last) => End::At(spoken_end(last, now, local)),
            None => End::Unknown { several: held().count() > 1 },
        }
    }
}

impl Limit {
    /// Her question about it, and about those that end before it, until `end`. `that_answer` is the
    /// one that told her of it, and the last thing that the user got from her.
    pub(super) fn question(&self, waits: &Waits, that_answer: bool, end: &End) -> String {
        let (until, then) = match end {
            End::At(at) => (format!(" until {at}"), "then".to_owned()),
            End::Unknown { .. } => (String::new(), end.to_string()),
        };
        let jobs = waits.jobs();
        if !waits.brain
            && let Some((jobs, several)) = &jobs
        {
            let (uses, wait) = if *several { ("use", "they wait") } else { ("uses", "it waits") };
            return format!(
                "Your Claude plan's limit for the model that {jobs} {uses} is used up{until}, so \
                 {wait}. Shall I go on with usage credits?"
            );
        }
        let is = match (end, &self.model) {
            (End::Unknown { several: true }, _) => "limits are",
            (_, Some(_)) => "limit for the model I use is",
            (_, None) => "limit is",
        };
        let cost = if that_answer {
            "that answer cost usage credits".to_owned()
        } else {
            format!("answers cost usage credits until {then}")
        };
        let ask = match jobs {
            None => "Shall I go on with them?".to_owned(),
            Some((jobs, several)) => {
                let wait = if several { "wait" } else { "waits" };
                format!("{} {wait}. Shall I go on with credits?", capitalised(&jobs))
            }
        };
        format!("Your Claude plan's {is} used up{until}, and {cost}. {ask}")
    }
}

impl Core {
    /// What the user can do about the open question just now, when no click of theirs counts. "Go
    /// on" has her ask it again, but while she listens for the answer it is a yes.
    pub(crate) fn what_answers(&self, now: MonoTime) -> &'static str {
        if self.turns.mic_in_use_elsewhere() {
            "No spoken answer counts either while another app uses the microphone."
        } else if self.beside.playing() {
            "No spoken answer counts either while something else plays, so pause it first."
        } else if self.credits.listens(now) {
            "Say yes or no."
        } else if self.asks_aloud() || (!self.no_speaker && self.announcements.is_to_ask()) {
            "Say yes or no once I have asked."
        } else if self.credits.open.as_ref().is_some_and(|open| open.model == self.brain_model()) {
            // Nothing goes to the brain meanwhile, so she takes it for an answer, and asks again.
            "Say yes or no with my name."
        } else {
            "Say \"go on\" with my name, and I'll ask again."
        }
    }
}
