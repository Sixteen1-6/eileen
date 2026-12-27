//! The HUD process's loop (BUILD.md sections 2.1 and 2.9): the core's state lines come in on one
//! pipe, the two windows show them, and the clicks that count go out on another.
//!
//! The thread the windows live on does everything but the pipes. A read waits for as long as the
//! core has nothing to say, and a write for as long as it is busy, so each pipe has a thread of its
//! own and a short queue to it:
//!
//! - **State lines** are taken in order, up to [`STATES`] at once, before a frame is drawn or a
//!   click is judged: a click has to know what the core said since (see [`crate::session`]). A HUD
//!   that falls behind lets the queue fill, and then the pipe. There may then be more than it took,
//!   so a click sends something only if that works at once, and turns no page.
//! - **Clicks** wait for the core, and one that finds the queue full is lost. The core has then
//!   read none of the last [`CLICKS`], and one that it took much later could surprise the user.
//!   Which ways the pages turn goes out on the same queue, and is not lost: the core hears the last
//!   of it once there is room.
//! - **An answer** follows each state that has a number, on the same queue, once the windows show
//!   it or as much of it as they can, and after whatever else there is to tell. Windows that hang
//!   give none, by which the core knows that it has to start another HUD. Of the states that came
//!   at once only the last is answered, and an answer that found no room comes later.
//!
//! The process ends when the core closes one of the pipes, and also when the windows can no longer
//! wait or have failed to draw [`TRIES`] times in a row, over some seconds. The core then starts
//! another, which gets the whole state again. A frame that the surface has no way to draw ends
//! nothing, since another process could not draw it either.
//!
//! Windows that hang see none of that. The core ends such a process, but a core that crashed does
//! not, and the last picture would stay on the screen. So the thread that read the core's lines
//! gives the windows three seconds after the last one, and then has the process end. It starts
//! before the windows are made, since they can hang there too.
//!
//! While a frame cannot be drawn, the bypass mode's bar shows without the rest if that mode is on.
//! Nothing in it is something that a surface could have no way to draw, so when the bar fails too
//! it is the windows that fail, whatever they answer.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::mem;
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError, sync_channel,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eileen_platform::PlatformError;
use eileen_platform::hud::{HudClick, HudEvent, HudSurface, HudWaker, Point, TextMeasure};
use eileen_stdx::clock::Clock;
use eileen_stdx::num::saturating_u64_from_usize;
use eileen_stdx::thread::spawn_named;
use eileen_trace::names;

use crate::protocol::{MAX_LINE_BYTES, encode_took};
use crate::session::{Click, Session};

/// The most state lines that wait for the HUD. One that hangs gets a line a second until the core
/// ends it: after ten seconds, or thirty when it has not shown a state yet. If those filled this, the
/// thread that reads them could not see that the core is gone.
pub const STATES: usize = 64;

/// The most clicks that wait for the core.
pub const CLICKS: usize = 16;

/// The drawings that fail in a row before the process gives up on its windows. Those within a second
/// of one that counted do not count, or a core that says much would leave the windows no time.
pub const TRIES: u32 = 5;

/// How long after a drawing that failed the next one comes, when nothing happens before, and as
/// long after the core had no room for a line that it has to hear.
const RETRY: Duration = Duration::from_secs(1);

/// The longest wait while the frame has a time in it that goes on. A wait does not count the time in
/// which the computer slept, and the user can set the clock that the frame goes by.
const LOOKS: Duration = Duration::from_secs(10);

/// How long the windows have to go after the core has closed its pipe. A core that is still there
/// ends the process a second before that.
const LEAVES_WITHIN: Duration = Duration::from_secs(3);

/// Why the HUD process ended, other than the core closing a pipe.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// The windows cannot be made, or no longer be drawn or waited on.
    #[error("the HUD's windows failed: {0}")]
    Surface(#[from] PlatformError),
    /// The thread of a pipe did not start.
    #[error("a thread for the core's pipe did not start: {0}")]
    Thread(io::Error),
}

