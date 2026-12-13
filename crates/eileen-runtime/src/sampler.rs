//! The memory sampler (BUILD.md sections 2.5, 2.16 and 6.1, WP2 acceptance 12): one
//! `Input::Memory` every 5 s from the `SystemMemory` trait, carrying the effective
//! `memory.max_paging_kb_s`, the usual memory as `MachineEvent::Usual` (see `hours`), and the
//! machine-wide memory files that only a runtime reading real memory writes.
//!
//! The `auto` limit is `samples::auto_paging_limit` over the last 7 days of 30 s windows in the
//! machine-wide `paging-30s.jsonl` and the build guard's `buildguard.toml`, read at the first
//! sample and again once an hour. Both live under the machine root, never the data directory,
//! so a runtime with a fresh data directory still reports what this PC has learned.
//!
//! A sampler built with [`Reading::Real`] appends each sample to `memory-samples.jsonl`, each
//! 30 s window's average to `paging-30s.jsonl` and each hour's summary to `memory-hours.jsonl`,
//! through `eileen_buildguard::samples`, whose lock and newest-line rule keep a second runtime
//! on the PC from writing a window or an hour twice. Its windows and hours are stamped on a
//! grid, so the same rule never refuses its own. One built with [`Reading::Fake`] reads the
//! limit and the usual memory and writes nothing, not even the lock file, because a fake source
//! says nothing about this PC.
//!
//! Each sample, with its reads and writes, runs on the blocking pool, so a slow probe or a
//! busy lock never holds a runtime worker, and shutdown does not wait for it. A sample that
//! fails sends nothing, a limit read that fails is tried again at the next sample, and a write
//! that fails is logged: the core still gets every reading the source gives. A read of the
//! usual memory that fails is tried again at the next sample, and a usual memory the input queue
//! refuses goes again with the next sample.

use std::fmt;
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use eileen_buildguard::clock::RealClock;
use eileen_buildguard::samples::{
    self, DEFAULT_PAGING_LIMIT_KB_S, PagingWindow, Sample, Source, Store, USUAL_DAYS, Usual, WINDOW,
};
use eileen_contracts::config::AutoOr;
use eileen_contracts::core_io::{EffectFamily, Input, MachineEvent};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime};
use eileen_contracts::jobs::MemoryPressure;
use eileen_contracts::machine::UsualMemory;
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, ShutdownSignal};
use eileen_platform::SystemMemory;
use eileen_stdx::clock::Clock;
use tokio::task::{JoinError, JoinHandle};
use tokio::time::MissedTickBehavior;

use self::hours::{Closed, Hours, Kept, UsualDue};

mod hours;

/// The component's name, for logs.
pub const NAME: &str = "memory";
/// How often the sampler reads memory.
pub const EVERY: Duration = Duration::from_secs(5);
/// How often the `auto` paging limit is computed again.
pub const LIMIT_EVERY: Duration = Duration::from_hours(1);
/// How many days of paging windows the `auto` limit reads.
const LIMIT_DAYS: u32 = 7;

/// Whether the memory source reads this PC, which decides whether anything is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    /// The PC's own memory, through the shell's `SystemMemory`: every sample and window is
    /// appended to the machine-wide files.
    Real,
    /// A fake or scripted source: the limit is read, and nothing is written.
    Fake,
}

/// The memory sampler, a component that claims no effect family. The composition root builds
/// it with [`Reading::Real`] and `Store::machine()` around the shell's `SystemMemory`, and
/// with [`Reading::Fake`] around anything else.
pub struct MemorySampler {
    /// Where readings come from.
    pub memory: Arc<dyn SystemMemory>,
    /// Whether `memory` reads this PC.
    pub reading: Reading,
    /// The machine-wide files.
    pub machine: Store,
    /// `memory.max_paging_kb_s`.
    pub max_paging_kb_s: AutoOr<u32>,
    /// What the plan's own items hold now, MB (section 2.16: the spare's and the pooled
    /// sessions' working sets and the chosen speech models' resident sizes), kept current by
    /// whoever measures them and read at each sample for the hourly summaries.
    pub plan_items_mb: Arc<AtomicU32>,
    /// The time each sample and window is stamped with.
    pub clock: Arc<dyn Clock>,
}

