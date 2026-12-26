//! The terminal itself, beside what is written to it and read from it.
//!
//! - **What was half typed when a question comes is thrown away.** A terminal keeps a line until
//!   Enter ends it, so nobody has seen it yet, and it would become a part of the answer.
//! - **Only what is on the screen was asked.** A terminal that was stopped with Ctrl+S takes some
//!   thousand characters all the same and shows none of them. So the question is written first, and
//!   what was typed goes once the terminal has shown it.
//! - **None of it is there on Windows yet**, where a line that was begun before a question stays a
//!   part of its answer. Nobody is asked for an agent there (`wiring::person`).
//!
//! # Prior art
//!
//! Read on 2026-12-25: sudo (3d19f16a6b, `src/tgetpass.c` and `lib/util/term.c`) drops what was typed
//! and then writes its question, so what is typed while the terminal stands still is a part of the
//! answer. In the background it stops until somebody brings it to the front. `eileen mesh serve` asks
//! nobody there and goes on ([`may_read`]), since the connections and the agents are in it too.

use std::fmt;
use std::io;
#[cfg(unix)]
use std::os::fd::AsFd;

#[cfg(unix)]
use rustix::event::{PollFd, PollFlags, Timespec, poll};
#[cfg(target_os = "macos")]
use rustix::fs::{fstat, stat};
#[cfg(unix)]
use rustix::io::retry_on_intr;
#[cfg(unix)]
use rustix::process::getpgrp;
#[cfg(target_os = "macos")]
use rustix::termios::ttyname;
#[cfg(unix)]
use rustix::termios::{QueueSelector, Winsize, tcdrain, tcflush, tcgetpgrp, tcgetwinsize};

/// A terminal where a person reads and types.
pub(in crate::mesh) trait Tty: fmt::Debug + Send {
    /// How many columns it has, if it says so.
    fn columns(&self) -> Option<usize>;
    /// How many rows it shows at once, if it says so.
    fn rows(&self) -> Option<usize>;
    /// Waits until all that was written is on the screen, and throws away what was typed until then
    /// and nobody has read, also a line that Enter has not ended. It fails once the terminal is gone.
    fn settles(&self) -> io::Result<()>;
    /// Waits until all that was written is on the screen. A program in the background does not wait,
    /// since the system would stop it. It fails once the terminal is gone.
    fn drains(&self) -> io::Result<()>;
    /// Whether it is still there. One whose window was closed is not, and a program in its background
    /// can go on without it.
    fn is_there(&self) -> bool;
}

/// The two ends of a terminal that a program has.
#[cfg(unix)]
#[derive(Debug)]
pub(super) struct Ends<Typed, Shown> {
    pub(super) typed: Typed,
    pub(super) shown: Shown,
}

#[cfg(unix)]
impl<Typed, Shown: AsFd> Ends<Typed, Shown> {
    /// How long a side of the window is. A terminal that does not know says 0.
    fn side(&self, of: impl Fn(Winsize) -> u16) -> Option<usize> {
        let size = tcgetwinsize(&self.shown).ok()?;
        Some(of(size)).filter(|cells| *cells > 0).map(usize::from)
    }
}

#[cfg(unix)]
impl<Typed, Shown> Tty for Ends<Typed, Shown>
where
    Typed: AsFd + fmt::Debug + Send,
    Shown: AsFd + fmt::Debug + Send,
{
    fn columns(&self) -> Option<usize> {
        self.side(|size| size.ws_col)
    }

    fn rows(&self) -> Option<usize> {
        self.side(|size| size.ws_row)
    }

    fn settles(&self) -> io::Result<()> {
        retry_on_intr(|| tcdrain(&self.shown))?;
        still_there(&self.shown)?;
        retry_on_intr(|| tcflush(&self.typed, QueueSelector::IFlush))?;
        Ok(())
    }

    fn drains(&self) -> io::Result<()> {
        drains(&self.shown)
    }

    fn is_there(&self) -> bool {
        is_there(&self.shown)
    }
}

/// A terminal that shows something and where nobody types. Nothing has to fit it, since nobody
/// answers there.
#[cfg(unix)]
#[derive(Debug)]
pub(super) struct Screen<Shown>(pub(super) Shown);

