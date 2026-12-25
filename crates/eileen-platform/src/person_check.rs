//! A yes from the person at this computer that no program can give in their place (BUILD.md
//! section 2.5, decision D108).

use std::sync::Arc;

use eileen_contracts::desktop::sanitize;

use crate::{Deadline, PlatformError};

/// What a yes allows, as the end of the sentence "Eileen wants to ...": `let Claude on studio-pc
/// run cargo test in fix-login`.
///
/// The system's own window shows it, so it is one line that a person can read whole. That window
/// has little room, and polkit's shows none of it, so whoever asks shows the whole request in
/// Eileen's own window or terminal at the same time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckWords(String);

impl CheckWords {
    /// The most characters it may have.
    pub const MAX_CHARS: usize = 200;

    /// The words, or [`PlatformError::Invalid`] for an empty text (for which macOS ends the
    /// program), one of more than [`Self::MAX_CHARS`] characters, and one with a line break, a tab
    /// or a character that [`sanitize`] takes out because it hides or reorders others. Such a text
    /// is refused, not mended: what the person allows is what they read.
    pub fn new(words: &str) -> Result<Self, PlatformError> {
        let fault = if words.trim().is_empty() {
            "it is empty"
        } else if words.chars().nth(Self::MAX_CHARS).is_some() {
            "it is too long to be read whole"
        } else if words.contains(['\n', '\t']) || sanitize(words, Self::MAX_CHARS).get() != words {
            "it holds a line break, a tab or a character that hides others"
        } else {
            return Ok(Self(words.to_owned()));
        };
        Err(PlatformError::Invalid { what: "question to the person", detail: fault.to_owned() })
    }

    /// The words as they are shown.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// How a question ended. Only [`Self::Allowed`] is a yes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckAnswer {
    /// The person passed the check: a finger, a face, a watch or the account's password. The
    /// system does not say which.
    Allowed,
    /// The person said no.
    Denied,
    /// Somebody tried, and the system did not take them for the person.
    NotRecognized,
    /// It was taken back, or the system closed it, as it does when the screen locks.
    Closed,
}

/// Asks the person at this computer for a yes through the system's own check of who they are:
/// Touch ID or the Mac's password (`eileen-shell-mac`), Windows Hello (`eileen-shell-win`),
/// polkit (`eileen-shell-linux`).
pub trait PersonCheck: Send + Sync {
    /// Whether the person could be asked now; it shows nothing. [`PlatformError::Unavailable`]
    /// where the system has no such check, and [`PlatformError::Refused`] where it will not ask
    /// now, with the reason: no password is set, an administrator turned it off, nobody is signed
    /// in at the screen.
    fn can_ask(&self) -> Result<(), PlatformError>;
    /// A question in these words, not shown yet.
    fn question(&self, words: CheckWords) -> Arc<dyn CheckQuestion>;
}

/// One question to the person, asked once.
pub trait CheckQuestion: Send + Sync {
    /// Shows the question and waits for its answer. At the deadline the window closes and it
    /// answers [`PlatformError::DeadlineExceeded`]. Where the person cannot be asked it answers as
    /// [`PersonCheck::can_ask`], and while this program has another question open,
    /// [`PlatformError::Refused`]. Called a second time, it answers [`CheckAnswer::Closed`].
    ///
    /// Only a check passed for this question is a yes. An earlier one never counts, neither
    /// another question's nor the finger that has just unlocked the screen.
    fn ask(&self, deadline: Deadline) -> Result<CheckAnswer, PlatformError>;
    /// Takes the question back, from any thread: its window closes and [`Self::ask`] answers
    /// [`CheckAnswer::Closed`], also when it is called only afterwards.
    fn take_back(&self);
}

#[cfg(any(test, feature = "fake"))]
pub use fake::FakePersonCheck;

