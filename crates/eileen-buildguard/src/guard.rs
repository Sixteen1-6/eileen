//! Acquiring a build slot: the wait, the ticket, the re-check and exit code 75.
//!
//! [`acquire`] decides at once when the shared samples cover the last 30 s with one under
//! 10 s old; otherwise it samples every 5 s until they do. While a slot is refused it waits,
//! reporting the reason and the holders every 30 s, and after `wait_max` returns a
//! [`Refusal`] whose exit code is 75 ("no build slot; try again later"), so a background
//! agent can tell waiting from failing. Before each cargo invocation, [`Ticket::recheck`]
//! waits while memory is too tight and, after `recheck_wait_max`, releases the slot and
//! refuses the same way.
//!
//! Who goes first. On a 16 GB PC every waiting command tries again every 5 s and a new one
//! tries at once, so the one that happens to look first after a build ends gets the slot,
//! however long another has waited. On a computer with room ([`Capacity::roomy`]) the first
//! command refused because the slots are taken becomes next in line ([`slots::NEXT`]), and later
//! ones wait behind it, all of them looking every second. It keeps the place for want of a slot
//! alone, never while memory refuses it, and for at most [`NEXT_MAX`] at a time, so exclusive
//! work behind a long build, or a command somebody paused, does not hold the others up for
//! longer than that. It then lets the place go and asks for it again a second later, after the
//! others had their look: turns go round, and the one that looks first is next. A paused command
//! cannot let go, so nobody is next until it goes on or ends.

use std::fmt;
use std::path::Path;
use std::time::Duration;

use crate::admission::{
    Decision, Reason, Running, SAMPLE_EVERY_MS, Thresholds, View, cap_jobs, decide_exclusive,
    decide_second_build, decide_slot0, past_peak, recheck,
};
use crate::capacity::Capacity;
use crate::clock::{Clock, millis};
use crate::disk::MIN_FREE_DISK_GB;
use crate::memory::MemorySource;
use crate::samples::{Sample, Source, Store};
use crate::slots::{self, Held, Holder, Slot};

/// The exit code of a refused or abandoned slot.
pub const EXIT_NO_SLOT: i32 = 75;
/// Set in cargo's environment so a nested `cargo xtask` reuses the slot instead of
/// deadlocking: `<slots>:<jobs>:<holder pid>`, slots being `0` to `3`, or `0+1` for exclusive
/// work, however many slots it holds. The slots are the ones the build started with: a nested
/// command looks for the holder in all of them, since a build may move to a lower one.
pub const SLOT_HELD_ENV: &str = "EILEEN_BUILD_SLOT_HELD";
/// How long a refused command waits by default (`--wait-max`).
pub const DEFAULT_WAIT_MAX: Duration = Duration::from_mins(30);
/// How long a running build waits on its re-check by default (`--recheck-wait-max`).
pub const DEFAULT_RECHECK_WAIT_MAX: Duration = Duration::from_mins(20);
/// How often a running build re-checks.
pub const RECHECK_EVERY: Duration = Duration::from_secs(10);
/// How often a waiting command says why.
pub const REPORT_EVERY: Duration = Duration::from_secs(30);
/// How long a command that is next in line keeps later ones waiting behind it, at a time.
pub const NEXT_MAX: Duration = Duration::from_mins(2);
/// How often a command that waits only for a slot looks again on a computer with room, ms:
/// builds of a few seconds would otherwise spend as long waiting to notice a free slot.
const SLOT_EVERY_MS: u64 = 1_000;

/// What a guarded command asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The command, for the holder record (`cargo xtask test -p eileen-core`).
    pub command: String,
    /// The worktree, for the holder record.
    pub worktree: String,
    /// Every slot (release builds, speech models, soaks, benchmarks).
    pub exclusive: bool,
    /// How long to wait for a slot.
    pub wait_max: Duration,
    /// How long a running build waits on its re-check.
    pub recheck_wait_max: Duration,
}

