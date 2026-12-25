//! The system's own check of the person at this computer: a yes that no message, page or agent's
//! text can bring (BUILD.md section 2.5, decision D108). What a program that runs as the user could
//! still do is in BUILD.md section 7.

use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::desktop::sanitize;

use crate::{Deadline, PlatformError};

/// The longest that a question stays open: the desktop server sends no input meanwhile.
pub const LONGEST_CHECK: Deadline = Deadline::after(Duration::from_secs(120));

/// What a yes allows, as the end of a sentence: `let Claude on studio-pc run cargo test in
/// fix-login`. The Mac's window puts `"Eileen" is trying to` before it.
///
/// The system's own window shows it, so it is one line that a person can read whole. That window
/// has little room, and polkit's shows none of it, so whoever asks shows the whole request in
/// Eileen's own window or terminal at the same time. A request that does not fit is not cut: the
/// words then say that Eileen's window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckWords(String);

impl CheckWords {
    /// The most characters it may have.
    pub const MAX_CHARS: usize = 200;

    /// The words, or [`PlatformError::Invalid`] for a text with no letter and no digit (for an
    /// empty one macOS ends the program), one of more than [`Self::MAX_CHARS`] characters, and one
    /// with a line break, a tab or a character that [`sanitize`] takes out because it hides or
    /// reorders others. Such a text is refused, not mended: what the person allows is what they
    /// read.
    pub fn new(words: &str) -> Result<Self, PlatformError> {
        let fault = if !words.chars().any(char::is_alphanumeric) {
            "it says nothing"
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

/// Whose yes a question takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckBy {
    /// The person's, in any way that the system knows them, their password included.
    Person,
    /// The finger alone, or the face: for a question that no password may answer, because an agent
    /// may have been given it. Where the computer has no sensor, or no finger is enrolled, it is
    /// asked as [`Self::Person`], and so it is where the system leaves no choice, as polkit does.
    ///
    /// Whatever else keeps the finger away, it is refused instead, with what the person can do: the
    /// sensor is locked after too many tries, its keyboard is disconnected, or the lid is closed
    /// over it. Otherwise failing on purpose, or switching Bluetooth off, would make the password
    /// the way in.
    Finger,
}

/// What became of a question. Only [`Self::Allowed`] is a yes, and only [`Self::Denied`] a no.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckAnswer {
    /// The person passed the check: a finger, a face, a watch, a PIN or the account's password. The
    /// system does not say which.
    Allowed,
    /// The person said no.
    Denied,
    /// Somebody tried, and the system did not take them for the person.
    NotRecognized,
    /// It was taken back, or its window closed without an answer, as it does when the screen locks.
    /// Also where the system does not say whether the person said no or closed the window.
    Closed,
    /// It was not shown and is not used up, so it can be asked again: another question is open, or
    /// something else uses the sensor.
    Busy,
}

/// Asks the person at this computer for a yes through the system's own check of who they are:
/// Touch ID or the Mac's password (`eileen-shell-mac`), Windows Hello (`eileen-shell-win`),
/// polkit (`eileen-shell-linux`).
///
/// One question is open at a time on a computer. An implementation keeps that within its program,
/// and whoever asks holds the lock file of BUILD.md section 2.15 meanwhile, by which the desktop
/// server knows to send no input. They ask when the person has opened the request, never by
/// themselves.
pub trait PersonCheck: Send + Sync {
    /// Whether the person could be asked now; it shows nothing. [`PlatformError::Unavailable`]
    /// where the system has no such check, and [`PlatformError::Refused`] where it will not ask
    /// now, with the reason: no password is set, an administrator turned it off, nobody is signed
    /// in at the screen. A question that is open, another program's too, is no such reason: the
    /// person can be asked after it.
    fn can_ask(&self) -> Result<(), PlatformError>;
    /// A question in these words that takes this yes, not shown yet.
    fn question(&self, words: CheckWords, by: CheckBy) -> Arc<dyn CheckQuestion>;
}

/// One question to the person, shown once.
pub trait CheckQuestion: Send + Sync {
    /// Shows the question and waits for its answer. At the deadline, or after [`LONGEST_CHECK`]
    /// where that comes first, the window closes and it answers
    /// [`PlatformError::DeadlineExceeded`]. Where the person cannot be asked it answers as
    /// [`PersonCheck::can_ask`], and it also refuses where [`CheckBy::Finger`] says so. Once it was
    /// shown, a second call answers [`CheckAnswer::Closed`].
    ///
    /// Only a check passed for this question while it was open is a yes. An earlier one never
    /// counts, neither another question's nor the finger that has just unlocked the screen, and
    /// nor does a later one: where the system's window cannot be closed, the question is open
    /// until that window has gone, and what is passed there after its time is dropped.
    fn ask(&self, deadline: Deadline) -> Result<CheckAnswer, PlatformError>;
    /// Takes the question back, from any thread: its window closes and [`Self::ask`] answers
    /// [`CheckAnswer::Closed`], also when it is called only afterwards.
    fn take_back(&self);
}

#[cfg(any(test, feature = "fake"))]
pub use fake::{FakePerson, FakePersonCheck};

#[cfg(any(test, feature = "fake"))]
mod fake {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex, PoisonError};

