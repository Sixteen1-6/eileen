//! The device thread: it keeps one stream open on the default device for as long as the component
//! wants one, opens it again when the device changes, fails or goes quiet, and waits longer after
//! each failure, up to [`LONGEST_WAIT`].
//!
//! [`Keeper::step`] does one thing at a time and says when to come back, on a clock it is given,
//! so the tests drive it without a thread or a device. Every call into a device's library is made
//! from here, on the one thread, since such a call can block or panic: a panic is a failed open,
//! and a call that never returns holds up this thread alone, while the component still stops the
//! run (`Run::stop`) and sees that nothing plays (`DeviceStream::health`).

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use eileen_stdx::clock::Clock;

use super::BLANK_AFTER;
use super::feed::{Feed, Home, Reason, Run, Trouble, lock, now};
use crate::stream::{AudioError, Refusal};

/// The wait after a refused open, or after the second loss in a row. A first loss is made up at
/// once, since most are a new default device that is already there.
const FIRST_WAIT: Duration = Duration::from_millis(250);

/// The longest wait between two tries: with no device at all, one short call each 4 s.
const LONGEST_WAIT: Duration = Duration::from_secs(4);

/// A stream that has run this long was a success: the next loss is again a first one.
const STEADY: Duration = Duration::from_secs(10);

/// How often a running stream's buffers are looked at.
const LOOK: Duration = Duration::from_millis(500);

/// A device that gives or takes no buffer for this long has gone quiet: a hundred periods.
const QUIET: Duration = Duration::from_secs(1);

/// What a stream gets for its first buffer: a Bluetooth headset changes profile when its
/// microphone opens, and closing it part way would start that over.
const FIRST_BUFFER: Duration = Duration::from_secs(5);

/// A kind of default device, and how to open a stream on it. The device's library is behind this,
/// so everything else is the same code on every OS.
pub(super) trait Host: Clone + Send + 'static {
    /// What the logs call it. Never the endpoint's own name, which can hold the user's.
    const DEVICE: &'static str;
    /// The component's callback for this direction.
    type Callback: Send + 'static;
    /// A running stream. Dropping it ends its callback for good and drops the feed.
    type Stream;

    /// Why the system keeps the device from Eileen, if it does. Read before every open, so that a
    /// refused device stays closed, and again while a stream gives nothing but zeros. It never
    /// asks the user for anything.
    fn refusal(&mut self) -> Option<Refusal> {
        None
    }

    /// Opens a stream on the device that is the default now, without starting it. Its audio
    /// thread gives each buffer to `feed`, and its error callback reports to `feed.trouble()`.
    fn open(&mut self, feed: Feed<Self::Callback>) -> Result<Self::Stream, AudioError>;

    /// Starts an open stream. A separate step, since a device can take seconds to open and a
    /// mute in that time must leave the microphone unstarted.
    fn play(stream: &Self::Stream) -> Result<(), AudioError>;
}

/// A start the device thread is to serve.
pub(super) struct Order<C> {
    pub(super) run: Arc<Run>,
    pub(super) callback: C,
}

/// What the source or sink tells its device thread: at most one start waits, since a source or
/// sink runs one stream at a time.
pub(super) struct Orders<C>(Mutex<(Option<Order<C>>, bool)>);

impl<C> Default for Orders<C> {
    fn default() -> Self {
        Self(Mutex::new((None, false)))
    }
}

impl<C> Orders<C> {
    /// Asks for a start, in place of one that was stopped before it was served.
    pub(super) fn place(&self, order: Order<C>) {
        lock(&self.0).0 = Some(order);
    }

    /// The source or sink is gone: the device thread ends once its last run does.
    pub(super) fn end(&self) {
        lock(&self.0).1 = true;
    }
}

/// When the device thread comes back to [`Keeper::step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Next {
    /// Now: something was done, or a device call may have eaten a wake-up.
    Again,
    /// After this long, or when woken.
    In(Duration),
    /// When woken.
    Woken,
    /// Never.
    End,
}