impl Request {
    /// A request for one slot with the default waits.
    pub fn new(command: impl Into<String>, worktree: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            worktree: worktree.into(),
            exclusive: false,
            wait_max: DEFAULT_WAIT_MAX,
            recheck_wait_max: DEFAULT_RECHECK_WAIT_MAX,
        }
    }

    /// Asks for every slot.
    #[must_use]
    pub const fn exclusive(mut self) -> Self {
        self.exclusive = true;
        self
    }

    /// Sets `--wait-max`.
    #[must_use]
    pub const fn wait_max(mut self, wait: Duration) -> Self {
        self.wait_max = wait;
        self
    }

    /// Sets `--recheck-wait-max`.
    #[must_use]
    pub const fn recheck_wait_max(mut self, wait: Duration) -> Self {
        self.recheck_wait_max = wait;
        self
    }
}

/// No slot: the command exits with code 75.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The last reason.
    pub reason: Reason,
    /// Who held the slots.
    pub holders: Vec<Holder>,
    /// How long it waited.
    pub waited: Duration,
}

impl Refusal {
    /// 75: "no build slot; try again later".
    #[must_use]
    #[expect(
        clippy::unused_self,
        reason = "every refusal exits 75; callers ask the refusal, not a constant"
    )]
    pub const fn exit_code(&self) -> i32 {
        EXIT_NO_SLOT
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "no build slot; try again later ({}; waited {} s)",
            self.reason,
            self.waited.as_secs()
        )
    }
}

impl std::error::Error for Refusal {}

/// What a guarded command runs against: the machine files, memory, time, and where it says
/// why it waits.
pub struct Env<'a> {
    /// The machine-wide files.
    pub store: &'a Store,
    /// Where memory readings come from.
    pub memory: &'a mut dyn MemorySource,
    /// The clock the waits use.
    pub clock: &'a dyn Clock,
    /// Free disk on the worktree's volume, GB, when known.
    pub free_disk_gb: Option<u64>,
    /// The PC's logical processors, when known ([`crate::admission::logical_cores`]): no ticket
    /// gets more compile jobs than this (sections 2.16 and 6.1).
    pub logical_cores: Option<u32>,
    /// The value of `EILEEN_BUILD_SLOT_HELD` in this process's environment.
    pub slot_held: Option<String>,
    /// This process's id, for the holder record.
    pub pid: u32,
    /// Called with the reason and the holders while waiting, at most every 30 s.
    pub report: &'a mut dyn FnMut(&Reason, &[Holder]),
}

impl fmt::Debug for Env<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Env")
            .field("store", &self.store)
            .field("free_disk_gb", &self.free_disk_gb)
            .field("logical_cores", &self.logical_cores)
            .field("slot_held", &self.slot_held)
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

/// Which slots a ticket holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slots {
    /// One slot.
    Single(Slot),
    /// Every slot of this computer (exclusive work).
    Exclusive,
    /// None of its own: an outer `cargo xtask` holds them (`EILEEN_BUILD_SLOT_HELD`).
    Nested,
}

impl Slots {
    /// The slots part of `EILEEN_BUILD_SLOT_HELD` for slots this ticket holds itself; `None`
    /// for a nested ticket, which passes on the outer command's value unchanged. Exclusive work
    /// says `0+1` whatever it holds, which older guards understand too.
    fn field(self) -> Option<String> {
        match self {
            Self::Single(slot) => Some(slot.index().to_string()),
            Self::Exclusive => Some("0+1".to_owned()),
            Self::Nested => None,
        }
    }
}

/// An admitted build. Dropping it releases its slots.
#[derive(Debug)]
pub struct Ticket {
    held: Vec<Held>,
    slots: Slots,
    jobs: u32,
    pid: u32,
    nested_value: Option<String>,
    thresholds: Thresholds,
    recheck_wait_max: Duration,
    local: Vec<Sample>,
}