impl fmt::Debug for MemorySampler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemorySampler")
            .field("reading", &self.reading)
            .field("machine", &self.machine)
            .field("max_paging_kb_s", &self.max_paging_kb_s)
            .field("plan_items_mb", &self.plan_items_mb)
            .finish_non_exhaustive()
    }
}

impl Component for MemorySampler {
    fn name(&self) -> &'static str {
        NAME
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[]
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(run(Sampling::new(*self), ctx))
    }
}

/// Samples every [`EVERY`] until shutdown, or until the runtime closes the effect source.
async fn run(mut sampling: Sampling, mut ctx: ComponentCtx) -> Result<(), ComponentError> {
    let mut tick = tokio::time::interval(EVERY);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut unsent: Option<UsualMemory> = None;
    loop {
        tokio::select! {
            biased;
            () = ctx.shutdown.wait() => return Ok(()),
            effect = ctx.effects.recv() => {
                if effect.is_none() {
                    return Ok(());
                }
                continue;
            }
            _ = tick.tick() => {}
        }
        let now = (sampling.setup.clock.mono(), sampling.setup.clock.wall());
        let mut step = eileen_rt::task::spawn_blocking("memory.sample", move || {
            let sampled = sampling.step(now.0, now.1);
            (sampling, sampled)
        });
        let Some(done) = finish(&mut step, &*ctx.shutdown).await else { return Ok(()) };
        let sampled;
        (sampling, sampled) = done.map_err(|_| ComponentError {
            component: NAME,
            message: "a memory sample did not finish".to_owned(),
        })?;
        let Some((pressure, usual)) = sampled else { continue };
        if let Err(full) = ctx.inputs.send(envelope(Input::Memory(pressure))) {
            tracing::debug!(%full, "a memory sample was dropped; the next one follows in 5 s");
        }
        // A newer usual memory replaces one the queue refused.
        let refused = unsent.take();
        if let Some(usual) = usual.or(refused) {
            let input = envelope(Input::Machine(MachineEvent::Usual(usual)));
            if let Err(full) = ctx.inputs.send(input) {
                tracing::debug!(%full, "the usual memory was dropped; it goes again in 5 s");
                unsent = Some(usual);
            }
        }
    }
}

/// An input for the driver to stamp.
fn envelope(body: Input) -> Envelope<Input> {
    Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body }
}

/// Waits for one sample, warning once when it runs past a period. `None` at shutdown, which
/// leaves the sample to end on the blocking pool by itself.
async fn finish<T>(
    step: &mut JoinHandle<T>,
    shutdown: &dyn ShutdownSignal,
) -> Option<Result<T, JoinError>> {
    let mut slow = pin!(tokio::time::sleep(EVERY));
    let mut warned = false;
    loop {
        tokio::select! {
            biased;
            () = shutdown.wait() => return None,
            done = &mut *step => return Some(done),
            () = &mut slow, if !warned => {
                tracing::warn!("a memory sample has taken 5 s; the next one waits for it");
                warned = true;
            }
        }
    }
}

/// The sampler's state between samples, moved to the blocking pool for each one.
struct Sampling {
    setup: MemorySampler,
    limit_kb_s: u32,
    limit_due: Option<MonoTime>,
    window: Window,
    hours: Hours,
    /// The file's usual memory, as last read.
    file_usual: Option<Usual>,
    /// Whether the file's usual memory is owed a read: at the first reading, after each hour,
    /// and after a read that failed.
    usual_unread: bool,
    readings: Trouble,
    limits: Trouble,
    usuals: Trouble,
    files: Trouble,
    hours_file: Trouble,
}

impl Sampling {
    fn new(setup: MemorySampler) -> Self {
        let limit_kb_s = match setup.max_paging_kb_s {
            AutoOr::Value(kb_s) => kb_s,
            AutoOr::Auto => DEFAULT_PAGING_LIMIT_KB_S,
        };
        Self {
            setup,
            limit_kb_s,
            limit_due: None,
            window: Window::default(),
            hours: Hours::default(),
            file_usual: None,
            usual_unread: false,
            readings: Trouble::new("memory sample"),
            limits: Trouble::new("auto paging limit"),
            usuals: Trouble::new("usual memory"),
            files: Trouble::new("machine-wide memory files"),
            hours_file: Trouble::new("hourly memory summaries"),
        }
    }

