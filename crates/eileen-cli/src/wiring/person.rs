//! The system's own check of the person at this computer, for whatever here needs a yes that no
//! message, page or agent can bring (BUILD.md section 2.5, "The system's check of the person").
//!
//! - **One is open at a time on a computer**, whichever of Eileen's programs asks. So a
//!   [`Question`] holds `person-check.lock` from before its window opens until that has gone, and
//!   by the same file the desktop server knows to send no input meanwhile. The file is
//!   machine-wide, so it lies where the build guard's locks do, whatever the data folder is
//!   (section 2.15).
//! - **[`person`] is the one place that knows the platform's check**: the Mac's, and none elsewhere
//!   yet.

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError, create_dir_all};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eileen_buildguard::samples::machine_root;
use eileen_platform::{
    CheckAnswer, CheckBy, CheckQuestion, CheckWords, LONGEST_CHECK, PersonCheck, PlatformError,
};
use eileen_rt::task::spawn_blocking;
use tokio::time::timeout;

/// Whoever asks the person holds it.
const LOCK: &str = "person-check.lock";
/// How long the system may take to say whether it has a check.
const SAYS: Duration = Duration::from_secs(5);

/// The person at this computer, as the system knows them.
#[derive(Clone)]
pub struct Person {
    check: Arc<dyn PersonCheck>,
    lock: PathBuf,
}

/// Why the person was not asked, or gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unasked {
    /// Another program of Eileen's asks them right now.
    Taken,
    /// The lock file could not be opened or locked.
    Lock(io::ErrorKind),
    /// The system did not ask, or nobody answered in time.
    System(PlatformError),
    /// The check ended in a fault of this program, which the log has.
    Broke,
}

/// This computer's person, where the system has a check of them that Eileen knows.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[must_use]
pub fn person() -> Option<Person> {
    Person::of_this_computer(Arc::new(eileen_shell_mac::MacPersonCheck::system()))
}

/// This computer's person, where the system has a check of them that Eileen knows.
// FIXME(BUILD.md 6.4): Windows Hello and polkit come in with their platform's crate.
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
#[must_use]
pub const fn person() -> Option<Person> {
    None
}

impl Person {
    /// The one whom `check` asks, with the lock file of this computer. `None` when nothing says
    /// where that lies.
    #[must_use]
    pub fn of_this_computer(check: Arc<dyn PersonCheck>) -> Option<Self> {
        Some(Self::new(check, machine_root().ok()?.join(LOCK)))
    }

    /// The one whom `check` asks while the file `lock` is held.
    #[must_use]
    pub fn new(check: Arc<dyn PersonCheck>, lock: PathBuf) -> Self {
        Self { check, lock }
    }

    /// Whether the system could ask the person now, as [`PersonCheck::can_ask`] says.
    ///
    /// # Errors
    ///
    /// Why it could not. Only [`PlatformError::Unavailable`] means that it has no such check.
    pub async fn can_ask(&self) -> Result<(), PlatformError> {
        let check = Arc::clone(&self.check);
        let says = timeout(SAYS, spawn_blocking("person.can_ask", move || check.can_ask())).await;
        // A fault of this program is in its log.
        let nothing = || Err(PlatformError::DeadlineExceeded { call: "the check of the person" });
        says.ok().and_then(Result::ok).unwrap_or_else(nothing)
    }

    /// A question in these words that takes this yes, not shown yet.
    #[must_use]
    pub fn question(&self, words: CheckWords, by: CheckBy) -> Question {
        Question { question: self.check.question(words, by), lock: self.lock.clone() }
    }
}

impl fmt::Debug for Person {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Person").finish_non_exhaustive()
    }
}

/// One question to the person, shown once.
pub struct Question {
    question: Arc<dyn CheckQuestion>,
    lock: PathBuf,
}

impl Question {
    /// Asks, and waits for the answer and until the window has gone, two minutes at most. It blocks
    /// its thread meanwhile.
    ///
    /// # Errors
    ///
    /// Why there is no answer. Only [`CheckAnswer::Allowed`] is a yes.
    pub fn ask(&self) -> Result<CheckAnswer, Unasked> {
        let held = hold(&self.lock)?;
        let answer = self.question.ask(LONGEST_CHECK);
        // Windows lets go of the lock of a closed file only when it gets to it.
        drop(held.unlock());
        answer.map_err(Unasked::System)
    }

    /// Takes the question back, also before it is asked. Its window closes, and [`Self::ask`]
    /// answers [`CheckAnswer::Closed`].
    pub fn take_back(&self) {
        self.question.take_back();
    }
}

impl fmt::Debug for Question {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Question").finish_non_exhaustive()
    }
}