impl Ticket {
    /// The compile jobs cargo gets (`CARGO_BUILD_JOBS`).
    #[must_use]
    pub const fn jobs(&self) -> u32 {
        self.jobs
    }

    /// The slots held.
    #[must_use]
    pub const fn slots(&self) -> Slots {
        self.slots
    }

    /// The thresholds admission used.
    #[must_use]
    pub const fn thresholds(&self) -> Thresholds {
        self.thresholds
    }

    /// The variables every cargo invocation under this ticket gets.
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        let jobs = ("CARGO_BUILD_JOBS".to_owned(), self.jobs.to_string());
        let held = match (&self.nested_value, self.slots.field()) {
            (Some(outer), _) => outer.clone(),
            (None, Some(slots)) => format!("{slots}:{}:{}", self.jobs, self.pid),
            // A nested ticket always carries the outer value; without one there is none to pass.
            (None, None) => return vec![jobs],
        };
        vec![jobs, (SLOT_HELD_ENV.to_owned(), held)]
    }

    /// Moves a build in slot 2 or 3 to slot 0 or 1 once one is free. Guards from before there
    /// were more than two slots look only at those, and take both for exclusive work when both
    /// are free. The lower slot is taken before the other is let go.
    fn move_down(&mut self, root: &Path) {
        let (Slots::Single(Slot::Two | Slot::Three), Some(held)) = (self.slots, self.held.first())
        else {
            return;
        };
        for lower in [Slot::Zero, Slot::One] {
            if let Ok(Some(moved)) = slots::try_take_slot(root, lower, held.holder()) {
                self.held = vec![moved];
                self.slots = Slots::Single(lower);
                return;
            }
        }
    }

    /// A running build's 10 s tick: takes one memory sample marked `slot_held`, and moves to
    /// slot 0 or 1 when it holds a higher one and one of them is free.
    pub fn sample(&mut self, env: &mut Env<'_>) {
        self.move_down(env.store.root());
        // A reading that fails is not a reason to stop a build that is already running.
        let _sample: Result<Sample, Reason> = take_sample(env, true, &mut self.local);
    }

    /// Before the next cargo invocation: waits while the 30 s paging average is over the
    /// re-check limit or headroom is under the floor (it never kills a running compile),
    /// re-checking every 10 s; after `recheck_wait_max` releases the slots and refuses.
    pub fn recheck(&mut self, env: &mut Env<'_>) -> Result<(), Refusal> {
        let started = env.clock.mono_ms();
        let mut last_report: Option<u64> = None;
        loop {
            let Some(reason) = self.tight(env) else {
                return Ok(());
            };
            let waited = env.clock.mono_ms().saturating_sub(started);
            if waited >= millis(self.recheck_wait_max) {
                self.held.clear();
                return Err(Refusal {
                    reason,
                    holders: Vec::new(),
                    waited: Duration::from_millis(waited),
                });
            }
            report(env, &reason, &[], &mut last_report);
            env.clock.sleep(RECHECK_EVERY);
        }
    }

    /// One look of [`Self::recheck`]: why memory is too tight for another cargo invocation now, if
    /// it is. It does not wait for that to change, and never releases the slots. A command that
    /// runs several side by side starts the next one only when this gives no reason.
    pub fn tight(&mut self, env: &mut Env<'_>) -> Option<Reason> {
        if self.slots == Slots::Nested {
            return None;
        }
        self.move_down(env.store.root());
        take_sample(env, true, &mut self.local).ok()?;
        let now = env.clock.now_ms();
        window(env, &self.local, now)
            .and_then(|v| recheck(&v, &self.thresholds))
            .map(|reason| Reason::Recheck(Box::new(reason)))
    }
}

/// Reports at most every 30 s.
fn report(env: &mut Env<'_>, reason: &Reason, holders: &[Holder], last: &mut Option<u64>) {
    let now = env.clock.mono_ms();
    if last.is_none_or(|at| now.saturating_sub(at) >= millis(REPORT_EVERY)) {
        (env.report)(reason, holders);
        *last = Some(now);
    }
}