    /// One sample at `mono` and `wall`: the reading with the effective limit and the usual
    /// memory when it is due, or `None` when the source failed.
    fn step(
        &mut self,
        mono: MonoTime,
        wall: WallTime,
    ) -> Option<(MemoryPressure, Option<UsualMemory>)> {
        let at_ms = u64::try_from(wall.0 / 1_000).unwrap_or(0);
        if self.limit_due.is_none_or(|due| mono >= due) && self.refresh_limit(at_ms) {
            self.limit_due = Some(MonoTime(mono.0.saturating_add(nanos(LIMIT_EVERY))));
        }
        let sampled = self.setup.memory.sample();
        let mut pressure = self.readings.check(sampled)?;
        pressure.paging_limit_kb_s = self.limit_kb_s;
        let real = self.setup.reading == Reading::Real;
        let slot_held = real && self.setup.machine.slot_held();
        if real {
            self.record(&pressure, mono, at_ms, slot_held);
        }
        let kept = Kept {
            available_mb: pressure.available_mb,
            headroom_mb: pressure.commit_headroom_mb,
            paging_kb_s: pressure.paging_kb_s,
            plan_items_mb: self.setup.plan_items_mb.load(Ordering::Relaxed),
            slot_held,
        };
        let closed = self.hours.add(mono, at_ms, kept);
        let usual = self.close_hour(closed, at_ms);
        Some((pressure, usual))
    }

    /// Appends the hour a reading closed, for real memory, and returns the usual memory when
    /// it is due: the file's once it has enough hours, else the first minute's. It is due at
    /// the first reading, when the first minute ends unless the file gave one, after each hour,
    /// and when a read tried again after a failure finds a different one.
    fn close_hour(&mut self, closed: Closed, at_ms: u64) -> Option<UsualMemory> {
        let mut now_ms = at_ms;
        if let Some(hour) = closed.hour {
            // A reading just before the grid end stamps the hour a moment ahead of the clock.
            now_ms = now_ms.max(hour.at_ms);
            if self.setup.reading == Reading::Real {
                let written = self.setup.machine.append_hour(&hour, &RealClock).map(|written| {
                    if !written {
                        tracing::debug!(at_ms = hour.at_ms, "another runtime wrote this hour");
                    }
                });
                self.hours_file.check(written);
            }
        }
        if matches!(closed.usual, Some(UsualDue::Start | UsualDue::Hour)) {
            self.usual_unread = true;
        }
        let before = self.file_usual;
        if self.usual_unread {
            let read = self.setup.machine.usual_at(now_ms, USUAL_DAYS);
            if let Some(usual) = self.usuals.check(read) {
                self.file_usual = usual;
                self.usual_unread = false;
            }
        }
        let due = match closed.usual {
            Some(UsualDue::Start | UsualDue::Hour) => true,
            Some(UsualDue::FirstMinute) => self.file_usual.is_none(),
            None => self.file_usual != before,
        };
        if !due {
            return None;
        }
        self.file_usual.map(hours::usual_memory).or(self.hours.fallback)
    }

    /// For `auto`, the limit the machine-wide windows and the baseline give now. False when
    /// they could not be read, which keeps the limit it had.
    fn refresh_limit(&mut self, now_ms: u64) -> bool {
        if matches!(self.setup.max_paging_kb_s, AutoOr::Value(_)) {
            return true;
        }
        let machine = &self.setup.machine;
        let read = machine
            .paging_windows_at(now_ms, LIMIT_DAYS)
            .and_then(|windows| Ok((windows, machine.baseline()?)));
        let Some((windows, baseline)) = self.limits.check(read) else { return false };
        let limit = samples::auto_paging_limit(&windows, baseline.as_ref());
        if limit.kb_s != self.limit_kb_s {
            tracing::info!(
                kb_s = limit.kb_s,
                source = ?limit.source,
                "the auto paging limit changed",
            );
        }
        self.limit_kb_s = limit.kb_s;
        true
    }

