//! What a person at a terminal reads and types ([`Talk`]).
//!
//! - **An answer comes after its question.** What was typed before is thrown away, so nobody says
//!   yes to a computer they have not seen yet, nor no with an Enter too many. A line that was begun
//!   before goes too, which the terminal still holds (`tty`).
//! - **An empty line is an answer**, and each question says what it means. Whoever presses Esc and
//!   then Enter has typed one too, since a key that is no text is no part of a line.
//! - **There is no answer** once nobody can type one any more.
//! - **Whoever asks while other things go on**, as `eileen mesh serve` does, shows the question with
//!   [`Talk::pose`] and takes the lines as they come ([`Talk::typed`]). Each says when it was begun,
//!   so the first rule holds there too, also when the terminal stood still for a while and took no
//!   question.
//! - **The window's title** can say what goes on ([`Talk::title`]). The old one comes back.

mod title;
mod tty;

use std::env;
use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal, Stdout, Write};
use std::num::NonZeroUsize;

use eileen_rt::channel::{self, Receiver, Sender, TrySendError};
use eileen_stdx::thread::spawn_named;
use tokio::time::Instant;

use self::title::Title;
pub(super) use self::tty::{Tty, may_read};
use super::{MeshError, cannot};

/// The most lines kept that nobody has read yet.
const MAX_TYPED: NonZeroUsize = NonZeroUsize::new(16).unwrap();

const USE: &str = "use the terminal";

/// A line that somebody typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    /// The line, without the space around it.
    pub line: String,
    /// When the first of it came. Ctrl+D hands over a line that Enter has not ended yet, so the
    /// rest may come long after, and answer a question that nobody had asked when it was begun.
    pub at: Instant,
}

impl Typed {
    /// A line that was typed just now.
    #[must_use]
    pub fn now(line: &str) -> Self {
        Self { line: line.to_owned(), at: Instant::now() }
    }
}

/// A person at a terminal. Dropping it gives the window its old title back.
#[derive(Debug)]
pub struct Talk<W: Write> {
    typed: Receiver<Typed>,
    shown: W,
    /// The terminal itself, where there is one and somebody types there.
    tty: Option<Box<dyn Tty>>,
    /// The title of its window, where that has one.
    title: Option<Title>,
    /// Whether what it shows goes to a terminal.
    seen: bool,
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
        let talk = Self::new(typed, io::stdout()).on_screen();
        #[cfg(unix)]
        let talk = talk.at(Box::new(tty::Ends { typed: io::stdin(), shown: io::stdout() }));
        Ok(talk)
    }

    /// Whoever reads what this process writes, where nobody can type.
    #[must_use]
    pub fn output() -> Self {
        Self::nobody(io::stdout()).on_screen()
    }

    /// The same, and it knows of the terminal that the output goes to, if it is one.
    fn on_screen(self) -> Self {
        if !io::stdout().is_terminal() {
            return self;
        }
        let talk = self.seen();
        #[cfg(unix)]
        let talk = talk.at(Box::new(tty::Screen(io::stdout())));
        // FIXME(BUILD.md 2.20, S2): a Windows console shows what sets a title as text, until a call
        // of the system that nothing here makes yet.
        if cfg!(windows) { talk } else { talk.titled(|name| env::var_os(name)) }
    }
}

impl<W: Write> Talk<W> {
    /// Whoever types the lines of `typed` and reads `shown`.
    #[must_use]
    pub const fn new(typed: Receiver<Typed>, shown: W) -> Self {
        Self { typed, shown, tty: None, title: None, seen: false }
    }

    /// The same person, at this terminal.
    #[cfg(any(unix, test))]
    pub(super) fn at(mut self, tty: Box<dyn Tty>) -> Self {
        self.tty = Some(tty);
        self
    }

    /// The same, and what it shows goes to a terminal.
    #[must_use]
    pub(super) const fn seen(mut self) -> Self {
        self.seen = true;
        self
    }

    /// The same person, at a terminal whose window has a title, if one with these variables has any.
    pub(super) fn titled(mut self, var: impl Fn(&str) -> Option<OsString>) -> Self {
        self.title = Title::of(var);
        self
    }