/// Takes a reading and appends it to the shared samples, unless the reading is fake and the
/// store is the real machine root (a test with fake memory never writes the machine files);
/// then it is kept in `local` only. The sample is marked `slot_held` when this command holds a
/// slot or the store's probe finds any slot held ([`Store::slot_held`]).
fn take_sample(
    env: &mut Env<'_>,
    holds_slot: bool,
    local: &mut Vec<Sample>,
) -> Result<Sample, Reason> {
    let reading = env.memory.sample(env.clock).map_err(|e| Reason::Unreadable(e.to_string()))?;
    let sample = Sample {
        at_ms: env.clock.now_ms(),
        avail_mb: reading.avail_mb,
        headroom_mb: reading.headroom_mb,
        paging_kb_s: reading.paging_kb_s,
        slot_held: holds_slot || env.store.slot_held(),
        src: Source::Guard,
    };
    let shared = (env.memory.is_real() || !env.store.is_machine())
        && env.store.append(&sample, env.clock).is_ok();
    if !shared {
        local.push(sample);
    }
    Ok(sample)
}

/// The view of the last 30 s from the shared samples and this command's own.
fn window(env: &Env<'_>, local: &[Sample], now_ms: u64) -> Option<View> {
    let mut all = env.store.recent_at(now_ms, Duration::from_secs(35)).unwrap_or_default();
    all.extend(local.iter().copied());
    View::of(&all, now_ms)
}

/// A view that covers the last 30 s, or why there is none yet. When the shared samples are too
/// few or too old, this command takes one itself and looks again. So does the one next in line
/// (`next`) once the newest is 5 s old: builds shorter than their own 10 s tick add no samples,
/// and once those lapse the next build waits 25 s for new ones.
fn covering(env: &mut Env<'_>, local: &mut Vec<Sample>, next: bool) -> Result<View, Reason> {
    let look = |env: &Env<'_>, local: &[Sample]| {
        window(env, local, env.clock.now_ms()).filter(View::covers)
    };
    match look(env, local) {
        Some(view) if !next || view.newest_age_ms < SAMPLE_EVERY_MS => Ok(view),
        Some(_) | None => {
            let sampled = take_sample(env, false, local);
            look(env, local).ok_or_else(|| sampled.err().unwrap_or(Reason::Sampling))
        }
    }
}

/// The holder records of every slot.
fn holders(env: &Env<'_>) -> Vec<Holder> {
    Slot::ALL.iter().filter_map(|&slot| slots::slot_holder(env.store.root(), slot)).collect()
}

/// A valid `EILEEN_BUILD_SLOT_HELD`: its holder's record names that process and the lock is
/// held, so a stale variable inherited by an unrelated shell cannot bypass the guard.
fn nested_jobs(env: &Env<'_>) -> Option<u32> {
    let value = env.slot_held.as_deref()?;
    // The slots it started with come first; the build may have moved to a lower one since.
    let mut parts = value.split(':').skip(1);
    let jobs: u32 = parts.next()?.parse().ok()?;
    let pid: u32 = parts.next()?.parse().ok()?;
    let root = env.store.root();
    let holds = Slot::ALL.into_iter().any(|slot| {
        slots::slot_holder(root, slot).is_some_and(|h| h.pid == pid)
            && slots::is_slot_held(root, slot).unwrap_or(false)
    });
    (holds && jobs > 0).then_some(jobs)
}

/// The record this command writes beside a lock it takes now.
fn record(request: &Request, env: &Env<'_>) -> Holder {
    Holder {
        pid: env.pid,
        worktree: request.worktree.clone(),
        command: request.command.clone(),
        started_ms: env.clock.now_ms(),
    }
}

/// Whether the command that is next in line by this record has been for less than [`NEXT_MAX`].
fn has_turn(first: &Holder, env: &Env<'_>) -> bool {
    env.clock.now_ms().saturating_sub(first.started_ms) < millis(NEXT_MAX)
}