#[cfg(unix)]
impl<Shown: AsFd + fmt::Debug + Send> Tty for Screen<Shown> {
    fn columns(&self) -> Option<usize> {
        None
    }

    fn rows(&self) -> Option<usize> {
        None
    }

    fn settles(&self) -> io::Result<()> {
        self.drains()
    }

    fn drains(&self) -> io::Result<()> {
        drains(&self.0)
    }

    fn is_there(&self) -> bool {
        is_there(&self.0)
    }
}

/// [`Tty::drains`] at the end `shown`.
#[cfg(unix)]
fn drains(shown: &impl AsFd) -> io::Result<()> {
    if !tcgetpgrp(shown).is_ok_and(|front| front != getpgrp()) {
        retry_on_intr(|| tcdrain(shown))?;
    }
    still_there(shown)
}

/// Fails once the terminal at the end `shown` is gone. What it was given has left it by then, but
/// nobody has read that.
#[cfg(unix)]
fn still_there(shown: &impl AsFd) -> io::Result<()> {
    if is_there(shown) { Ok(()) } else { Err(io::ErrorKind::BrokenPipe.into()) }
}

/// [`Tty::is_there`] at the end `shown`.
///
/// Linux refuses each question to a terminal whose window was closed. A Mac may still answer one: its
/// driver (xnu 11417.140.69, `bsd/kern/tty_dev.c`) looks a terminal up by its number each time, and
/// only notes on it that it was closed.
#[cfg(unix)]
fn is_there(shown: &impl AsFd) -> bool {
    tcgetwinsize(shown).is_ok() && !has_hung_up(shown) && !is_the_next_one(shown)
}

/// Whether the system notes on the terminal that its window was closed.
#[cfg(unix)]
fn has_hung_up(shown: &impl AsFd) -> bool {
    // A Mac looks at a terminal only where something is asked of it, so what can be read is asked.
    let mut ends = [PollFd::new(shown, PollFlags::IN)];
    let now = Timespec { tv_sec: 0, tv_nsec: 0 };
    let told = poll(&mut ends, Some(&now)).is_ok();
    told && ends.iter().any(|end| end.revents().contains(PollFlags::HUP))
}

/// Whether the answers come from the terminal of a newer window. A Mac gives the number of a closed
/// one out again, and the file with its name is then another. What cannot be looked up counts as the
/// same.
#[cfg(target_os = "macos")]
fn is_the_next_one(shown: &impl AsFd) -> bool {
    let named = ttyname(shown, Vec::new()).and_then(stat);
    let (Ok(own), Ok(named)) = (fstat(shown), named) else { return false };
    (own.st_dev, own.st_ino) != (named.st_dev, named.st_ino)
}

/// Whether the answers come from the terminal of a newer window, which only a Mac mixes up.
#[cfg(all(unix, not(target_os = "macos")))]
const fn is_the_next_one(_: &impl AsFd) -> bool {
    false
}

/// Whether this program may read its terminal. macOS and Linux stop one in the background that
/// does, as after `eileen mesh serve &`. Where no shell shares a terminal out, every program may.
#[cfg(unix)]
pub(in crate::mesh) fn may_read() -> bool {
    tcgetpgrp(io::stdin()).ok().is_none_or(|front| front == getpgrp())
}

