//! The terminal a console run is in, as the source of the mute key ([`super::keys`]), on macOS.
//!
//! - **When.** Only when stdin is a terminal that is the run's own controlling terminal with the
//!   run's process group in the foreground, and stdout is a terminal too. Piped or redirected
//!   stdin, a run started in the background, and a run whose output goes to a file get no key, and
//!   the muted line does not name one.
//! - **The mode.** Line editing and echo off, `ISIG` on ([`keys_modes`]): a key comes at once and is
//!   not printed, and Ctrl+C, Ctrl+Z and Ctrl+\ stay the terminal's signals, so Ctrl+C stops the
//!   run exactly as before. Set once, with what was typed before the run dropped.
//! - **The way back.** [`Held`] puts back the modes it found when it is dropped: at the view's end,
//!   on an error, and on a panic, which unwinds (the release profile keeps `panic = "unwind"`).
//!   A run killed by SIGKILL or SIGQUIT leaves the terminal without echo; `stty sane` mends it. A
//!   run in the background by then (Ctrl+Z, then `bg`) leaves the modes to the shell, which keeps
//!   them per job, since a change from the background would stop the process.
//! - **The reader** is a thread of its own, since a read of a terminal blocks. It waits at most
//!   [`LOOK_EVERY`] at a time, so it ends soon after the view, and reads only while the run is in
//!   the foreground.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{Errno, read};
use rustix::termios::{
    LocalModes, OptionalActions, SpecialCodeIndex, Termios, isatty, tcgetattr, tcgetpgrp, tcgetsid,
    tcsetattr,
};
use tokio::sync::mpsc;

use super::keys::{PRESSES_MAX, asks};

/// The reader's thread. Linux keeps 15 bytes of a name.
const THREAD: &str = "eileen-keys";

/// The longest the reader waits for a key before it looks whether the view has ended.
const LOOK_EVERY: Timespec = Timespec { tv_sec: 0, tv_nsec: 100_000_000 };

/// The local modes while the key is read: no line editing and no echo, the signal keys kept.
pub(super) fn keys_modes(modes: LocalModes) -> LocalModes {
    (modes - (LocalModes::ICANON | LocalModes::ECHO)) | LocalModes::ISIG
}

/// The terminal in the key's mode, until this is dropped.
pub(super) struct Held {
    fd: OwnedFd,
    saved: Termios,
    stop: Arc<AtomicBool>,
}

impl Held {
    /// Puts the terminal `fd` in the key's mode.
    pub(super) fn enter(fd: OwnedFd) -> io::Result<Self> {
        let saved = tcgetattr(&fd)?;
        let mut keys = saved.clone();
        keys.local_modes = keys_modes(keys.local_modes);
        keys.special_codes[SpecialCodeIndex::VMIN] = 1;
        keys.special_codes[SpecialCodeIndex::VTIME] = 0;
        tcsetattr(&fd, OptionalActions::Flush, &keys)?;
        Ok(Self { fd, saved, stop: Arc::new(AtomicBool::new(false)) })
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if !background(&self.fd) {
            let _restored_or_gone = tcsetattr(&self.fd, OptionalActions::Now, &self.saved);
        }
    }
}

/// Whether `fd` is this process's controlling terminal.
fn own(fd: impl AsFd) -> bool {
    let session = rustix::process::getsid(None);
    tcgetsid(fd).is_ok_and(|sid| session.is_ok_and(|own| own == sid))
}

/// Whether `fd` is this process's controlling terminal with another process group in its
/// foreground. A terminal that is not its own has no background for it to be in.
fn background(fd: impl AsFd) -> bool {
    own(&fd) && tcgetpgrp(&fd).is_ok_and(|foreground| foreground != rustix::process::getpgrp())
}

/// The run's own terminal in the key's mode, and the presses read from it, when stdin and stdout
/// are both terminals and the run is in its foreground; `None` otherwise, with the terminal left
/// as it was.
pub(super) fn open() -> Option<(Held, mpsc::Receiver<()>)> {
    let (stdin, stdout) = (io::stdin(), io::stdout());
    let fd = stdin.as_fd();
    let ours = isatty(fd) && isatty(stdout.as_fd()) && own(fd) && !background(fd);
    if !ours {
        return None;
    }
    let reader = fd.try_clone_to_owned().ok()?;
    let held = Held::enter(fd.try_clone_to_owned().ok()?).ok()?;
    let (send, keys) = mpsc::channel(PRESSES_MAX);
    let stop = Arc::clone(&held.stop);
    // On a refusal `held` drops here and puts the modes back.
    eileen_stdx::thread::spawn_named(THREAD, move || read_keys(&reader, &send, &stop)).ok()?;
    Some((held, keys))
}