/// Whether another command is next in line and still has its turn. A held lock with no record
/// is mostly another command asking this same question, so it counts for nothing.
fn is_behind(env: &Env<'_>) -> bool {
    let root = env.store.root();
    slots::is_held(root, slots::NEXT).unwrap_or(false)
        && slots::holder(root, slots::NEXT).is_some_and(|first| has_turn(&first, env))
}

/// Waits for a build slot as section 6.1 rule 1 says, or refuses with exit code 75.
pub fn acquire(request: &Request, env: &mut Env<'_>) -> Result<Ticket, Refusal> {
    let started = env.clock.mono_ms();
    let thresholds = Thresholds::from_baseline(env.store.baseline().ok().flatten().as_ref());
    if let Some(jobs) = nested_jobs(env) {
        return Ok(Ticket {
            held: Vec::new(),
            slots: Slots::Nested,
            jobs: cap_jobs(jobs, env.logical_cores),
            pid: env.pid,
            nested_value: env.slot_held.clone(),
            thresholds,
            recheck_wait_max: request.recheck_wait_max,
            local: Vec::new(),
        });
    }
    if let Some(free_gb) = env.free_disk_gb.filter(|gb| *gb < MIN_FREE_DISK_GB) {
        return Err(Refusal {
            reason: Reason::Disk { free_gb },
            holders: holders(env),
            waited: Duration::ZERO,
        });
    }
    let capacity = Capacity::of(env.memory.physical_mb(), env.logical_cores);
    let mut local = Vec::new();
    let mut last_report = None;
    // Held while this command is next in line, on a computer with room only.
    let mut place: Option<Held> = None;
    loop {
        // Asked before the samples are read: they are a day's file, and a command that waits
        // behind another has no use for them.
        let admission = if capacity.roomy() && place.is_none() && is_behind(env) {
            Err(Reason::InLine)
        } else {
            covering(env, &mut local, place.is_some())
                .and_then(|view| admit(request, env, &view, &thresholds, &capacity))
        };
        let reason = match admission {
            Ok((held, slots, jobs)) => {
                return Ok(Ticket {
                    held,
                    slots,
                    jobs,
                    pid: env.pid,
                    nested_value: None,
                    thresholds,
                    recheck_wait_max: request.recheck_wait_max,
                    local,
                });
            }
            Err(reason) => reason,
        };
        let for_a_slot = capacity.roomy()
            && matches!(
                reason,
                Reason::SlotsTaken
                    | Reason::CoresTaken { .. }
                    | Reason::HolderUnknown
                    | Reason::InLine
            );
        if for_a_slot && place.is_none() {
            // Another command that takes the place first is one to wait behind.
            let taken = slots::try_take(env.store.root(), slots::NEXT, &record(request, env));
            place = taken.ok().flatten();
        } else {
            place.take_if(|held| !for_a_slot || !has_turn(held.holder(), env));
        }
        let waited = env.clock.mono_ms().saturating_sub(started);
        if waited >= millis(request.wait_max) {
            return Err(Refusal {
                reason,
                holders: holders(env),
                waited: Duration::from_millis(waited),
            });
        }
        if reason != Reason::Sampling {
            let holders = holders(env);
            report(env, &reason, &holders, &mut last_report);
        }
        let pause = if for_a_slot { SLOT_EVERY_MS } else { SAMPLE_EVERY_MS };
        env.clock.sleep(Duration::from_millis(pause));
    }
}

/// The job count of an admission, or its refusal.
fn admitted(decision: Decision) -> Result<u32, Reason> {
    match decision {
        Decision::Admit { jobs } => Ok(jobs),
        Decision::Refuse(reason) => Err(reason),
    }
}

