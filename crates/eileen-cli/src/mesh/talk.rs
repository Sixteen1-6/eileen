//! What a person at a terminal reads and types ([`Talk`]).
//!
//! - **An answer comes after its question.** What was typed before is thrown away, so nobody says
//!   yes to a computer they have not seen yet, nor no with an Enter too many. A line that was begun
//!   before goes too, which the terminal still holds (`tty`).
//! - **An empty line is an answer**, and each question says what it means. Whoever presses Esc and
//!   then Enter has typed one too, since a key that is no text is no part of a line.
//! - **There is no answer** once nobody can type one any more.

mod tty;

use std::io::{self, BufRead, IsTerminal, Stdout, Write};
use std::num::NonZeroUsize;

use eileen_rt::channel::{self, Receiver, Sender, TrySendError};
use eileen_stdx::thread::spawn_named;

pub(super) use self::tty::Tty;
use super::{MeshError, cannot};

/// The most lines kept that nobody has read yet.
const MAX_TYPED: NonZeroUsize = NonZeroUsize::new(16).unwrap();

const USE: &str = "use the terminal";

/// A person at a terminal.
#[derive(Debug)]
pub struct Talk<W> {
    typed: Receiver<String>,
    shown: W,
    /// The terminal itself, where there is one and somebody types there.
    tty: Option<Box<dyn Tty>>,
}

/// Whether there is a person at this process's terminal. An agent that runs a command has none, so
/// this keeps one from answering for its person by mistake. It is no wall: a program of this user's
/// can make a terminal.
#[must_use]
pub fn is_somebody_there() -> bool {
    are_terminals(&io::stdin(), &io::stdout())
}

/// Whether somebody can type at the one end and read at the other.
fn are_terminals(typed: &impl IsTerminal, shown: &impl IsTerminal) -> bool {
    typed.is_terminal() && shown.is_terminal()
}

impl Talk<Stdout> {
    /// The person at this process's terminal. Call it once.
    ///
    /// # Errors
    ///
    /// When the thread that reads the terminal cannot start.
    pub fn here() -> Result<Self, MeshError> {
        let (lines, typed) = channel::bounded("mesh.typed", MAX_TYPED);
        // Not one of the runtime's threads: a read of a terminal cannot be ended, and the runtime
        // would wait for it before the program ends.
        let reads = move || read_lines(io::stdin().lock(), &lines);
        drop(spawn_named("mesh.typed", reads).map_err(cannot(USE))?);
        let talk = Self::new(typed, io::stdout());
        #[cfg(unix)]
        let talk = talk.at(Box::new(tty::Ends { typed: io::stdin(), shown: io::stdout() }));
        Ok(talk)
    }
}

impl<W: Write> Talk<W> {
    /// Whoever types the lines of `typed` and reads `shown`.
    #[must_use]
    pub const fn new(typed: Receiver<String>, shown: W) -> Self {
        Self { typed, shown, tty: None }
    }

    /// The same person, at this terminal.
    #[cfg(any(unix, test))]
    pub(super) fn at(self, tty: Box<dyn Tty>) -> Self {
        Self { tty: Some(tty), ..self }
    }

    /// Shows some lines.
    ///
    /// # Errors
    ///
    /// When they cannot be written.
    pub fn say(&mut self, lines: &str) -> Result<(), MeshError> {
        writeln!(self.shown, "{lines}").and_then(|()| self.shown.flush()).map_err(cannot(USE))
    }

    /// Asks a question and waits for the answer, which may be an empty line. It is `None` once
    /// nobody can type one.
    ///
    /// # Errors
    ///
    /// When the question cannot be written.
    pub async fn ask(&mut self, question: &str) -> Result<Option<String>, MeshError> {
        write!(self.shown, "{question} ").and_then(|()| self.shown.flush()).map_err(cannot(USE))?;
        self.settles()?;
        // Only now, since lines were still read while the terminal stood still and showed nothing.
        while self.typed.try_recv().is_ok() {}
        let answer = self.typed.recv().await;
        if answer.is_none() {
            // The cursor still stands behind the question.
            writeln!(self.shown).map_err(cannot(USE))?;
        }
        Ok(answer)
    }

    /// Waits until all of it is on the screen, and throws away a line that was begun before.
    fn settles(&self) -> Result<(), MeshError> {
        self.tty.as_ref().map_or(Ok(()), |tty| tty.settles()).map_err(cannot(USE))
    }
}

/// Passes on the text of each line of `input` until that ends.
fn read_lines(mut input: impl BufRead, lines: &Sender<String>) {
    let mut line = Vec::new();
    while matches!(input.read_until(b'\n', &mut line), Ok(1..)) {
        // Once there is no room, nobody has asked for anything for a long time.
        if let Err(TrySendError::Closed(_)) = lines.try_send(text(&line)) {
            return;
        }
        line.clear();
    }
}