    /// Appends the sample, and the window it closes, to the machine-wide files. The first
    /// reading only starts the grid (see [`Window`]): a guard command that decides from the
    /// shared samples would take its rate for a quiet moment.
    fn record(&mut self, pressure: &MemoryPressure, mono: MonoTime, at_ms: u64, slot_held: bool) {
        let machine = &self.setup.machine;
        let first = self.window.origin.is_none();
        let closed = self.window.add(mono, at_ms, pressure.paging_kb_s, slot_held);
        if first {
            return;
        }
        let sample = Sample {
            at_ms,
            avail_mb: pressure.available_mb,
            headroom_mb: pressure.commit_headroom_mb,
            paging_kb_s: pressure.paging_kb_s,
            slot_held,
            src: Source::Runtime,
        };
        let appended = machine.append(&sample, &RealClock);
        let windowed = match closed {
            Some(window) => machine.append_paging(&window, &RealClock).map(|written| {
                if !written {
                    tracing::debug!(at_ms = window.at_ms, "another runtime wrote this window");
                }
            }),
            None => Ok(()),
        };
        self.files.check(appended.and(windowed));
    }
}

/// The 30 s window being averaged. Windows end on a 30 s grid from the first sample, which
/// starts the grid without joining a window: its rate covers the moment the source was opened,
/// which Linux reads as no paging at all. A window is stamped with its grid end rather than
/// the time of the sample that closed it, so one runtime's windows are always whole multiples
/// of 30 s apart, which the newest-line rule of `append_paging` accepts.
#[derive(Debug, Default)]
struct Window {
    /// The first sample's monotonic time and wall time in ms.
    origin: Option<(MonoTime, u64)>,
    /// The grid index of the end of the window being filled.
    next: u64,
    sum_kb_s: u64,
    samples: u64,
    slot_held: bool,
}

impl Window {
    /// Adds one sample, and returns the window it closes, if any. A sample up to half a period
    /// before a grid end closes that window, since ticks drift by a few ms either way; one that
    /// comes after a gap closes the window being filled at the last grid end it reached.
    fn add(
        &mut self,
        mono: MonoTime,
        at_ms: u64,
        paging_kb_s: u32,
        slot_held: bool,
    ) -> Option<PagingWindow> {
        let Some((origin, origin_ms)) = self.origin else {
            *self = Self { origin: Some((mono, at_ms)), next: 1, ..Self::default() };
            return None;
        };
        self.sum_kb_s = self.sum_kb_s.saturating_add(u64::from(paging_kb_s));
        self.samples = self.samples.saturating_add(1);
        self.slot_held |= slot_held;
        let since = mono.0.saturating_sub(origin.0).saturating_add(nanos(EVERY) / 2);
        let reached = since / nanos(WINDOW).max(1);
        if reached < self.next {
            return None;
        }
        let average = self.sum_kb_s.saturating_add(self.samples / 2) / self.samples.max(1);
        let window_ms = u64::try_from(WINDOW.as_millis()).unwrap_or(u64::MAX);
        let closed = PagingWindow {
            at_ms: origin_ms.saturating_add(reached.saturating_mul(window_ms)),
            paging_kb_s: u32::try_from(average).unwrap_or(u32::MAX),
            slot_held: self.slot_held,
            src: Source::Runtime,
        };
        *self = Self { origin: self.origin, next: reached.saturating_add(1), ..Self::default() };
        Some(closed)
    }
}

/// Logs the first failure of a kind as a warning, repeats at debug, and says when it clears,
/// so a full disk or a broken counter does not write a warning every 5 s.
#[derive(Debug)]
struct Trouble {
    what: &'static str,
    failing: bool,
}

impl Trouble {
    const fn new(what: &'static str) -> Self {
        Self { what, failing: false }
    }

    fn check<T, E: fmt::Display>(&mut self, result: Result<T, E>) -> Option<T> {
        match result {
            Ok(value) => {
                if self.failing {
                    tracing::info!(what = self.what, "working again");
                }
                self.failing = false;
                Some(value)
            }
            Err(error) if self.failing => {
                tracing::debug!(what = self.what, %error, "still failing");
                None
            }
            Err(error) => {
                tracing::warn!(what = self.what, %error, "failed; retrying every 5 s");
                self.failing = true;
                None
            }
        }
    }
}

/// Saturating nanoseconds of a duration.
fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