/// One admission attempt against a covering window.
///
/// It decides from the slots as they stand and takes a lock only once the rules admit, so a
/// refused attempt holds nothing and writes no record. The rule depends on whether other
/// builds run, not on which index is free: with every slot free it is slot 0's rule; with one
/// held it is the second-build rule (slot 1's rule in section 6.1), for whichever slot is
/// free. A take that loses a race to another command refuses for this tick, and the next tick
/// decides again from the new state.
fn admit(
    request: &Request,
    env: &Env<'_>,
    view: &View,
    t: &Thresholds,
    capacity: &Capacity,
) -> Result<(Vec<Held>, Slots, u32), Reason> {
    let root = env.store.root();
    let unreadable = |e: std::io::Error| Reason::Unreadable(format!("slot lock: {e}"));
    let mut running = Vec::new();
    for slot in Slot::ALL {
        if slots::is_slot_held(root, slot).map_err(unreadable)? {
            running.push(slot);
        }
    }
    let holder = record(request, env);
    let take = |slot| {
        slots::try_take_slot(root, slot, &holder).map_err(unreadable)?.ok_or(Reason::SlotsTaken)
    };
    if request.exclusive {
        if !running.is_empty() {
            return Err(Reason::SlotsTaken);
        }
        let jobs = admitted(decide_exclusive(view, t, capacity.logical_cores()))?;
        let every = capacity.slots().map(take).collect::<Result<Vec<_>, _>>()?;
        return Ok((every, Slots::Exclusive, jobs));
    }
    if running.is_empty() {
        let jobs = admitted(decide_slot0(view, t, capacity.logical_cores()))?;
        return Ok((vec![take(Slot::Zero)?], Slots::Single(Slot::Zero), jobs));
    }
    let free = capacity.slots().find(|slot| !running.contains(slot)).ok_or(Reason::SlotsTaken)?;
    // An older guard's exclusive work holds slots 0 and 1 and leaves the others free.
    let beside_exclusive = || free > Slot::One && slots::exclusive_held(root);
    if beside_exclusive() {
        return Err(Reason::SlotsTaken);
    }
    // A held lock with no record is a take in progress or another command's brief probe, so
    // the running build's start is unknown: wait for the next tick rather than guess it.
    let mut newest_ms = 0;
    for &slot in &running {
        let build = slots::slot_holder(root, slot).ok_or(Reason::HolderUnknown)?;
        newest_ms = newest_ms.max(build.started_ms);
    }
    // Past the peak since the newest one started is past the peak of them all.
    let now = env.clock.now_ms();
    let during = env
        .store
        .recent_at(now, Duration::from_millis(now.saturating_sub(newest_ms)))
        .unwrap_or_default();
    let builds = u32::try_from(running.len()).unwrap_or(u32::MAX);
    let running = Running { builds, past_peak: past_peak(&during, newest_ms, now) };
    let jobs = admitted(decide_second_build(view, running, t, capacity))?;
    let held = take(free)?;
    // It may have started since the look above, and it does not look at this slot.
    if beside_exclusive() {
        return Err(Reason::SlotsTaken);
    }
    Ok((vec![held], Slots::Single(free), jobs))
}