/// Runs the HUD on the surface that `make` makes on this thread, with state lines from `from_core`
/// and the clicks that count to `to_core`, until the core closes one of the two.
///
/// `hung` is called on another thread when the core has closed its pipe and the windows hang, be it
/// while they are made. It has to end the process, since this never returns then.
///
/// # Errors
///
/// [`RunError`], after which the windows are of no more use.
pub fn run<S: HudSurface>(
    make: impl FnOnce() -> Result<S, PlatformError>,
    from_core: impl Read + Send + 'static,
    to_core: impl Write + Send + 'static,
    clock: &dyn Clock,
    hung: impl FnOnce() + Send + 'static,
) -> Result<(), RunError> {
    run_and_leave_within(LEAVES_WITHIN, make, from_core, to_core, clock, hung)
}

/// [`run`], for windows that have `within` to go once the core has closed its pipe.
fn run_and_leave_within<S: HudSurface>(
    within: Duration,
    make: impl FnOnce() -> Result<S, PlatformError>,
    from_core: impl Read + Send + 'static,
    to_core: impl Write + Send + 'static,
    clock: &dyn Clock,
    hung: impl FnOnce() + Send + 'static,
) -> Result<(), RunError> {
    // Dropped after the windows, which could also hang as they go.
    let (_here, gone) = sync_channel::<()>(0);
    let (state, states) = sync_channel(STATES);
    let (to_write, clicks) = sync_channel(CLICKS);
    let windows = Arc::new(Windows::default());
    let wakes = Arc::clone(&windows);
    spawn_named("hud-from-core", move || {
        read_states(from_core, state, &|| wakes.wake());
        if gone.recv_timeout(within) == Err(RecvTimeoutError::Timeout) {
            hung();
        }
    })
    .map_err(RunError::Thread)?;
    let surface = make()?;
    windows.are_there(surface.waker());
    let unheard = Arc::new(AtomicBool::new(false));
    let (ends, wake) = (Arc::clone(&unheard), surface.waker());
    spawn_named("hud-to-core", move || {
        write_lines(to_core, &clicks);
        // From here on no button of the HUD does anything.
        ends.store(true, Ordering::Release);
        wake();
    })
    .map_err(RunError::Thread)?;
    let mut hud = Hud::new(surface, states, to_write, clock);
    while !unheard.load(Ordering::Acquire) && hud.turn()?.is_continue() {}
    Ok(())
}

/// Wakes the windows for what the core says, once they are there. Before that nobody can be woken,
/// nor has to be: the HUD looks for what came before it waits for the first time. The lock sees to it
/// that a line that found no waker is there for that look.
#[derive(Default)]
struct Windows(Mutex<Option<HudWaker>>);

impl Windows {
    fn are_there(&self, waker: HudWaker) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }

    fn wake(&self) {
        let waker = self.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(wake) = waker {
            wake();
        }
    }
}

/// The HUD between two events.
struct Hud<'a, S> {
    surface: S,
    session: Session<Rc<dyn TextMeasure>>,
    states: Receiver<Vec<u8>>,
    clicks: SyncSender<Vec<u8>>,
    clock: &'a dyn Clock,
    /// Which ways the pages turn, while the core had no room to hear it.
    untold: Option<Vec<u8>>,
    /// The number of the last state that had one, until the core was told that it shows.
    took: Option<u64>,
    /// Whether the last line was one that the HUD could not read.
    unread: bool,
    /// Whether the windows may be on the screen.
    up: bool,
    /// What the last drawing answered, if it failed.
    refused: Option<PlatformError>,
    /// The drawings that failed since the last one that did not, as far as they count.
    failed: u32,
    /// When the last of those did.
    failed_at: Option<Duration>,
}

/// The state lines that a look at the queue took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taken {
    /// All that waited.
    All,
    /// As many as the queue holds, so more may have come.
    Full,
    /// The last ones: the core closed its pipe.
    Last,
}

