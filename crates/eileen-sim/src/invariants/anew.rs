//! An answer that a call broke off and that the model gives anew, for invariant 19
//! ([`super::questions`]). A turn goes on in another message after each tool call, and only the
//! message that broke off comes again (BUILD.md section 2.3): what came before it stands. Nothing is
//! left of what broke off, and she says that she starts again if the user heard any of that, and
//! only then.

use eileen_contracts::ids::SpeakId;

use super::says_something;

/// What she says before a message that came anew.
const START_AGAIN: &str = "Let me start again.";

/// What stands between the parts for her voice and for the screen starts with this.
const MARK: &str = "---";

/// What came of an answer's messages.
#[derive(Debug, Default)]
pub(super) struct Messages {
    /// Where in the answer's text the one begins that comes after the last tool call.
    begins: usize,
    /// That one broke off, and what came of it counts for nothing once more comes.
    broken: bool,
    /// What broke off without its having gone to her voice.
    unsaid: Vec<String>,
    /// Whether any of what broke off had gone to her voice.
    was_said: bool,
    /// She has to say that she starts again before anything else in this utterance.
    owes: Option<SpeakId>,
    /// The utterance that the answer goes to, until something stops it.
    speak: Option<SpeakId>,
}

impl Messages {
    /// Whether the last message broke off, and nothing came in its place yet.
    pub(super) const fn is_broken(&self) -> bool {
        self.broken
    }

    /// The message that comes now broke off.
    pub(super) const fn breaks_off(&mut self) {
        self.broken = true;
    }

    /// More of the answer comes, after `text`, of which she had `said` some. What broke off leaves
    /// the text; whether any did.
    pub(super) fn goes_on(&mut self, text: &mut String, said: &str) -> bool {
        if !std::mem::take(&mut self.broken) {
            return false;
        }
        let first = text.split_off(self.begins.min(text.len()));
        for piece in first.split_inclusive(['.', '\n']).map(str::trim) {
            if !says_something(piece) || piece.starts_with(MARK) {
            } else if said.contains(piece) {
                self.was_said = true;
                self.owes = self.speak;
            } else {
                self.unsaid.push(piece.to_owned());
            }
        }
        true
    }

    /// The model called a tool, so what comes after `text` is another message.
    pub(super) const fn calls_a_tool(&mut self, text: &String) {
        self.begins = text.len();
    }

    /// Whether anything broke off for good.
    pub(super) const fn any_lost(&self) -> bool {
        self.was_said || !self.unsaid.is_empty()
    }

    /// Something of what broke off that `shown` has, though `text` came in its place.
    pub(super) fn left_in(&self, text: &str, shown: &str) -> Option<&str> {
        let unsaid = self.unsaid.iter().map(String::as_str);
        unsaid.filter(|piece| !text.contains(piece)).find(|piece| shown.contains(piece))
    }

    /// She says `clauses` of the answer in `speak`; what is wrong with how she begins, if anything.
    pub(super) fn says(&mut self, speak: SpeakId, clauses: &[String]) -> Option<&'static str> {
        self.speak = Some(speak);
        let again = clauses.iter().any(|clause| clause == START_AGAIN);
        let owes = self.owes.take() == Some(speak);
        if owes && clauses.first().is_none_or(|first| first != START_AGAIN) {
            Some("goes on in other words after some that she said, and she does not say so")
        } else if again && !self.was_said {
            Some("did not start again, and she says so")
        } else {
            None
        }
    }

    /// Her voice was stopped, so nobody knows what the user heard of the last words.
    pub(super) const fn stops(&mut self) {
        self.speak = None;
        self.owes = None;
    }
}
