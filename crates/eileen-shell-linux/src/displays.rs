//! [`DisplayChanges`]: the display count's changes, the `Displays` half of `MachineProbe::watch`
//! (the `machine_changes` module). The count is the facts' own (`monitors::count_monitors`), so
//! the facts read after a change give what it changed to.
//!
//! - The kernel announces a change of a DRM device, a monitor plugged in or out or a connector
//!   added or removed (a dock's `DisplayPort` hub adds one for each screen), with a uevent whose
//!   `SUBSYSTEM` is `drm`, sent to the `NETLINK_KOBJECT_UEVENT` socket's multicast group 1. Each
//!   watch opens a socket of its own there ([`Uevents::listen`]), starts its reader, a named
//!   thread that waits on it (the `reader` module), counts once before `watch` returns, and is
//!   compared with that count from then on, so no change falls between the two.
//! - A message counts only when the kernel sent it, from port id 0, which no process's socket
//!   has, and only when the `uevent` module's parser reads it. Only a process with
//!   `CAP_NET_ADMIN` may send to a uevent socket at all, by its port id or to the group (an
//!   unprivileged send is `EPERM`), as udev's daemon does to its own group, 2.
//! - A burst of uevents, as one plug or one dock brings, is one count: [`SETTLE`] after its last
//!   uevent, or [`SETTLE_MAX`] after its first while they keep coming, and only a count that
//!   differs from the one before is a change. A socket that overflowed (the kernel dropped
//!   messages, `ENOBUFS`) counts again as a uevent does, since a drm one may be among those lost.
//! - Each count reads sysfs on a named thread of its own (the bridge's rule for a job that reads
//!   files), one at a time, within [`DEFAULT_DEADLINE`]; a drm uevent heard meanwhile starts a
//!   burst once it answers or is given up at its deadline.
//! - The stream runs on the bridge's thread as the power half does, and its reader and its
//!   socket close when it drops with the watch's `Subscription`.
//!
//! # Traps
//!
//! - It does not see a monitor turned on or off in the display settings, which changes no
//!   connector's status and is announced by no uevent; the facts count it as connected (the
//!   `monitors` module).
//! - Where the socket cannot be opened (a seccomp or `AppArmor` profile that refuses netlink, as
//!   a strict snap's does) the watch has no display half, which [`Uevents::listen`] logs once. In
//!   a network namespace of its own (most containers, a Flatpak without network access) the
//!   socket opens and hears nothing: the kernel sends these uevents to the host's namespace.
//!   WSL2's kernel lists no display connector at all.
//! - Each watch keeps a thread, its reader, for as long as it lives. A count that a hung read
//!   holds is given up at its deadline, which the first such count logs, and keeps its own
//!   thread: until it returns no other count starts, so a uevent heard meanwhile changes nothing,
//!   and the first after it counts again. The power half goes on.

use std::fmt;
use std::future::Future;
use std::io;
use std::os::fd::OwnedFd;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use eileen_dbus_linux::bounded::OneRead;
use eileen_dbus_linux::{DEFAULT_DEADLINE, Stream};
use tokio::sync::oneshot;
use tokio::time::{Instant, Sleep};

use reader::{Reader, kernel_socket};

mod reader;

/// How long a burst of drm uevents is quiet before its count.
pub(crate) const SETTLE: Duration = Duration::from_millis(250);
/// The longest a burst holds its count back, from its first uevent.
pub(crate) const SETTLE_MAX: Duration = Duration::from_secs(2);
/// The most news of the reader one poll takes before it yields.
const TAKES: usize = 8;
/// The name of the threads the counts run on, within Linux's 15 bytes.
const THREAD: &str = "eileen-displays";
/// What the first count past its deadline names.
const COUNT: &str = "the display count";

/// Counts the displays: the facts' count under the probe's root, or a test's stand-in.
pub(crate) type Count = Arc<dyn Fn() -> u8 + Send + Sync>;
/// Opens a socket of uevents in place of the kernel's: a test's.
pub(crate) type OpenUevents = dyn Fn() -> io::Result<OwnedFd> + Send + Sync;