/// The text of a typed line, without the space around it. A key that is no text must not end the
/// talk, and is no answer to anything.
fn text(line: &[u8]) -> String {
    let line = String::from_utf8_lossy(line);
    line.chars().filter(|key| !key.is_control()).collect::<String>().trim().to_owned()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    fn talk() -> (Sender<String>, Talk<Vec<u8>>) {
        let (lines, typed) = channel::bounded("mesh.typed", MAX_TYPED);
        (lines, Talk::new(typed, Vec::new()))
    }

    #[tokio::test]
    async fn only_what_is_typed_after_the_question_answers_it() {
        let (lines, mut talk) = talk();
        for early in ["yes", "", "studio"] {
            lines.try_send(early.to_owned()).unwrap();
        }
        let asks = talk.ask("Name:");
        let types = async {
            tokio::task::yield_now().await;
            lines.try_send("laptop".to_owned()).unwrap();
        };
        let (answer, ()) = tokio::join!(asks, types);
        assert_eq!(answer.unwrap().as_deref(), Some("laptop"));
        assert_eq!(talk.shown, b"Name: ");
    }

    #[tokio::test]
    async fn an_empty_line_is_an_answer_and_the_end_of_the_input_is_none() {
        let (lines, mut talk) = talk();
        let types = async {
            tokio::task::yield_now().await;
            lines.try_send(String::new()).unwrap();
        };
        let (answer, ()) = tokio::join!(talk.ask("Name:"), types);
        assert_eq!(answer.unwrap().as_deref(), Some(""));
        drop(lines);
        assert_eq!(talk.ask("Name:").await.unwrap(), None);
        talk.say("Turned away.").unwrap();
        assert_eq!(talk.shown, b"Name: Name: \nTurned away.\n");
    }

    /// A terminal that keeps what it is given to show, and what of that stood there each time that
    /// it settled.
    #[derive(Debug, Clone, Default)]
    struct Kept {
        shown: Arc<Mutex<Vec<u8>>>,
        settled: Arc<Mutex<Vec<String>>>,
        /// Whether it can no longer be asked for anything.
        gone: bool,
    }

    impl Write for Kept {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.shown.lock().unwrap().extend(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Tty for Kept {
        fn settles(&self) -> io::Result<()> {
            let shown = String::from_utf8(self.shown.lock().unwrap().clone()).unwrap();
            self.settled.lock().unwrap().push(shown);
            if self.gone { Err(io::ErrorKind::NotConnected.into()) } else { Ok(()) }
        }
    }

    #[tokio::test]
    async fn a_question_stands_on_the_screen_before_anything_answers_it() {
        let (lines, typed) = channel::bounded("mesh.typed", MAX_TYPED);
        let kept = Kept::default();
        let mut talk = Talk::new(typed, kept.clone()).at(Box::new(kept.clone()));
        drop(lines);
        talk.say("Is it you?").unwrap();
        assert_eq!(talk.ask("Name:").await.unwrap(), None);
        talk.say("Goodbye.").unwrap();
        // What asks nothing does not throw away what is typed.
        assert_eq!(*kept.settled.lock().unwrap(), ["Is it you?\nName: "]);

        let gone = Kept { gone: true, ..Kept::default() };
        let (_lines, typed) = channel::bounded("mesh.typed", MAX_TYPED);
        let mut talk = Talk::new(typed, gone.clone()).at(Box::new(gone));
        assert!(talk.ask("Name:").await.is_err());
    }

    /// A terminal that somebody had stopped. They typed `yes` before it went on and showed the
    /// question.
    #[derive(Debug)]
    struct StoodStill(Sender<String>);

    impl Tty for StoodStill {
        fn settles(&self) -> io::Result<()> {
            self.0.try_send("yes".to_owned()).unwrap();
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_line_that_was_typed_while_the_terminal_stood_still_answers_nothing() {
        let (lines, talk) = talk();
        let mut talk = talk.at(Box::new(StoodStill(lines.clone())));
        let asks = talk.ask("Do both show the same?");
        let types = async {
            tokio::task::yield_now().await;
            lines.try_send("no".to_owned()).unwrap();
        };
        let (answer, ()) = tokio::join!(asks, types);
        assert_eq!(answer.unwrap().as_deref(), Some("no"));
    }

    #[test]
    fn lines_come_without_the_space_around_them_until_the_input_ends() {
        let (lines, mut typed) = channel::bounded("mesh.typed", MAX_TYPED);
        read_lines(&b"  studio \r\n\ny\xffes\nlast"[..], &lines);
        let all: Vec<_> = std::iter::from_fn(|| typed.try_recv().ok()).collect();
        assert_eq!(all, ["studio", "", "y\u{fffd}es", "last"]);
        // Too many do not hold the reader up, and nor does nobody.
        read_lines(&b"x\n".repeat(3 * MAX_TYPED.get())[..], &lines);
        drop(typed);
        read_lines(&b"x\ny\n"[..], &lines);
    }

    #[test]
    fn a_key_that_is_no_text_is_no_part_of_a_line() {
        for (typed, line) in [
            (&b"\x1b\n"[..], ""),
            (b"\x1b \x07\n", ""),
            (b"Kim's laptop\x07\r\n", "Kim's laptop"),
            // The space goes that stood beside such a key too.
            (b"\x01 yes \x7f\n", "yes"),
        ] {
            assert_eq!(text(typed), line, "{typed:?}");
        }
    }
}