/// Whether this program may read its terminal, as each may on Windows.
#[cfg(not(unix))]
pub(in crate::mesh) const fn may_read() -> bool {
    true
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::fs::File;
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::os::fd::BorrowedFd;
    use std::sync::Mutex;

    use rustix::fs::{Mode, OFlags, open};
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use rustix::termios::tcsetwinsize;

    use super::super::are_terminals;
    use super::*;

    /// A terminal of the test's own, from both sides: the person's and a program's.
    fn terminal() -> (File, File) {
        let person = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&person).unwrap();
        unlockpt(&person).unwrap();
        let name = ptsname(&person, Vec::new()).unwrap();
        let program = open(name, OFlags::RDWR | OFlags::NOCTTY, Mode::empty()).unwrap();
        (person.into(), program.into())
    }

    fn ends(program: &File) -> Ends<File, File> {
        Ends { typed: program.try_clone().unwrap(), shown: program.try_clone().unwrap() }
    }

    #[test]
    fn what_was_half_typed_before_a_question_is_no_part_of_its_answer() {
        let (mut person, mut program) = terminal();
        let tty = ends(&program);
        for forgets in [false, true] {
            person.write_all(b"ye").unwrap();
            program.write_all(b"?").unwrap();
            // The terminal shows what it was given in any order, and holds it from then on.
            let mut shown = [0; 3];
            person.read_exact(&mut shown).unwrap();
            if forgets {
                tty.settles().unwrap();
            }
            person.write_all(b"no\n").unwrap();
            let mut line = String::new();
            BufReader::new(&program).read_line(&mut line).unwrap();
            assert_eq!(line, if forgets { "no\n" } else { "yeno\n" });
            // `no` and the new line.
            person.read_exact(&mut [0; 4]).unwrap();
        }
    }

    #[test]
    fn a_terminal_says_how_large_it_is_if_it_knows() {
        let (person, program) = terminal();
        let tty = ends(&program);
        assert_eq!((tty.columns(), tty.rows()), (None, None));
        let size = Winsize { ws_row: 24, ws_col: 50, ws_xpixel: 0, ws_ypixel: 0 };
        tcsetwinsize(&person, size).unwrap();
        assert_eq!((tty.columns(), tty.rows()), (Some(50), Some(24)));
    }

    /// An end of a terminal that notes when it is used.
    #[derive(Debug)]
    struct Noted<'a> {
        name: &'static str,
        end: &'a File,
        used: &'a Mutex<Vec<&'static str>>,
    }

    impl AsFd for Noted<'_> {
        fn as_fd(&self) -> BorrowedFd<'_> {
            self.used.lock().unwrap().push(self.name);
            self.end.as_fd()
        }
    }

    #[test]
    fn what_was_typed_goes_only_once_the_question_is_on_the_screen() {
        let (_person, program) = terminal();
        let used = Mutex::default();
        let end = |name| Noted { name, end: &program, used: &used };
        Ends { typed: end("typed"), shown: end("shown") }.settles().unwrap();
        let mut used = used.into_inner().unwrap();
        assert_eq!(used.pop(), Some("typed"));
        assert!(!used.is_empty() && used.iter().all(|end| *end == "shown"), "{used:?}");
    }

    #[test]
    fn what_is_no_terminal_does_not_settle() {
        let nothing = File::open("/dev/null").unwrap();
        let tty = ends(&nothing);
        assert!(tty.settles().is_err() && tty.drains().is_err() && !tty.is_there());
        assert_eq!((tty.columns(), tty.rows()), (None, None));
    }

    /// A shell can leave a program behind when its window closes.
    #[test]
    fn a_terminal_whose_window_was_closed_is_not_there() {
        let (person, program) = terminal();
        let ttys: [Box<dyn Tty>; 2] =
            [Box::new(ends(&program)), Box::new(Screen(program.try_clone().unwrap()))];
        for tty in &ttys {
            assert!(tty.is_there() && tty.drains().is_ok(), "{tty:?}");
        }
        drop(person);
        for tty in &ttys {
            let says = (tty.is_there(), tty.drains().is_ok(), tty.settles().is_ok());
            assert_eq!(says, (false, false, false), "{tty:?}: {:?}", tcdrain(&program));
        }
    }

    /// A Mac gives the next window the number of the closed one, by which it finds a terminal.
    #[test]
    fn a_terminal_whose_window_was_closed_is_not_the_one_of_the_next_window() {
        let (person, program) = terminal();
        let closed = ends(&program);
        drop(person);
        let (_next, program) = terminal();
        let next = ends(&program);
        assert!(next.is_there() && next.drains().is_ok() && next.settles().is_ok(), "{next:?}");
        let says = (closed.is_there(), closed.drains().is_ok(), closed.settles().is_ok());
        assert_eq!(says, (false, false, false), "{closed:?} beside {next:?}");
    }

    #[test]
    fn somebody_is_there_only_where_both_ends_are_a_terminal() {
        let (_person, program) = terminal();
        let nothing = File::open("/dev/null").unwrap();
        assert!(are_terminals(&program, &program));
        assert!(!are_terminals(&nothing, &program), "a program types the answers");
        assert!(!are_terminals(&program, &nothing), "nobody reads the questions");
    }
}