    use super::{CheckAnswer, CheckBy, CheckQuestion, CheckWords, LONGEST_CHECK, PersonCheck};
    use crate::fake_util::{Sinks, lock};
    use crate::{Deadline, PlatformError, Subscription};

    /// What the person of a [`FakePersonCheck`] does with each question.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub enum FakePerson {
        /// Leaves it open until [`FakePersonCheck::answer`], or until it is taken back.
        #[default]
        Thinks,
        /// Answers as it is shown. With [`CheckAnswer::Busy`] it is not shown.
        Answers(CheckAnswer),
        /// Is not there, so it passes its deadline, without any waiting.
        Away,
    }

    /// The check of a person whose answers a test gives.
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
        person: FakePerson,
        open: bool,
        /// The answer to the open question, once there is one.
        answer: Option<CheckAnswer>,
        asked: Vec<(CheckWords, CheckBy, Deadline)>,
    }

    impl FakePersonCheck {
        /// Answers the open question, and says whether there was one. An answer is never kept for a
        /// question that opens later, since no implementation may do that.
        #[must_use]
        pub fn answer(&self, answer: CheckAnswer) -> bool {
            let mut state = lock(&self.desk.state);
            let answers = state.open && state.answer.is_none();
            if answers {
                state.answer = Some(answer);
            }
            drop(state);
            self.desk.changed.notify_all();
            answers
        }

        /// From now on the person does this with each question, the open one included.
        pub fn set_person(&self, person: FakePerson) {
            let mut state = lock(&self.desk.state);
            state.person = person;
            if state.open {
                state.takes_it_up();
            }
            drop(state);
            self.desk.changed.notify_all();
        }

        /// From now on the system refuses to ask, for this reason, or asks again with `None`.
        pub fn set_cannot_ask(&self, why: Option<PlatformError>) {
            lock(&self.desk.state).cannot = why;
        }

        /// Calls `sink` with the words of each question as it is shown.
        #[must_use]
        pub fn watch(&self, sink: Box<dyn Fn(CheckWords) + Send + Sync>) -> Subscription {
            self.desk.shown.add(sink)
        }

        /// Every question shown so far, in order, each with whose yes it took and how long it could
        /// stay open.
        #[must_use]
        pub fn asked(&self) -> Vec<(CheckWords, CheckBy, Deadline)> {
            lock(&self.desk.state).asked.clone()
        }

        /// Whether a question is open.
        #[must_use]
        pub fn is_open(&self) -> bool {
            lock(&self.desk.state).open
        }
    }

    impl State {
        /// The person sees the open question.
        const fn takes_it_up(&mut self) {
            if let (FakePerson::Answers(answer), None) = (self.person, self.answer) {
                self.answer = Some(answer);
            }
        }

        /// Whether the open question still has to wait.
        fn waits(&self) -> bool {
            self.answer.is_none() && self.person != FakePerson::Away
        }
    }

    impl PersonCheck for FakePersonCheck {
        fn can_ask(&self) -> Result<(), PlatformError> {
            lock(&self.desk.state).cannot.clone().map_or(Ok(()), Err)
        }

        fn question(&self, words: CheckWords, by: CheckBy) -> Arc<dyn CheckQuestion> {
            let desk = Arc::clone(&self.desk);
            Arc::new(Question { words, by, desk, over: AtomicBool::new(false) })
        }
    }

    #[derive(Debug)]
    struct Question {
        words: CheckWords,
        by: CheckBy,
        desk: Arc<Desk>,
        /// Answered or taken back. Written under the desk's lock, so that no change is missed.
        over: AtomicBool,
    }

    impl CheckQuestion for Question {
        fn ask(&self, deadline: Deadline) -> Result<CheckAnswer, PlatformError> {
            let mut state = lock(&self.desk.state);
            if self.over.load(Ordering::SeqCst) {
                return Ok(CheckAnswer::Closed);
            }
            if let Some(why) = &state.cannot {
                return Err(why.clone());
            }
            if state.open || state.person == FakePerson::Answers(CheckAnswer::Busy) {
                return Ok(CheckAnswer::Busy);
            }
            state.open = true;
            state.takes_it_up();
            state.asked.push((self.words.clone(), self.by, deadline.min(LONGEST_CHECK)));
            drop(state);
            self.desk.shown.emit(&self.words);

            let waits = |state: &mut State| !self.over.load(Ordering::SeqCst) && state.waits();
            let mut state = self
                .desk
                .changed
                .wait_while(lock(&self.desk.state), waits)
                .unwrap_or_else(PoisonError::into_inner);
            state.open = false;
            let answer = state.answer.take();
            let taken_back = self.over.swap(true, Ordering::SeqCst);
            drop(state);
            if taken_back {
                return Ok(CheckAnswer::Closed);
            }
            answer.ok_or(PlatformError::DeadlineExceeded { call: "ask" })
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
    use std::sync::mpsc::sync_channel;
    use std::thread::JoinHandle;
    use std::time::Duration;

    use eileen_stdx::thread::spawn_named;

    use super::{
        CheckAnswer, CheckBy, CheckQuestion, CheckWords, FakePerson, FakePersonCheck,
        LONGEST_CHECK, PersonCheck,
    };
    use crate::{Deadline, PlatformError};

    const MINUTE: Deadline = Deadline::after(Duration::from_secs(60));

    type Asking = JoinHandle<Result<CheckAnswer, PlatformError>>;

    fn words(text: &str) -> CheckWords {
        CheckWords::new(text).unwrap()
    }

    /// A question that takes any yes of the person's.
    fn usual(person: &FakePersonCheck, text: &str) -> Arc<dyn CheckQuestion> {
        person.question(words(text), CheckBy::Person)
    }

    /// Asks on a thread of its own, once the question is shown.
    fn shown(person: &FakePersonCheck, question: &Arc<dyn CheckQuestion>) -> Asking {
        let (shows, seen) = sync_channel(1);
        let watching = person.watch(Box::new(move |_| shows.send(()).unwrap()));
        let asking = Arc::clone(question);
        let thread = spawn_named("asks", move || asking.ask(MINUTE)).unwrap();
        seen.recv().unwrap();
        drop(watching);
        thread
    }

    #[test]
    fn words_that_nobody_could_read_whole_are_refused() {
        let longest = "é".repeat(CheckWords::MAX_CHARS);
        for text in ["let Claude run `cargo test`", "open 👩\u{200d}💻.txt", longest.as_str()] {
            assert_eq!(words(text).as_str(), text, "shown as it is");
        }
        let too_long = format!("{longest}é");
        let hidden = ["run\nrm", "run\trm", "run\rrm", "run \u{202e}mr", "run\u{2063} rm", "a\0"];
        let empty = ["", "  \u{a0}", "\u{200b}", "...", too_long.as_str()];
        for text in empty.into_iter().chain(hidden) {
            let refused = CheckWords::new(text);
            assert!(matches!(refused, Err(PlatformError::Invalid { .. })), "{text:?}: {refused:?}");
        }
    }

    #[test]
    fn an_answer_goes_to_the_question_that_is_open_and_to_no_later_one() {
        let person = FakePersonCheck::default();
        assert!(!person.answer(CheckAnswer::Allowed), "nobody was asked");
        let first = usual(&person, "run git push");
        let asking = shown(&person, &first);
        assert!(person.answer(CheckAnswer::NotRecognized), "the first question's answer");
        // The question may have closed by now, and either way it has its answer.
        assert!(!person.answer(CheckAnswer::Allowed), "it has one already");
        assert_eq!(asking.join().unwrap(), Ok(CheckAnswer::NotRecognized), "the first answer");
        assert_eq!(first.ask(MINUTE), Ok(CheckAnswer::Closed), "a question is shown once");

        person.set_person(FakePerson::Away);
        let second = usual(&person, "delete the branch").ask(MINUTE);
        assert_eq!(second, Err(PlatformError::DeadlineExceeded { call: "ask" }), "no yes was kept");
        let by = CheckBy::Person;
        let asked = [(words("run git push"), by, MINUTE), (words("delete the branch"), by, MINUTE)];
        assert_eq!(person.asked(), asked, "each was shown once");
    }

    #[test]
    fn an_open_question_is_answered_or_taken_back_from_another_thread() {
        let person = FakePersonCheck::default();
        for (answered, expected) in [(true, CheckAnswer::Denied), (false, CheckAnswer::Closed)] {
            let question = usual(&person, "run git push");
            let asking = shown(&person, &question);
            assert!(person.is_open(), "it stays open");
            let taken = if answered {
                person.answer(CheckAnswer::Denied)
            } else {
                question.take_back();
                // It may be open for a moment longer. This answer counts for nothing either way.
                person.answer(CheckAnswer::Allowed)
            };
            assert!(taken || !answered, "it was open");
            assert_eq!(asking.join().unwrap(), Ok(expected), "how it ended");
            assert!(!person.is_open(), "it is closed");
        }
    }

    #[test]
    fn a_question_says_whose_yes_it_takes() {
        let person = FakePersonCheck::default();
        person.set_person(FakePerson::Answers(CheckAnswer::Allowed));
        for by in [CheckBy::Finger, CheckBy::Person] {
            let question = person.question(words("allow everything for an hour"), by);
            assert_eq!(question.ask(MINUTE), Ok(CheckAnswer::Allowed), "{by:?}");
        }
        let asked: Vec<CheckBy> = person.asked().into_iter().map(|(_, by, _)| by).collect();
        assert_eq!(asked, [CheckBy::Finger, CheckBy::Person], "as each was asked");
    }

    #[test]
    fn a_question_that_finds_another_one_open_is_not_used_up() {
        let person = FakePersonCheck::default();
        let (first, second) = (usual(&person, "one"), usual(&person, "two"));
        let asking = shown(&person, &first);
        assert_eq!(second.ask(MINUTE), Ok(CheckAnswer::Busy), "one at a time");
        assert_eq!(person.asked().len(), 1, "it was not shown");
        assert!(person.answer(CheckAnswer::Denied), "the first is still open");
        assert_eq!(asking.join().unwrap(), Ok(CheckAnswer::Denied), "it goes on as it was");

        person.set_person(FakePerson::Answers(CheckAnswer::Busy));
        assert_eq!(second.ask(MINUTE), Ok(CheckAnswer::Busy), "the sensor is in use");
        person.set_person(FakePerson::Answers(CheckAnswer::Allowed));
        assert_eq!(second.ask(MINUTE), Ok(CheckAnswer::Allowed), "its turn has come");
    }

    #[test]
    fn a_question_taken_back_before_it_is_asked_is_never_shown() {
        let person = FakePersonCheck::default();
        person.set_person(FakePerson::Answers(CheckAnswer::Allowed));
        let question = usual(&person, "run git push");
        question.take_back();
        assert_eq!(question.ask(MINUTE), Ok(CheckAnswer::Closed), "taken back");
        assert_eq!(person.asked(), [], "nothing was shown");
    }

    #[test]
    fn no_question_stays_open_longer_than_the_longest_check() {
        let person = FakePersonCheck::default();
        person.set_person(FakePerson::Away);
        for minutes in [1, 2, 30] {
            let deadline = Deadline::after(Duration::from_secs(minutes * 60));
            let late = usual(&person, "run git push").ask(deadline);
            assert_eq!(late, Err(PlatformError::DeadlineExceeded { call: "ask" }), "nobody there");
            assert!(!person.is_open(), "it does not stay open");
        }
        let open_for: Vec<Deadline> = person.asked().into_iter().map(|(_, _, time)| time).collect();
        assert_eq!(open_for, [MINUTE, LONGEST_CHECK, LONGEST_CHECK]);
    }

    #[test]
    fn a_computer_that_cannot_ask_says_why_and_shows_nothing() {
        let person = FakePersonCheck::default();
        assert_eq!(person.can_ask(), Ok(()), "it can");
        let why = PlatformError::Refused { what: "the check", reason: "no password is set" };
        person.set_cannot_ask(Some(why.clone()));
        assert_eq!(person.can_ask(), Err(why.clone()), "it cannot, and says why");
        assert_eq!(usual(&person, "run git push").ask(MINUTE), Err(why), "nor when asked");
        assert_eq!(person.asked(), [], "nothing was shown");
    }
}