/// Time without a buffer, told from a count of buffers and the time of each look at it. Time the
/// PC slept counts, since a stream opened after it is safer than one the driver has to revive.
#[derive(Debug, Clone, Copy)]
pub(super) struct Watch {
    seen: u64,
    since: Duration,
}

impl Watch {
    pub(super) const fn new(seen: u64, now: Duration) -> Self {
        Self { seen, since: now }
    }

    /// How long the count has stood still, as far as the looks can tell.
    pub(super) const fn quiet(&mut self, buffers: u64, now: Duration) -> Duration {
        if buffers != self.seen {
            *self = Self::new(buffers, now);
        }
        now.saturating_sub(self.since)
    }
}

/// A stream that runs.
struct Open<S> {
    stream: S,
    trouble: Arc<Trouble>,
    watch: Watch,
    /// The run's count of buffers when it opened, until one more is seen.
    first: Option<u64>,
    /// When it opened.
    at: Duration,
}

impl<S> Open<S> {
    /// What is wrong with it, if anything is.
    fn trouble(&mut self, buffers: u64, now: Duration) -> Option<Reason> {
        let limit = if self.first.is_some() { FIRST_BUFFER } else { QUIET };
        let quiet = self.watch.quiet(buffers, now) >= limit;
        self.trouble.reason().or_else(|| quiet.then_some(Reason::Quiet))
    }
}

/// A start being served.
struct Job<H: Host> {
    run: Arc<Run>,
    home: Home<H::Callback>,
    open: Option<Open<H::Stream>>,
    /// Failures in a row, which set the wait: refused opens and losses, without those from before
    /// a device that worked.
    failures: u32,
    /// Losses of devices that had given or taken a buffer, since one last ran steadily.
    losses: u32,
    retry_at: Duration,
    /// The trouble logged last, until a device gives or takes a buffer, so that one which stays
    /// away, or opens each time and does nothing, is logged once.
    logged: Option<String>,
}

impl<H: Host> Job<H> {
    /// Sets the next try after a failure.
    fn retry(&mut self, now: Duration) {
        self.retry_at = now.saturating_add(backoff(self.failures));
        self.failures = self.failures.saturating_add(1);
    }

    /// Notes `trouble` as logged, and says whether it was not yet.
    fn is_news(&mut self, trouble: &str) -> bool {
        let news = self.logged.as_deref() != Some(trouble);
        if news {
            self.logged = Some(trouble.to_owned());
        }
        news
    }

    /// Closes the stream, if one runs.
    fn close(&mut self) {
        let stream = self.open.take().map(|open| open.stream);
        if guarded(|| drop(stream)).is_none() {
            tracing::warn!(device = H::DEVICE, "closing the audio device panicked");
        }
    }
}

/// The wait before the next try after `failures` failures in a row.
fn backoff(failures: u32) -> Duration {
    let Some(doublings) = failures.checked_sub(1) else { return Duration::ZERO };
    FIRST_WAIT.saturating_mul(2_u32.saturating_pow(doublings)).min(LONGEST_WAIT)
}

/// Runs a call into the device's library, which may panic; `None` when it did.
fn guarded<T>(call: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(call)).ok()
}

/// [`Host::refusal`]. A library that panics over it has not refused anything.
fn refusal<H: Host>(host: &mut H) -> Option<Refusal> {
    guarded(|| host.refusal()).flatten()
}

/// The device thread's state.
pub(super) struct Keeper<H: Host> {
    host: H,
    orders: Arc<Orders<H::Callback>>,
    clock: Arc<dyn Clock>,
    job: Option<Job<H>>,
}

impl<H: Host> Keeper<H> {
    pub(super) fn new(host: H, orders: Arc<Orders<H::Callback>>, clock: Arc<dyn Clock>) -> Self {
        Self { host, orders, clock, job: None }
    }

    /// The device thread's loop.
    pub(super) fn run(mut self) {
        loop {
            match self.step() {
                Next::Again => {}
                Next::In(wait) => thread::park_timeout(wait),
                Next::Woken => thread::park(),
                Next::End => return,
            }
        }
    }