impl<'a, S: HudSurface> Hud<'a, S> {
    fn new(
        surface: S,
        states: Receiver<Vec<u8>>,
        clicks: SyncSender<Vec<u8>>,
        clock: &'a dyn Clock,
    ) -> Self {
        let mut session = Session::new(surface.screen(), surface.double_click(), surface.text());
        session.hide(surface.full_screen(), clock.wall());
        Self {
            surface,
            session,
            states,
            clicks,
            clock,
            untold: None,
            took: None,
            unread: false,
            up: false,
            refused: None,
            failed: 0,
            failed_at: None,
        }
    }

    /// Takes what the core said, shows it, and waits for one event. It breaks once the core has
    /// closed its pipe.
    fn turn(&mut self) -> Result<ControlFlow<()>, PlatformError> {
        let taken = self.take_states();
        if taken == Taken::Last {
            return Ok(ControlFlow::Break(()));
        }
        self.show()?;
        self.tell();
        let wait = if taken == Taken::Full { Some(Duration::ZERO) } else { self.next_change() };
        match self.surface.wait(wait)? {
            HudEvent::Click(click) => self.click(click),
            HudEvent::Screen(screen) => self.session.move_to(screen, self.clock.wall()),
            HudEvent::Moved => self.session.unsettle(),
            HudEvent::FullScreen(full) => self.session.hide(full, self.clock.wall()),
            HudEvent::Nothing => {}
        }
        Ok(ControlFlow::Continue(()))
    }

    /// Hands the session every state line that waits, or else the time.
    fn take_states(&mut self) -> Taken {
        let (at, now) = (since_start(self.clock), self.clock.wall());
        for nth in 0..STATES {
            match self.states.try_recv() {
                Ok(line) => {
                    let read = self.session.state_line(&line, at, now);
                    let unread = mem::replace(&mut self.unread, read.is_err());
                    match read {
                        Ok(seq) => self.took = seq.or(self.took),
                        // The core sends up to ten a second, and the next can fail like the first.
                        Err(error) if !unread => {
                            tracing::warn!(name: names::HUD_STATE_REFUSED, error = %error);
                        }
                        Err(_) => {}
                    }
                }
                Err(TryRecvError::Empty) => {
                    if nth == 0 {
                        self.session.tick(now);
                    }
                    return Taken::All;
                }
                Err(TryRecvError::Disconnected) => return Taken::Last,
            }
        }
        Taken::Full
    }

    /// Draws the frame when it is not on the screen yet, or takes the windows off the screen when
    /// there is none. After a drawing that failed they show the bypass mode's bar and nothing else,
    /// or go when that mode is off, because what they show may no longer be true.
    fn show(&mut self) -> Result<(), PlatformError> {
        let shows = self.session.shows();
        let Err(error) = self.draw() else {
            (self.refused, self.failed) = (None, 0);
            let up = mem::replace(&mut self.up, shows);
            return if up && !shows { self.surface.hide() } else { Ok(()) };
        };
        let left = self.session.leave_the_bar(self.clock.wall()).then(|| self.draw());
        // A frame that the surface has no way to draw says nothing about its windows.
        let counts =
            !matches!(error, PlatformError::Unavailable { .. }) || matches!(left, Some(Err(_)));
        let now = since_start(self.clock);
        if counts && self.failed_at.is_none_or(|last| now >= last.saturating_add(RETRY)) {
            (self.failed, self.failed_at) = (self.failed + 1, Some(now));
        }
        if self.failed == TRIES {
            return Err(error);
        }
        if self.refused.as_ref() != Some(&error) {
            tracing::warn!(name: names::HUD_UNDRAWN, error = %error);
        }
        (self.refused, self.up) = (Some(error), left == Some(Ok(())));
        if self.up { Ok(()) } else { self.surface.hide() }
    }