/// Sends a message for each press of the key read from `fd`, until `stop`, the terminal's end, or
/// the component's.
fn read_keys(fd: &OwnedFd, pressed: &mpsc::Sender<()>, stop: &AtomicBool) {
    let mut buf = [0_u8; 16];
    while !stop.load(Ordering::Acquire) {
        if background(fd) {
            // Input is the foreground's, and a read would stop the run: wait, then look again.
            let _waited = poll(&mut [], Some(&LOOK_EVERY));
            continue;
        }
        let mut fds = [PollFd::new(fd, PollFlags::IN)];
        match poll(&mut fds, Some(&LOOK_EVERY)) {
            Ok(0) | Err(Errno::INTR) => continue,
            Ok(_) => {}
            Err(_) => return,
        }
        match read(fd, &mut buf) {
            // The terminal has hung up.
            Ok(0) => return,
            Ok(n) => {
                let key = buf.get(..n).is_some_and(asks);
                if key && pressed.try_send(()) == Err(mpsc::error::TrySendError::Closed(())) {
                    return;
                }
            }
            Err(Errno::INTR | Errno::AGAIN) => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::OwnedFd;
    use std::panic::{self, AssertUnwindSafe};

    use rustix::fs::{Mode, OFlags, open};
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use rustix::termios::{LocalModes, tcgetattr};

    use super::{Held, keys_modes};

    #[test]
    fn the_keys_mode_turns_off_line_editing_and_echo_and_keeps_the_signal_keys() {
        let cooked = LocalModes::ICANON | LocalModes::ECHO | LocalModes::ISIG | LocalModes::IEXTEN;
        let keys = keys_modes(cooked);
        assert!(!keys.intersects(LocalModes::ICANON | LocalModes::ECHO), "a key at once, unseen");
        assert!(keys.contains(LocalModes::ISIG), "Ctrl+C is still the terminal's SIGINT");
        assert!(keys.contains(LocalModes::IEXTEN), "and nothing else changes");
        assert!(keys_modes(LocalModes::empty()).contains(LocalModes::ISIG), "even when it was off");
    }

    /// A terminal of the test's own: the far end of a new pseudo-terminal, which is no
    /// controlling terminal, so the user's own is never touched.
    fn terminal() -> (OwnedFd, OwnedFd) {
        let far = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&far).unwrap();
        unlockpt(&far).unwrap();
        let name = ptsname(&far, Vec::new()).unwrap();
        let near = open(name.as_c_str(), OFlags::RDWR | OFlags::NOCTTY, Mode::empty()).unwrap();
        (far, near)
    }

    /// The terminal's local modes, but `PENDIN`, which the kernel sets by itself when line
    /// editing comes back, to show again what was typed meanwhile.
    fn modes(fd: &OwnedFd) -> LocalModes {
        tcgetattr(fd).unwrap().local_modes - LocalModes::PENDIN
    }

    #[test]
    fn the_terminal_gets_its_modes_back_when_the_hold_ends_and_when_a_panic_unwinds_it() {
        let (_far, near) = terminal();
        let before = modes(&near);
        assert!(before.contains(LocalModes::ICANON | LocalModes::ECHO), "a cooked terminal");
        let held = Held::enter(near.try_clone().unwrap()).unwrap();
        assert_eq!(modes(&near), keys_modes(before), "in the key's mode");
        drop(held);
        assert_eq!(modes(&near), before, "back as it was");

        let fd = near.try_clone().unwrap();
        let unwound = panic::catch_unwind(AssertUnwindSafe(move || {
            let _held = Held::enter(fd).unwrap();
            panic!("a panic while the terminal is held");
        }));
        assert!(unwound.is_err());
        assert_eq!(modes(&near), before, "back as it was after the panic too");
    }
}