/// Where each watch hears its uevents: the kernel's socket, or those a test's `open` gives.
pub(crate) struct Uevents {
    given: Option<Arc<OpenUevents>>,
    /// The first counts, one at a time.
    counts: OneRead,
    /// Whether a watch has logged why it reports no display changes, which only the first does.
    logged: AtomicBool,
}

/// A watch's display half before it runs: its reader, its count, and the count it starts from.
pub(crate) struct Listening {
    reader: Reader,
    count: Count,
    first: u8,
}

impl Uevents {
    /// The kernel's.
    pub(crate) fn kernel() -> Self {
        Self::from(None)
    }

    /// Those that `open` gives, one for each watch, each message on one counting as the
    /// kernel's.
    pub(crate) fn given(open: Arc<OpenUevents>) -> Self {
        Self::from(Some(open))
    }

    fn from(given: Option<Arc<OpenUevents>>) -> Self {
        Self { given, counts: OneRead::new(THREAD), logged: AtomicBool::new(false) }
    }

    /// Opens a socket for one watch and starts its reader, then counts once within
    /// [`DEFAULT_DEADLINE`]. `None` when one of them fails, which the first such watch logs with
    /// the reason; the watch then reports its power changes alone.
    pub(crate) fn listen(&self, count: Count) -> Option<Listening> {
        let opened = match &self.given {
            None => kernel_socket().map(|socket| (socket, true)),
            Some(open) => open().map(|socket| (socket, false)),
        };
        let reader = opened.and_then(|(socket, kernel)| reader::start(socket, kernel));
        let listening = reader.map_err(|error| error.to_string()).and_then(|reader| {
            let counting = Arc::clone(&count);
            let first = self.counts.within(COUNT, DEFAULT_DEADLINE, move || counting());
            let first = first.map_err(|error| error.to_string())?;
            Ok(Listening { reader, count, first })
        });
        listening.inspect_err(|reason| self.log(reason)).ok()
    }

    /// Logs why a watch has no display half, the first time only.
    fn log(&self, reason: &str) {
        if !self.logged.swap(true, Ordering::Relaxed) {
            tracing::warn!(%reason, "display changes are not reported: no uevent socket");
        }
    }
}

impl fmt::Debug for Uevents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Uevents").field("kernel", &self.given.is_none()).finish_non_exhaustive()
    }
}

/// The display count's changes, each the new count: a stream the caller drives inside a tokio
/// runtime, which spawns nothing there. It ends once its reader has (only a test's socket ends)
/// and its last count has answered.
pub(crate) struct DisplayChanges {
    /// The reader, until it ends; it stops once this drops.
    reader: Option<Reader>,
    count: Count,
    /// The count the last change came to, or the first.
    last: u8,
    /// The burst under way: when it began, and when its count starts.
    burst: Option<(Instant, Pin<Box<Sleep>>)>,
    /// The count under way, and its deadline.
    counting: Option<(oneshot::Receiver<u8>, Pin<Box<Sleep>>)>,
    /// Whether a drm uevent came during the count under way.
    again: bool,
    /// Whether a count's thread runs, which it clears as it returns, a count given up included.
    busy: Arc<AtomicBool>,
    /// Whether a count given up at its deadline has been logged, which only the first is.
    logged: bool,
}

/// Clears a count's busy flag when dropped: as the count returns, or panics.
struct Returns(Arc<AtomicBool>);

impl Drop for Returns {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl DisplayChanges {
    /// The changes of the count that `listening` makes, after each uevent its reader hears.
    pub(crate) fn new(listening: Listening) -> Self {
        Self {
            reader: Some(listening.reader),
            count: listening.count,
            last: listening.first,
            burst: None,
            counting: None,
            again: false,
            busy: Arc::new(AtomicBool::new(false)),
            logged: false,
        }
    }

    /// Whether the reader has heard a drm uevent since the last poll, taken until its channel is
    /// empty, so the task is woken for the next; once the reader has ended, it is dropped. At
    /// most [`TAKES`] news, then the task is woken to come back.
    fn poll_heard(&mut self, cx: &mut Context<'_>) -> bool {
        let mut heard = false;
        for _ in 0..TAKES {
            let Some(reader) = self.reader.as_mut() else { return heard };
            match reader.heard.poll_recv(cx) {
                Poll::Ready(Some(())) => heard = true,
                Poll::Ready(None) => self.reader = None,
                Poll::Pending => return heard,
            }
        }
        cx.waker().wake_by_ref();
        heard
    }