    /// Draws the frame when it is not on the screen yet.
    fn draw(&mut self) -> Result<(), PlatformError> {
        let Self { surface, session, clock, .. } = self;
        session.draw(|frame| surface.draw(frame).map(|()| since_start(*clock)))
    }

    /// Tells the core which ways the pages turn when that has changed, and then which state shows.
    /// What it has no room to hear it is told later. Only the last of each counts, so an older one
    /// never follows.
    fn tell(&mut self) {
        let untold = self.untold.take();
        if let Some(line) = self.session.pages_line().or(untold)
            && let Err(TrySendError::Full(line)) = self.clicks.try_send(line)
        {
            self.untold = Some(line);
            return;
        }
        if let Some(seq) = self.took.take()
            && let Ok(line) = encode_took(seq)
            && let Err(TrySendError::Full(_)) = self.clicks.try_send(line)
        {
            self.took = Some(seq);
        }
    }

    /// How long the HUD may wait: until its frame changes by itself, or there is something to try
    /// again.
    fn next_change(&self) -> Option<Duration> {
        let change = self.session.changes_in(self.clock.wall()).map(|change| change.min(LOOKS));
        let again = self.refused.is_some() || self.untold.is_some() || self.took.is_some();
        change.into_iter().chain(again.then_some(RETRY)).min()
    }

    fn click(&mut self, click: HudClick) {
        let at = since_start(self.clock).saturating_sub(click.age);
        // Only what the core has said by now can tell whether the click still means the same.
        if self.take_states() == Taken::Full {
            self.session.unsettle();
        }
        let (Point { x, y }, now) = (click.at, self.clock.wall());
        match self.session.click(x, y, click.physical, at, now) {
            Click::Send(line) => {
                if self.clicks.try_send(line).is_err() {
                    tracing::warn!(name: names::HUD_CLICK_LOST, error = "the core reads none");
                }
            }
            Click::Refused(error) => {
                tracing::warn!(name: names::HUD_CLICK_LOST, error = %error);
            }
            // The next turn draws the page.
            Click::Turned | Click::Nothing | Click::Held => {}
        }
    }
}

/// The HUD's clock: the time since the process started.
fn since_start(clock: &dyn Clock) -> Duration {
    Duration::from_nanos(clock.mono().0)
}

/// Hands on the core's lines until there are no more, and then has the HUD see that.
fn read_states(from: impl Read, states: SyncSender<Vec<u8>>, wake: &dyn Fn()) {
    if let Err(error) = read_lines(from, &states, wake) {
        tracing::warn!(name: names::HUD_PIPE_BROKEN, error = %error);
    }
    // It sees the end of the lines only once it wakes.
    drop(states);
    wake();
}

/// Hands on each of the core's lines and wakes the HUD for it, until the core closes the pipe or
/// the HUD is gone. A line that is too long is handed on as far as the protocol needs to see that
/// it is, so the HUD holds no more of it.
fn read_lines(from: impl Read, states: &SyncSender<Vec<u8>>, wake: &dyn Fn()) -> io::Result<()> {
    let mut from = BufReader::new(from);
    // The longest line with its ending. One that is cut here has no ending, so it is too long yet.
    let most = saturating_u64_from_usize(MAX_LINE_BYTES).saturating_add(2);
    loop {
        let mut line = Vec::new();
        if from.by_ref().take(most).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let whole = line.ends_with(b"\n");
        if states.send(line).is_err() {
            return Ok(());
        }
        wake();
        if !whole {
            from.skip_until(b'\n')?;
        }
    }
}

/// Writes each click's line to the core as it comes, until the HUD is gone or the core is.
fn write_lines(mut to: impl Write, clicks: &Receiver<Vec<u8>>) {
    for line in clicks {
        if let Err(error) = to.write_all(&line).and_then(|()| to.flush()) {
            tracing::warn!(name: names::HUD_CLICK_LOST, error = %error);
            return;
        }
    }
}

#[cfg(test)]
mod tests;