#[cfg(any(test, feature = "fake"))]
mod fake {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex, PoisonError};

    use super::{CheckAnswer, CheckQuestion, CheckWords, PersonCheck};
    use crate::fake_util::{Sinks, lock};
    use crate::{Deadline, PlatformError, Subscription};

    /// A person whose answers a test gives.
    ///
    /// A question stays open until the test answers it or takes it back. With
    /// [`Self::set_away`] nobody is there, and each question passes its deadline at once.
    #[derive(Debug, Default)]
    pub struct FakePersonCheck {
        desk: Arc<Desk>,
    }

    /// What the test and the questions share.
    #[derive(Debug)]
    struct Desk {
        state: Mutex<State>,
        changed: Condvar,
        shown: Sinks<CheckWords>,
    }

    impl Default for Desk {
        fn default() -> Self {
            Self { state: Mutex::default(), changed: Condvar::new(), shown: Sinks::new() }
        }
    }

    #[derive(Debug, Default)]
    struct State {
        cannot: Option<PlatformError>,
        away: bool,
        open: bool,
        answers: VecDeque<CheckAnswer>,
        asked: Vec<CheckWords>,
    }

    impl FakePersonCheck {
        /// Answers the question that is open, or the next one when none is.
        pub fn answer(&self, answer: CheckAnswer) {
            self.change(|state| state.answers.push_back(answer));
        }

        /// Sends the person away from the computer, or brings them back.
        pub fn set_away(&self, away: bool) {
            self.change(|state| state.away = away);
        }

        /// From now on the system refuses to ask, for this reason, or asks again with `None`.
        pub fn set_cannot_ask(&self, why: Option<PlatformError>) {
            self.change(|state| state.cannot = why);
        }

        /// Calls `sink` with the words of each question as it is shown.
        #[must_use]
        pub fn watch(&self, sink: Box<dyn Fn(CheckWords) + Send + Sync>) -> Subscription {
            self.desk.shown.add(sink)
        }

        /// The words of every question shown so far, in order.
        #[must_use]
        pub fn asked(&self) -> Vec<CheckWords> {
            lock(&self.desk.state).asked.clone()
        }

        /// Whether a question is open.
        #[must_use]
        pub fn is_open(&self) -> bool {
            lock(&self.desk.state).open
        }

        fn change(&self, change: impl FnOnce(&mut State)) {
            change(&mut lock(&self.desk.state));
            self.desk.changed.notify_all();
        }
    }

    impl PersonCheck for FakePersonCheck {
        fn can_ask(&self) -> Result<(), PlatformError> {
            lock(&self.desk.state).cannot.clone().map_or(Ok(()), Err)
        }

        fn question(&self, words: CheckWords) -> Arc<dyn CheckQuestion> {
            let desk = Arc::clone(&self.desk);
            Arc::new(Question { words, desk, over: AtomicBool::new(false) })
        }
    }

    #[derive(Debug)]
    struct Question {
        words: CheckWords,
        desk: Arc<Desk>,
        /// Answered or taken back. Written under the desk's lock, so that no change is missed.
        over: AtomicBool,
    }

    impl CheckQuestion for Question {
        fn ask(&self, _: Deadline) -> Result<CheckAnswer, PlatformError> {
            let mut state = lock(&self.desk.state);
            if self.over.load(Ordering::SeqCst) {
                return Ok(CheckAnswer::Closed);
            }
            if let Some(why) = &state.cannot {
                return Err(why.clone());
            }
            if state.open {
                let reason = "another question is open";
                return Err(PlatformError::Refused { what: "a second question", reason });
            }
            state.open = true;
            state.asked.push(self.words.clone());
            drop(state);
            self.desk.shown.emit(&self.words);

            let waits = |state: &mut State| {
                !self.over.load(Ordering::SeqCst) && state.answers.is_empty() && !state.away
            };
            let mut state = self
                .desk
                .changed
                .wait_while(lock(&self.desk.state), waits)
                .unwrap_or_else(PoisonError::into_inner);
            state.open = false;
            if self.over.swap(true, Ordering::SeqCst) {
                return Ok(CheckAnswer::Closed);
            }
            state.answers.pop_front().ok_or(PlatformError::DeadlineExceeded { call: "ask" })
        }

        fn take_back(&self) {
            let state = lock(&self.desk.state);
            self.over.store(true, Ordering::SeqCst);
            drop(state);
            self.desk.changed.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use eileen_stdx::thread::spawn_named;

    use super::{CheckAnswer, CheckWords, FakePersonCheck, PersonCheck};
    use crate::{Deadline, PlatformError};

    const MINUTE: Deadline = Deadline::after(Duration::from_secs(60));

    fn words(text: &str) -> CheckWords {
        CheckWords::new(text).unwrap()
    }

    #[test]
    fn words_that_nobody_could_read_whole_are_refused() {
        let longest = "é".repeat(CheckWords::MAX_CHARS);
        for text in ["let Claude run `cargo test`", "open 👩\u{200d}💻.txt", longest.as_str()] {
            assert_eq!(words(text).as_str(), text, "shown as it is");
        }
        let too_long = format!("{longest}é");
        let hidden = ["run\nrm", "run\trm", "run\rrm", "run \u{202e}mr", "run\u{2063} rm", "a\0"];
        for text in ["", "  \u{a0}", too_long.as_str()].into_iter().chain(hidden) {
            let refused = CheckWords::new(text);
            assert!(matches!(refused, Err(PlatformError::Invalid { .. })), "{text:?}: {refused:?}");
        }
    }

    #[test]
    fn each_answer_goes_to_one_question() {
        let person = FakePersonCheck::default();
        person.answer(CheckAnswer::Allowed);
        person.answer(CheckAnswer::NotRecognized);
        let first = person.question(words("run cargo test"));
        assert_eq!(first.ask(MINUTE), Ok(CheckAnswer::Allowed), "the first answer");
        assert_eq!(first.ask(MINUTE), Ok(CheckAnswer::Closed), "a question is asked once");
        let second = person.question(words("run git push"));
        assert_eq!(second.ask(MINUTE), Ok(CheckAnswer::NotRecognized), "the second answer");
        let shown = person.asked();
        let shown: Vec<&str> = shown.iter().map(CheckWords::as_str).collect();
        assert_eq!(shown, ["run cargo test", "run git push"], "each was shown once");
    }

    #[test]
    fn an_open_question_is_answered_or_taken_back_from_another_thread() {
        let person = Arc::new(FakePersonCheck::default());
        for (answered, expected) in [(true, CheckAnswer::Denied), (false, CheckAnswer::Closed)] {
            let question = person.question(words("run git push"));
            let (shown, seen) = std::sync::mpsc::sync_channel(1);
            let watching = person.watch(Box::new(move |words| shown.send(words).unwrap()));
            let asking = Arc::clone(&question);
            let thread = spawn_named("asks", move || asking.ask(MINUTE)).unwrap();
            assert_eq!(seen.recv().unwrap(), words("run git push"), "it is shown");
            assert!(person.is_open(), "and stays open");
            let other = person.question(words("run something else")).ask(MINUTE);
            assert!(
                matches!(other, Err(PlatformError::Refused { .. })),
                "one at a time: {other:?}"
            );
            if answered {
                person.answer(CheckAnswer::Denied);
            } else {
                question.take_back();
            }
            assert_eq!(thread.join().unwrap(), Ok(expected), "how it ended");
            assert!(!person.is_open(), "it is closed");
            drop(watching);
        }
        assert_eq!(person.asked().len(), 2, "the questions in between were not shown");
    }

    #[test]
    fn a_question_taken_back_before_it_is_asked_is_never_shown() {
        let person = FakePersonCheck::default();
        let question = person.question(words("run git push"));
        question.take_back();
        person.answer(CheckAnswer::Allowed);
        assert_eq!(question.ask(MINUTE), Ok(CheckAnswer::Closed), "taken back");
        assert_eq!(person.asked(), [], "nothing was shown");
        let next = person.question(words("run cargo test")).ask(MINUTE);
        assert_eq!(next, Ok(CheckAnswer::Allowed), "the answer waits for the next one");
    }

    #[test]
    fn a_question_that_nobody_answers_passes_its_deadline() {
        let person = FakePersonCheck::default();
        person.set_away(true);
        let late = person.question(words("run git push")).ask(MINUTE);
        assert_eq!(late, Err(PlatformError::DeadlineExceeded { call: "ask" }), "nobody there");
        assert!(!person.is_open(), "it does not stay open");
    }

    #[test]
    fn a_computer_that_cannot_ask_says_why_and_shows_nothing() {
        let person = FakePersonCheck::default();
        assert_eq!(person.can_ask(), Ok(()), "it can");
        let why = PlatformError::Refused { what: "the check", reason: "no password is set" };
        person.set_cannot_ask(Some(why.clone()));
        assert_eq!(person.can_ask(), Err(why.clone()), "it cannot, and says why");
        assert_eq!(person.question(words("run git push")).ask(MINUTE), Err(why), "nor when asked");
        assert_eq!(person.asked(), [], "nothing was shown");
    }
}