    /// Whoever reads `shown`, where nobody can type.
    #[must_use]
    pub fn nobody(shown: W) -> Self {
        let (_, typed) = channel::bounded("mesh.typed", MAX_TYPED);
        Self::new(typed, shown)
    }

    /// Whether somebody can see what it shows, as far as this program can tell: a terminal shows
    /// it. A file or another program does not.
    #[must_use]
    pub const fn is_seen(&self) -> bool {
        self.seen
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

    /// Shows this title on the terminal's window, or gives back the one that stood there before.
    /// Another computer's name in it has to have gone through `asks::name`. It matters to nobody
    /// whose window has none.
    pub fn title(&mut self, title: Option<&str>) {
        // The way that each line goes, so that it never stands within one.
        let written = self.title.as_mut().and_then(|shown| shown.turn(title));
        if let Some(written) = written {
            drop(self.shown.write_all(written.as_bytes()).and_then(|()| self.shown.flush()));
        }
    }

    /// How many columns the terminal has, if it says so.
    #[must_use]
    pub fn columns(&self) -> Option<usize> {
        self.tty.as_ref()?.columns()
    }

    /// How many rows it shows at once, if it says so.
    #[must_use]
    pub fn rows(&self) -> Option<usize> {
        self.tty.as_ref()?.rows()
    }

    /// Shows some lines.
    ///
    /// # Errors
    ///
    /// When they cannot be written.
    pub fn say(&mut self, lines: &str) -> Result<(), MeshError> {
        writeln!(self.shown, "{lines}").and_then(|()| self.shown.flush()).map_err(cannot(USE))
    }

    /// Waits until all of it is on the screen, where the terminal can say so.
    ///
    /// # Errors
    ///
    /// When there is no terminal any more.
    pub(super) fn drains(&self) -> Result<(), MeshError> {
        self.tty.as_ref().map_or(Ok(()), |tty| tty.drains()).map_err(cannot(USE))
    }

    /// Whether what it shows still goes to somebody, as far as the terminal can say. A shell can
    /// leave a program behind when its window closes, and nothing tells that one of it.
    pub(super) fn is_there(&self) -> bool {
        self.tty.as_ref().is_none_or(|tty| tty.is_there())
    }

    /// Shows a question whose answer comes with [`Self::typed`], and says since when it can be read.
    /// A line that was begun before that is no answer. What the terminal still has of one does not
    /// come.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn pose(&mut self, question: &str) -> Result<Instant, MeshError> {
        self.say(question)?;
        self.settles()?;
        Ok(Instant::now())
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
        let since = Instant::now();
        // Only now, since lines were still read while the terminal stood still and showed nothing.
        while self.typed.try_recv().is_ok() {}
        let answer = loop {
            match self.typed.recv().await {
                // Its beginning is no part of any answer, and so nor is the rest.
                Some(typed) if typed.at < since => {}
                typed => break typed.map(|typed| typed.line),
            }
        };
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

impl<W: Write> Drop for Talk<W> {
    fn drop(&mut self) {
        self.title(None);
    }
}

/// Passes on the text of each line of `input` until that ends.
fn read_lines(mut input: impl BufRead, lines: &Sender<Typed>) {
    let mut line = Vec::new();
    while let Some(at) = begins(&mut input)
        && matches!(input.read_until(b'\n', &mut line), Ok(1..))
    {
        // Once there is no room, nobody has asked for anything for a long time.
        let typed = Typed { line: text(&line), at };
        if let Err(TrySendError::Closed(_)) = lines.try_send(typed) {
            return;
        }
        line.clear();
    }
}

/// Waits for the first of the next line, and says when that came, or `None` once nothing comes.
fn begins(input: &mut impl BufRead) -> Option<Instant> {
    loop {
        match input.fill_buf() {
            Ok(typed) => return (!typed.is_empty()).then(Instant::now),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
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
    use std::hint::spin_loop;
    use std::io::{BufReader, LineWriter, Read};
    use std::mem;
    use std::sync::{Arc, Mutex};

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
    async fn an_empty_line_is_an_answer_and_the_end_of_the_input_is_none() {
        let (lines, mut talk) = talk();
        let types = async {
            tokio::task::yield_now().await;
            lines.try_send(Typed::now("")).unwrap();
        };
        let (answer, ()) = tokio::join!(talk.ask("Name:"), types);
        assert_eq!(answer.unwrap().as_deref(), Some(""));
        drop(lines);
        assert_eq!(talk.ask("Name:").await.unwrap(), None);
        talk.say("Turned away.").unwrap();
        assert_eq!(talk.shown, b"Name: Name: \nTurned away.\n");
    }

    #[tokio::test]
    async fn lines_come_as_they_are_typed_until_nobody_can() {
        let (lines, mut talk) = talk();
        assert!(talk.hears());
        let typed = Typed::now("yes");
        lines.try_send(typed.clone()).unwrap();
        drop(lines);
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

    /// The clock moves on by a tick, and this gives the time then.
    fn ticks() -> Instant {
        let begins = Instant::now();
        loop {
            let now = Instant::now();
            if now > begins {
                return now;
            }
            spin_loop();
        }
    }

    /// A terminal that keeps what it is given to show, and what of that stood there and when each
    /// time that it settled.
    #[derive(Debug, Clone, Default)]
    struct Kept {
        shown: Arc<Mutex<Vec<u8>>>,
        settled: Arc<Mutex<Vec<(String, Instant)>>>,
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
        fn columns(&self) -> Option<usize> {
            Some(50)
        }

        fn rows(&self) -> Option<usize> {
            Some(20)
        }

        fn settles(&self) -> io::Result<()> {
            // It takes some time.
            ticks();
            let shown = String::from_utf8(self.shown.lock().unwrap().clone()).unwrap();
            self.settled.lock().unwrap().push((shown, Instant::now()));
            self.drains()
        }

        fn drains(&self) -> io::Result<()> {
            if self.gone { Err(io::ErrorKind::NotConnected.into()) } else { Ok(()) }
        }

        fn is_there(&self) -> bool {
            !self.gone
        }
    }

    #[tokio::test]
    async fn a_question_stands_on_the_screen_before_anything_answers_it() {
        let (lines, typed) = channel::bounded("mesh.typed", MAX_TYPED);
        let kept = Kept::default();
        let mut talk = Talk::new(typed, kept.clone()).at(Box::new(kept.clone()));
        assert_eq!((talk.columns(), talk.rows()), (Some(50), Some(20)));
        let since = talk.pose("Is it you?").unwrap();
        let settled = || kept.settled.lock().unwrap().clone();
        let [(shown, at)] = settled().try_into().unwrap();
        assert_eq!(shown, "Is it you?\n");
        assert!(since >= at, "nobody could read it before");
        drop(lines);
        assert_eq!(talk.ask("Name:").await.unwrap(), None);
        assert_eq!(settled()[1].0, "Is it you?\nName: ");
        talk.say("Goodbye.").unwrap();
        assert_eq!(settled().len(), 2, "what asks nothing does not throw away what is typed");

        let gone = Kept { gone: true, ..Kept::default() };
        let mut talk = Talk::nobody(gone.clone()).at(Box::new(gone));
        assert!(talk.pose("Is it you?").is_err() && talk.drains().is_err() && !talk.is_there());
        assert!(talk.ask("Name:").await.is_err());
        let nobody = Talk::nobody(Vec::new());
        assert!(nobody.drains().is_ok() && nobody.is_there(), "it cannot say");
        assert_eq!((nobody.columns(), nobody.rows()), (None, None));
    }

    /// A terminal that somebody had stopped. They typed `yes` before it went on and showed the
    /// question, and had begun the next line.
    #[derive(Debug)]
    struct StoodStill {
        lines: Sender<Typed>,
        begun: Arc<Mutex<Option<Instant>>>,
    }

    impl Tty for StoodStill {
        fn columns(&self) -> Option<usize> {
            None
        }

        fn rows(&self) -> Option<usize> {
            None
        }

        fn settles(&self) -> io::Result<()> {
            self.lines.try_send(Typed::now("yes")).unwrap();
            *self.begun.lock().unwrap() = Some(ticks());
            ticks();
            Ok(())
        }

        fn drains(&self) -> io::Result<()> {
            Ok(())
        }

        fn is_there(&self) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn a_line_that_was_typed_while_the_terminal_stood_still_answers_nothing() {
        let (lines, talk) = talk();
        let begun = Arc::<Mutex<_>>::default();
        let tty = StoodStill { lines: lines.clone(), begun: Arc::clone(&begun) };
        let mut talk = talk.at(Box::new(tty));
        let asks = talk.ask("Do both show the same?");
        let types = async {
            tokio::task::yield_now().await;
            let at = begun.lock().unwrap().unwrap();
            lines.try_send(Typed { line: "yes".to_owned(), at }).unwrap();
            lines.try_send(Typed::now("no")).unwrap();
        };
        let (answer, ()) = tokio::join!(asks, types);
        assert_eq!(answer.unwrap().as_deref(), Some("no"));
    }

    /// Ctrl+D had handed `ye` over before, and `s` with Enter comes after the question.
    #[tokio::test]
    async fn a_line_that_was_begun_before_the_question_answers_nothing() {
        let (lines, mut talk) = talk();
        let begun = Instant::now();
        ticks();
        let types = async {
            tokio::task::yield_now().await;
            for (line, at) in [("yes", begun), ("no", ticks())] {
                lines.try_send(Typed { line: line.to_owned(), at }).unwrap();
            }
        };
        let (answer, ()) = tokio::join!(talk.ask("Do both show the same?"), types);
        assert_eq!(answer.unwrap().as_deref(), Some("no"));
    }

    /// Somebody who types one part after the other, as the test says.
    struct Parts<F>(F);

    impl<F: FnMut() -> io::Result<&'static [u8]>> Read for Parts<F> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let part = (self.0)()?;
            buf.iter_mut().zip(part).for_each(|(to, from)| *to = *from);
            Ok(part.len())
        }
    }

    #[test]
    fn a_line_says_when_the_first_of_it_came() {
        let (lines, mut typed) = channel::bounded("mesh.typed", MAX_TYPED);
        let mut came = Vec::new();
        // The reader waits for each of them.
        let mut parts = ["ye", "s\n", "no\n", ""].into_iter();
        let person = Parts(|| {
            ticks();
            came.push(ticks());
            Ok(parts.next().unwrap().as_bytes())
        });
        read_lines(BufReader::new(person), &lines);
        let [first, second, third, _] = came.try_into().unwrap();
        let yes = typed.try_recv().unwrap();
        assert_eq!(yes.line, "yes");
        assert!((first..second).contains(&yes.at), "neither before nor with the rest");
        let no = typed.try_recv().unwrap();
        assert!(no.line == "no" && no.at >= third, "{no:?}");
    }

    #[test]
    fn a_reader_goes_on_where_there_was_no_room_and_after_a_signal() {
        let (lines, mut typed) = channel::bounded("mesh.typed", MAX_TYPED);
        let mut count = 0;
        let person = Parts(|| {
            count += 1;
            let line = match count {
                1..=20 => "early\n",
                21 => return Err(io::ErrorKind::Interrupted.into()),
                22 => {
                    while typed.try_recv().is_ok() {}
                    "late\n"
                }
                _ => "",
            };
            Ok(line.as_bytes())
        });
        read_lines(BufReader::new(person), &lines);
        assert_eq!(typed.try_recv().unwrap().line, "late");
    }

    #[test]
    fn whoever_leaves_gives_the_window_its_title_back() {
        let kept = Kept::default();
        let shown = || String::from_utf8(mem::take(&mut *kept.shown.lock().unwrap())).unwrap();
        let var = |name: &str| (name == "TERM").then(|| "xterm".into());
        // It keeps what ends no line until somebody flushes it, as the output of a process does.
        let mut talk = Talk::nobody(LineWriter::new(kept.clone())).titled(var);
        talk.say("Hello.").unwrap();
        talk.title(Some("42 minutes left"));
        assert_eq!(shown(), "Hello.\n\x1b[22;0t\x1b]0;42 minutes left\x07");
        talk.say("Goodbye.").unwrap();
        assert_eq!(shown(), "Goodbye.\n");
        drop(talk);
        assert_eq!(shown(), "\x1b]0;\x07\x1b[23;0t");

        // One without a title reads nothing of it.
        let mut talk = Talk::nobody(kept.clone());
        talk.title(Some("42 minutes left"));
        drop(talk);
        assert_eq!(shown(), "");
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