    /// Does the next thing there is to do.
    pub(super) fn step(&mut self) -> Next {
        let now = now(&*self.clock);
        let Some(job) = self.job.as_mut() else { return self.next_order(now) };
        if job.run.is_stopped() {
            job.close();
            // The callback goes with the job, before the component hears the run is closed.
            if let Some(Job { run, home, .. }) = self.job.take() {
                drop(home);
                run.close();
            }
            return Next::Again;
        }
        let Some(open) = job.open.as_mut() else {
            let wait = job.retry_at.saturating_sub(now);
            if !wait.is_zero() {
                return Next::In(wait);
            }
            self.open();
            return Next::Again;
        };
        let buffers = job.run.buffers();
        if open.first.take_if(|first| *first != buffers).is_some() {
            job.logged = None;
            tracing::info!(device = H::DEVICE, "the audio device is open");
        }
        let trouble = open.trouble(buffers, now).or_else(|| {
            // Some systems take a device away by sending zeros in its place.
            let blank = job.run.blank() >= BLANK_AFTER;
            (blank && refusal(&mut self.host).is_some()).then_some(Reason::Refused)
        });
        let Some(reason) = trouble else {
            if now.saturating_sub(open.at) >= STEADY {
                job.losses = 0;
            }
            return Next::In(LOOK);
        };
        if open.first.is_none() {
            // It worked, so the opens before it that gave nothing say nothing of the next.
            job.failures = job.losses;
            job.losses = job.losses.saturating_add(1);
        }
        let reason = format!("{reason:?}");
        if job.is_news(&reason) {
            tracing::warn!(device = H::DEVICE, reason, "the audio device was lost");
        }
        job.close();
        job.retry(now);
        Next::Again
    }

    fn next_order(&mut self, now: Duration) -> Next {
        let mut orders = lock(&self.orders.0);
        let Some(Order { run, callback }) = orders.0.take() else {
            return if orders.1 { Next::End } else { Next::Woken };
        };
        drop(orders);
        let home = Arc::new(Mutex::new(Some(callback)));
        self.job = Some(Job {
            run,
            home,
            open: None,
            failures: 0,
            losses: 0,
            retry_at: now,
            logged: None,
        });
        Next::Again
    }

    /// Opens a stream for the job, or sets its next try.
    fn open(&mut self) {
        let Self { host, clock, job, .. } = self;
        let Some(job) = job.as_mut() else { return };
        let trouble = Arc::new(Trouble::new(thread::current()));
        let first = job.run.buffers();
        let refusal = refusal(host);
        job.run.refuse(refusal);
        let feed = Feed::take(&job.home, &job.run, clock, &trouble);
        let opened = match (refusal, feed) {
            (Some(refusal), _) => Err(AudioError::Io(io::Error::other(refusal))),
            (None, Some(feed)) => guarded(|| {
                let stream = host.open(feed)?;
                if job.run.is_stopped() {
                    return Ok(None);
                }
                H::play(&stream)?;
                Ok(Some(stream))
            })
            .unwrap_or_else(|| Err(failure("the audio library panicked"))),
            (None, None) => Err(failure("the last stream still holds the callback")),
        };
        // A device can take seconds to open.
        let at = now(&**clock);
        match opened {
            // Stopped while it opened, and closed again; the next step closes the run.
            Ok(None) => {}
            Ok(Some(stream)) => {
                let (watch, first) = (Watch::new(first, at), Some(first));
                job.open = Some(Open { stream, trouble, watch, first, at });
            }
            Err(error) => {
                let error = match error {
                    AudioError::Io(source) => source.to_string(),
                    AudioError::NoDevice | AudioError::Unsupported(_) | AudioError::Setup(_) => {
                        error.to_string()
                    }
                };
                if job.is_news(&error) {
                    tracing::warn!(device = H::DEVICE, error, "the audio device did not open");
                }
                job.failures = job.failures.max(1);
                job.retry(at);
            }
        }
    }
}

fn failure(what: &'static str) -> AudioError {
    AudioError::Io(io::Error::other(what))
}