    /// Starts a burst, or extends the one under way.
    fn settle(&mut self) {
        let now = Instant::now();
        let began = self.burst.as_ref().map_or(now, |(began, _)| *began);
        let at = (now + SETTLE).min(began + SETTLE_MAX);
        match self.burst.as_mut() {
            Some((_, timer)) => timer.as_mut().reset(at),
            None => self.burst = Some((now, Box::pin(tokio::time::sleep_until(at)))),
        }
    }

    /// Starts a count on a thread of its own, answered within [`DEFAULT_DEADLINE`]. None starts
    /// while the thread of a count given up still runs, so a hung read keeps one thread; then,
    /// or if the thread does not start, the next uevent tries again.
    fn start_count(&mut self) {
        if self.busy.swap(true, Ordering::Acquire) {
            tracing::debug!("a display count given up still runs: this uevent is not counted");
            return;
        }
        let (answer, answered) = oneshot::channel();
        let (count, returns) = (Arc::clone(&self.count), Returns(Arc::clone(&self.busy)));
        let thread = eileen_stdx::thread::spawn_named(THREAD, move || {
            let counted = count();
            // Cleared before the answer, so the half that has it finds no count running.
            drop(returns);
            let _ignored = answer.send(counted);
        });
        match thread {
            // Detached: the count answers through `answered`, or no one waits for it.
            Ok(thread) => {
                drop(thread);
                let deadline = Box::pin(tokio::time::sleep(DEFAULT_DEADLINE.budget()));
                self.counting = Some((answered, deadline));
            }
            // The closure, and the flag's guard with it, dropped as the spawn failed.
            Err(error) => tracing::warn!(%error, "the display count's thread did not start"),
        }
    }

    /// The count under way's answer, pending while there is none; past its deadline it is given
    /// up with `None`, which the first such count logs. Either way a uevent heard during it
    /// starts a burst.
    fn poll_count(&mut self, cx: &mut Context<'_>) -> Poll<Option<u8>> {
        let Some((answered, deadline)) = self.counting.as_mut() else { return Poll::Pending };
        let answer = match Pin::new(answered).poll(cx) {
            // A count whose thread panicked gives none.
            Poll::Ready(answer) => answer.ok(),
            Poll::Pending if deadline.as_mut().poll(cx).is_ready() => {
                if !std::mem::replace(&mut self.logged, true) {
                    tracing::warn!(
                        deadline = ?DEFAULT_DEADLINE.budget(),
                        "a display count passed its deadline: no display change is reported \
                         until it returns"
                    );
                }
                None
            }
            Poll::Pending => return Poll::Pending,
        };
        self.counting = None;
        if std::mem::take(&mut self.again) {
            self.settle();
        }
        Poll::Ready(answer)
    }
}

impl Stream for DisplayChanges {
    type Item = u8;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<u8>> {
        let this = &mut *self;
        loop {
            if this.poll_heard(cx) {
                if this.counting.is_some() {
                    this.again = true;
                } else {
                    this.settle();
                }
            }
            if let Poll::Ready(answer) = this.poll_count(cx) {
                if let Some(count) = answer
                    && std::mem::replace(&mut this.last, count) != count
                {
                    return Poll::Ready(Some(count));
                }
                continue;
            }
            if let Some((_, timer)) = this.burst.as_mut()
                && timer.as_mut().poll(cx).is_ready()
            {
                this.burst = None;
                this.start_count();
                continue;
            }
            let ended = this.reader.is_none() && this.burst.is_none() && this.counting.is_none();
            return if ended { Poll::Ready(None) } else { Poll::Pending };
        }
    }
}

impl fmt::Debug for DisplayChanges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DisplayChanges")
            .field("last", &self.last)
            .field("listening", &self.reader.is_some())
            .field("settling", &self.burst.is_some())
            .field("counting", &self.counting.is_some())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