/// Takes `desktop.lock` for a desktop test or `cargo xtask desktop-lock --hold`, waiting up to
/// `wait_max` and checking every 5 s; refuses with exit code 75 after that.
pub fn acquire_desktop(
    store: &Store,
    holder: &Holder,
    wait_max: Duration,
    clock: &dyn Clock,
    report: &mut dyn FnMut(&Reason, &[Holder]),
) -> Result<Held, Refusal> {
    let started = clock.mono_ms();
    let mut last_report: Option<u64> = None;
    loop {
        let reason = match slots::try_take(store.root(), slots::DESKTOP, holder) {
            Ok(Some(held)) => return Ok(held),
            Ok(None) => Reason::DesktopTaken,
            Err(e) => Reason::Unreadable(format!("desktop lock: {e}")),
        };
        let others: Vec<Holder> = slots::holder(store.root(), slots::DESKTOP).into_iter().collect();
        let waited = clock.mono_ms().saturating_sub(started);
        if waited >= millis(wait_max) {
            return Err(Refusal { reason, holders: others, waited: Duration::from_millis(waited) });
        }
        let now = clock.mono_ms();
        if last_report.is_none_or(|at| now.saturating_sub(at) >= millis(REPORT_EVERY)) {
            report(&reason, &others);
            last_report = Some(now);
        }
        clock.sleep(Duration::from_millis(SAMPLE_EVERY_MS));
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{Env, Request, Slots, admit};
    use crate::admission::{Reason, Thresholds, View};
    use crate::capacity::Capacity;
    use crate::clock::ManualClock;
    use crate::memory::FakeMemory;
    use crate::samples::{Sample, Source, Store};
    use crate::slots::{self, Holder, Slot};

    /// 2026-10-22T12:00:00Z.
    const NOW: u64 = 1_761_134_400_000;

    fn root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("eileen-buildguard-guard-{}-{name}", std::process::id()));
        let _ignored = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Thirty seconds of steady samples ending now.
    fn view(avail_mb: u32, paging_kb_s: u32) -> View {
        let samples: Vec<Sample> = (0..7)
            .map(|i| Sample {
                at_ms: NOW - (6 - i) * 5_000,
                avail_mb,
                headroom_mb: 9_000,
                paging_kb_s,
                slot_held: false,
                src: Source::Guard,
            })
            .collect();
        View::of(&samples, NOW).unwrap()
    }

    /// One admission attempt for a plain command against `dir`.
    fn attempt(dir: &Path, view: &View) -> Result<(), Reason> {
        let store = Store::at(dir);
        let clock = ManualClock::new(NOW);
        let mut memory = FakeMemory::default();
        let mut report = |_: &Reason, _: &[Holder]| {};
        let env = Env {
            store: &store,
            memory: &mut memory,
            clock: &clock,
            free_disk_gb: None,
            logical_cores: None,
            slot_held: None,
            pid: std::process::id(),
            report: &mut report,
        };
        let request = Request::new("cargo xtask test", "wt");
        admit(&request, &env, view, &Thresholds::DEFAULT, &Capacity::of(None, None))
            .map(|_admitted| ())
    }

    #[test]
    fn a_held_slot_without_a_record_waits_for_its_holder() {
        let dir = root("no-record");
        let other = Holder {
            pid: 4_242,
            worktree: "other".to_owned(),
            command: "cargo xtask test".to_owned(),
            started_ms: 0,
        };
        let held = slots::try_take_slot(&dir, Slot::Zero, &other).unwrap().unwrap();
        std::fs::remove_file(dir.join("build-slot-0.holder")).unwrap();
        // Memory is plentiful, so only the unknown start of the running build refuses, and the
        // reason says so rather than claiming the build is before its peak.
        assert_eq!(attempt(&dir, &view(9_000, 100)), Err(Reason::HolderUnknown), "waits");
        drop(held);
        let _ignored = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_ticket_holding_its_own_slots_names_them() {
        let field = |slots: Slots| slots.field();
        assert_eq!(field(Slots::Single(Slot::Zero)).as_deref(), Some("0"), "slot 0");
        assert_eq!(field(Slots::Single(Slot::Two)).as_deref(), Some("2"), "slot 2");
        assert_eq!(field(Slots::Exclusive).as_deref(), Some("0+1"), "as older guards write it");
        assert_eq!(field(Slots::Nested), None, "a nested ticket passes on the outer value");
    }

    #[test]
    fn a_refused_attempt_takes_no_lock_and_writes_no_record() {
        let dir = root("refused");
        let refused = attempt(&dir, &view(1_331, 9_000));
        assert!(matches!(refused, Err(Reason::Paging { .. })), "{refused:?}");
        // The lock files are created only by a take, so none exists after a refusal.
        for name in ["build-slot-0.lock", "build-slot-0.holder", "build-slot-1.lock"] {
            assert!(!dir.join(name).exists(), "{name} was never touched");
        }
        let _ignored = std::fs::remove_dir_all(&dir);
    }
}