/// Holds the file `lock`, which it makes where there is none, for this user alone.
fn hold(lock: &Path) -> Result<File, Unasked> {
    let opens = || {
        create_dir_all(lock.parent().unwrap_or(lock))?;
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(lock)
    };
    let file = opens().map_err(|error| Unasked::Lock(error.kind()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Unasked::Taken),
        Err(TryLockError::Error(error)) => Err(Unasked::Lock(error.kind())),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::env::temp_dir;
    use std::fs::{remove_dir_all, write};
    use std::process::id;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::sync_channel;

    use eileen_platform::{FakePerson, FakePersonCheck};
    use eileen_stdx::thread::spawn_named;

    use super::*;

    /// A person whose answers a test gives, and the folder of their lock, which goes with it.
    pub(crate) struct Asked {
        pub(crate) check: Arc<FakePersonCheck>,
        folder: PathBuf,
    }

    impl Asked {
        pub(crate) fn new() -> Self {
            static LAST: AtomicU32 = AtomicU32::new(0);
            let number = LAST.fetch_add(1, Ordering::Relaxed);
            let folder = temp_dir().join(format!("eileen-person-{}-{number}", id()));
            drop(remove_dir_all(&folder));
            Self { check: Arc::default(), folder }
        }

        pub(crate) fn lock(&self) -> PathBuf {
            self.folder.join("eileen").join(LOCK)
        }

        pub(crate) fn person(&self) -> Person {
            let check = Arc::clone(&self.check);
            Person::new(check, self.lock())
        }

        fn question(&self) -> Question {
            let words = CheckWords::new("let Claude run the tests").unwrap();
            self.person().question(words, CheckBy::Person)
        }
    }

    impl Drop for Asked {
        fn drop(&mut self) {
            drop(remove_dir_all(&self.folder));
        }
    }

    #[test]
    fn one_program_at_a_time_asks_the_person() {
        let asked = Asked::new();
        asked.check.set_person(FakePerson::Answers(CheckAnswer::Allowed));
        let other = hold(&asked.lock()).unwrap();
        assert_eq!(asked.question().ask(), Err(Unasked::Taken), "the other one asks");
        assert_eq!(asked.check.asked(), [], "no second window opens");
        drop(other.unlock());
        assert_eq!(asked.question().ask(), Ok(CheckAnswer::Allowed), "its turn has come");
        drop(hold(&asked.lock()).unwrap());
    }

    #[test]
    fn the_lock_is_held_until_the_window_has_gone() {
        let asked = Asked::new();
        let (shows, seen) = sync_channel(1);
        let watching = asked.check.watch(Box::new(move |_| shows.send(()).unwrap()));
        let question = Arc::new(asked.question());
        let asking = Arc::clone(&question);
        let thread = spawn_named("asks", move || asking.ask()).unwrap();
        seen.recv().unwrap();
        drop(watching);
        assert_eq!(hold(&asked.lock()).unwrap_err(), Unasked::Taken, "its window is open");
        question.take_back();
        assert_eq!(thread.join().unwrap(), Ok(CheckAnswer::Closed));
        drop(hold(&asked.lock()).unwrap());
    }

    #[test]
    fn whatever_keeps_the_person_from_being_asked_is_no_answer() {
        let asked = Asked::new();
        let refused = PlatformError::Refused { what: "the check", reason: "the screen is locked" };
        asked.check.set_cannot_ask(Some(refused.clone()));
        assert_eq!(asked.question().ask(), Err(Unasked::System(refused)));
        drop(hold(&asked.lock()).unwrap());
        asked.check.set_cannot_ask(None);
        // The lock cannot be a folder's child where a file has the folder's name.
        let file = asked.folder.join("file");
        write(&file, "").unwrap();
        let check = Arc::clone(&asked.check);
        let words = CheckWords::new("let Claude run the tests").unwrap();
        let ended = Person::new(check, file.join(LOCK)).question(words, CheckBy::Person).ask();
        assert!(matches!(ended, Err(Unasked::Lock(_))), "{ended:?}");
        assert_eq!(asked.check.asked(), [], "nothing was shown");
    }

    #[tokio::test]
    async fn the_system_says_why_it_could_not_ask() {
        let asked = Asked::new();
        let refused = PlatformError::Refused { what: "the check", reason: "the screen is locked" };
        for why in [None, Some(refused), Some(PlatformError::Unavailable { what: "the check" })] {
            asked.check.set_cannot_ask(why.clone());
            assert_eq!(asked.person().can_ask().await.err(), why);
        }
    }

    #[cfg(unix)]
    #[test]
    fn no_other_user_can_hold_the_lock() {
        use std::os::unix::fs::PermissionsExt as _;

        let asked = Asked::new();
        drop(hold(&asked.lock()).unwrap());
        let mode = std::fs::metadata(asked.lock()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
