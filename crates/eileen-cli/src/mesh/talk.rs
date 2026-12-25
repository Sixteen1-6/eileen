//! What a person at a terminal reads and types ([`Talk`]).
//!
//! - **An answer comes after its question.** What was typed before is thrown away, so nobody says
//!   yes to a computer they have not seen yet, nor no with an Enter too many.
//! - **An empty line is a no**, and so is the end of the input.
//! - **Whoever asks while other things go on**, as `eileen mesh serve` does, takes the lines as they
//!   come ([`Talk::typed`]). Each says when it was typed, so the first rule holds there too, also
//!   when the terminal stood still for a while and took no question.

use std::io::{self, BufRead, IsTerminal as _, Stdout, Write};
use std::num::NonZeroUsize;

use eileen_rt::channel::{self, Receiver, Sender, TrySendError};
use eileen_stdx::thread::spawn_named;
use tokio::time::Instant;

use super::{MeshError, cannot};

/// The most lines kept that nobody has read yet.
const MAX_TYPED: NonZeroUsize = NonZeroUsize::new(16).unwrap();

const USE: &str = "use the terminal";

/// A line that somebody typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    /// The line, without the space around it.
    pub line: String,
    /// When they had typed it.
    pub at: Instant,
}

impl Typed {
    /// A line that was typed just now.
    #[must_use]
    pub fn now(line: &str) -> Self {
        Self { line: line.trim().to_owned(), at: Instant::now() }
    }
}

/// A person at a terminal.
#[derive(Debug)]
pub struct Talk<W> {
    typed: Receiver<Typed>,
    shown: W,
}

/// Whether there is a person at this process's terminal. An agent that runs a command has none, so
/// this keeps one from answering for its person by mistake. It is no wall: a program of this user's
/// can make a terminal.
#[must_use]
pub fn is_somebody_there() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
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
        Ok(Self { typed, shown: io::stdout() })
    }
}

impl<W: Write> Talk<W> {
    /// Whoever types the lines of `typed` and reads `shown`.
    #[must_use]
    pub const fn new(typed: Receiver<Typed>, shown: W) -> Self {
        Self { typed, shown }
    }

    /// Whoever reads `shown`, where nobody can type.
    #[must_use]
    pub fn nobody(shown: W) -> Self {
        let (_, typed) = channel::bounded("mesh.typed", MAX_TYPED);
        Self { typed, shown }
    }

    /// Whether somebody can type, now or later.
    #[must_use]
    pub fn hears(&self) -> bool {
        !self.typed.is_closed()
    }

    /// The next line that somebody types, or `None` once nobody can. Dropping the future loses
    /// none.
    pub async fn typed(&mut self) -> Option<Typed> {
        self.typed.recv().await
    }

    /// Rings the terminal's bell, which matters to nobody who cannot hear it.
    pub fn ring(&mut self) {
        drop(self.shown.write_all(b"\x07").and_then(|()| self.shown.flush()));
    }

    /// Shows some lines.
    ///
    /// # Errors
    ///
    /// When they cannot be written.
    pub fn say(&mut self, lines: &str) -> Result<(), MeshError> {
        writeln!(self.shown, "{lines}").and_then(|()| self.shown.flush()).map_err(cannot(USE))
    }

    /// Asks a question and waits for the answer, which is `None` for no.
    ///
    /// # Errors
    ///
    /// When the question cannot be written.
    pub async fn ask(&mut self, question: &str) -> Result<Option<String>, MeshError> {
        while self.typed.try_recv().is_ok() {}
        write!(self.shown, "{question} ").and_then(|()| self.shown.flush()).map_err(cannot(USE))?;
        let answer = self.typed.recv().await.map(|typed| typed.line);
        if answer.is_none() {
            // The cursor still stands behind the question.
            writeln!(self.shown).map_err(cannot(USE))?;
        }
        Ok(answer.filter(|answer| !answer.is_empty()))
    }
}

/// Passes on each line of `input`, without the space around it, until that ends.
fn read_lines(mut input: impl BufRead, lines: &Sender<Typed>) {
    let mut line = Vec::new();
    while matches!(input.read_until(b'\n', &mut line), Ok(1..)) {
        // A key that is no text must not end the talk, and is no answer to anything.
        let typed = Typed::now(&String::from_utf8_lossy(&line));
        // Once there is no room, nobody has asked for anything for a long time.
        if let Err(TrySendError::Closed(_)) = lines.try_send(typed) {
            return;
        }
        line.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk() -> (Sender<Typed>, Talk<Vec<u8>>) {
        let (lines, typed) = channel::bounded("mesh.typed", MAX_TYPED);
        (lines, Talk::new(typed, Vec::new()))
    }

    #[tokio::test]
    async fn only_what_is_typed_after_the_question_answers_it() {
        let (lines, mut talk) = talk();
        for early in ["yes", "", "studio"] {
            lines.try_send(Typed::now(early)).unwrap();
        }
        let asks = talk.ask("Name:");
        let types = async {
            tokio::task::yield_now().await;
            lines.try_send(Typed::now("laptop")).unwrap();
        };
        let (answer, ()) = tokio::join!(asks, types);
        assert_eq!(answer.unwrap().as_deref(), Some("laptop"));
        assert_eq!(talk.shown, b"Name: ");
    }

    #[tokio::test]
    async fn an_empty_line_and_the_end_of_the_input_are_a_no() {
        let (lines, mut talk) = talk();
        let types = async {
            tokio::task::yield_now().await;
            lines.try_send(Typed::now("")).unwrap();
        };
        let (answer, ()) = tokio::join!(talk.ask("Name:"), types);
        assert_eq!(answer.unwrap(), None);
        drop(lines);
        assert_eq!(talk.ask("Name:").await.unwrap(), None);
        talk.say("Turned away.").unwrap();
        assert_eq!(talk.shown, b"Name: Name: \nTurned away.\n");
    }

    #[tokio::test]
    async fn lines_come_as_they_are_typed_until_nobody_can() {
        let (lines, mut talk) = talk();
        assert!(talk.hears());
        let typed = Typed::now(" yes\n");
        lines.try_send(typed.clone()).unwrap();
        drop(lines);
        assert_eq!(typed.line, "yes");
        assert_eq!(talk.typed().await, Some(typed));
        assert_eq!(talk.typed().await, None);
        assert!(!talk.hears());
        talk.ring();
        assert_eq!(talk.shown, b"\x07");

        let mut talk = Talk::nobody(Vec::new());
        assert!(!talk.hears());
        assert_eq!(talk.typed().await, None);
        talk.say("Hello.").unwrap();
        assert_eq!(talk.shown, b"Hello.\n");
    }

    #[test]
    fn lines_come_without_the_space_around_them_until_the_input_ends() {
        let (lines, mut typed) = channel::bounded("mesh.typed", MAX_TYPED);
        read_lines(&b"  studio \r\n\ny\xffes\nlast"[..], &lines);
        let all = std::iter::from_fn(|| typed.try_recv().ok()).map(|typed| typed.line);
        assert_eq!(all.collect::<Vec<_>>(), ["studio", "", "y\u{fffd}es", "last"]);
        // Too many do not hold the reader up, and nor does nobody.
        read_lines(&b"x\n".repeat(3 * MAX_TYPED.get())[..], &lines);
        drop(typed);
        read_lines(&b"x\ny\n"[..], &lines);
    }
}
