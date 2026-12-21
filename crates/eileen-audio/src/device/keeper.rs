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

use super::feed::{Epoch, Feed, Home, Reason, Run, Trouble, lock};
use crate::stream::AudioError;

/// The wait after the second failure in a row. The first retry comes at once, since most losses
/// are a new default device that is already there.
const FIRST_WAIT: Duration = Duration::from_millis(250);

/// The longest wait between two tries: with no device at all, one short call each 4 s.
const LONGEST_WAIT: Duration = Duration::from_secs(4);

/// A stream that has run this long was a success: the next failure is again a first one.
const STEADY: Duration = Duration::from_secs(10);

/// A stream closed only because the default changed was no failure once it has run this long, so
/// the next opens at once; a default that changes faster than this waits as a failure does.
const SETTLED: Duration = Duration::from_secs(1);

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
    /// Whether a healthy stream has a buffer every period. A loopback has none while nothing
    /// plays, so its silence is not trouble.
    const STEADY_BUFFERS: bool = true;
    /// The component's callback for this direction.
    type Callback: Send + 'static;
    /// A running stream. Dropping it ends its callback for good and drops the feed.
    type Stream;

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

/// Time without a buffer, told from a count of buffers and the time of each look at it.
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
    /// The run's count of buffers when it opened, and the time.
    first: u64,
    at: Duration,
}

/// A start being served.
struct Job<H: Host> {
    run: Arc<Run>,
    home: Home<H::Callback>,
    open: Option<Open<H::Stream>>,
    /// Failures since a stream last ran steadily.
    failures: u32,
    retry_at: Duration,
    /// What the last failed open was logged with, so a device that stays away is logged once.
    logged: Option<String>,
}

impl<H: Host> Job<H> {
    /// Sets the next try after a failure.
    fn retry(&mut self, now: Duration) {
        self.retry_at = now.saturating_add(backoff(self.failures));
        self.failures = self.failures.saturating_add(1);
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

/// The device thread's state.
pub(super) struct Keeper<H: Host> {
    host: H,
    orders: Arc<Orders<H::Callback>>,
    clock: Arc<dyn Clock>,
    epoch: Arc<Epoch>,
    job: Option<Job<H>>,
}

impl<H: Host> Keeper<H> {
    pub(super) fn new(host: H, orders: Arc<Orders<H::Callback>>, clock: Arc<dyn Clock>) -> Self {
        Self { host, orders, clock, epoch: Arc::default(), job: None }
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
        let Some(reason) = trouble::<H>(open, &job.run, now) else {
            if now.saturating_sub(open.at) >= STEADY {
                job.failures = 0;
            }
            return Next::In(LOOK);
        };
        tracing::warn!(device = H::DEVICE, ?reason, "the audio device was lost");
        if reason == Reason::Changed && now.saturating_sub(open.at) >= SETTLED {
            job.failures = 0;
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
        self.job = Some(Job { run, home, open: None, failures: 0, retry_at: now, logged: None });
        Next::Again
    }

    /// Opens a stream for the job, or sets its next try.
    fn open(&mut self) {
        let Self { host, clock, epoch, job, .. } = self;
        let Some(job) = job.as_mut() else { return };
        let trouble = Arc::new(Trouble::new(thread::current()));
        let first = job.run.buffers();
        let opened = match Feed::take(&job.home, &job.run, epoch, &trouble) {
            Some(feed) => guarded(|| {
                let stream = host.open(feed)?;
                if job.run.is_stopped() {
                    return Ok(None);
                }
                H::play(&stream)?;
                Ok(Some(stream))
            })
            .unwrap_or_else(|| Err(failure("the audio library panicked"))),
            None => Err(failure("the last stream still holds the callback")),
        };
        // A device can take seconds to open.
        let at = now(&**clock);
        match opened {
            // Stopped while it opened, and closed again; the next step closes the run.
            Ok(None) => {}
            Ok(Some(stream)) => {
                job.open = Some(Open { stream, trouble, watch: Watch::new(first, at), first, at });
                job.logged = None;
                job.run.note_opened();
                tracing::info!(device = H::DEVICE, "the audio device is open");
            }
            Err(error) => {
                let error = match error {
                    AudioError::Io(source) => source.to_string(),
                    AudioError::NoDevice | AudioError::Unsupported(_) | AudioError::Setup(_) => {
                        error.to_string()
                    }
                };
                if job.logged.as_ref() != Some(&error) {
                    tracing::warn!(device = H::DEVICE, error, "the audio device did not open");
                    job.logged = Some(error);
                }
                job.failures = job.failures.max(1);
                job.retry(at);
            }
        }
    }
}

/// What is wrong with a running stream, if anything is.
fn trouble<H: Host>(open: &mut Open<H::Stream>, run: &Run, now: Duration) -> Option<Reason> {
    let reported = open.trouble.reason();
    if reported.is_some() || !H::STEADY_BUFFERS {
        return reported;
    }
    let buffers = run.buffers();
    let limit = if buffers == open.first { FIRST_BUFFER } else { QUIET };
    (open.watch.quiet(buffers, now) >= limit).then_some(Reason::Quiet)
}

fn failure(what: &'static str) -> AudioError {
    AudioError::Io(io::Error::other(what))
}

/// The clock's monotonic time.
pub(super) fn now(clock: &dyn Clock) -> Duration {
    Duration::from_nanos(clock.mono().0)
}
