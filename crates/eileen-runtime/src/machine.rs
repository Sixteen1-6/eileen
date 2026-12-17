//! The machine profile's runtime part (BUILD.md section 2.16, WP2 acceptance 14): a component
//! that reads `MachineProbe` at start and again on each change the probe reports, sending each
//! reading as `MachineEvent::Facts`, sends `MachineEvent::Load` at start and every 30 s with
//! whether a build slot is held, writes the plan on `MachineCmd::WritePlan`, and runs `DiskRead`
//! on `MachineCmd::Bench`, sending its result as `MachineEvent::Bench` (see `bench`).
//!
//! A component built with [`Probing::Real`] writes `machine/facts.toml` with each reading,
//! `machine/plan.toml` with each plan and `machine/bench.jsonl` with each result it measured
//! with all of its conditions read, under the machine root and never the data directory, so `eileen
//! doctor machine` finds them with Eileen stopped. One built with [`Probing::Fake`] writes
//! nothing, because a fake probe says nothing about this PC. Each file is written whole under a
//! temporary name and renamed over the old one, so a reader never sees half a file.
//!
//! Changes coalesce: however many the probe reports while a read runs, one more read follows.
//! A read of the facts that fails, or facts the queue refuses, are tried again with the next
//! load, and so is a write that fails. A benchmark result the queue refuses is dropped: the core
//! asks again. The probe's calls, the benchmark and the writes run on the blocking pool, one
//! piece of work at a time, and effects wait in the component's queue meanwhile; a command runs
//! each kind it names once, so a `Bench` holds the queue for at most one `DiskRead`. Shutdown
//! does not wait for the work, and stops a `DiskRead` after its current 1 MB; results still
//! waiting for the benchmarks file then are lost, and the next start can run them again.
//!
//! Not built yet: the audio component's endpoints and the speech process's execution providers
//! joined into the facts, the speech process's benchmarks, which reach it over the machine link,
//! and `CoreConfig.machine` at start.

use std::fmt;
use std::future::Future;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eileen_buildguard::samples::Store;
use eileen_contracts::core_io::{Effect, EffectFamily, Input, MachineCmd, MachineEvent};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime};
use eileen_contracts::machine::{
    BenchConditions, BenchKind, BenchResult, MachineBench, MachinePlan, PowerState,
};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, ShutdownSignal};
use eileen_platform::{Deadline, MachineProbe, SystemMemory};
use eileen_stdx::clock::Clock;
use tokio::sync::Notify;
use tokio::task::{JoinError, JoinHandle};
use tokio::time::MissedTickBehavior;

use crate::trouble::Trouble;

mod bench;

/// The component's name, for logs.
pub const NAME: &str = "machine";
/// How often the load goes to the core.
pub const LOAD_EVERY: Duration = Duration::from_secs(30);
/// How long one read of the facts may take; measuring the data folder's volume is the slow part.
const FACTS_DEADLINE: Duration = Duration::from_secs(2);
/// How long a piece of work runs before the component warns that it is slow.
const SLOW: Duration = Duration::from_secs(5);
/// The same for a benchmark, which may read for [`bench::DISK_READ_MOST`] by design.
const BENCH_SLOW: Duration = bench::DISK_READ_MOST.saturating_add(SLOW);
/// The facts, relative to the machine root.
pub const FACTS_FILE: &str = "machine/facts.toml";
/// The plan, relative to the machine root.
pub const PLAN_FILE: &str = "machine/plan.toml";
/// The benchmarks, relative to the machine root, one `MachineBench` per line.
pub const BENCH_FILE: &str = "machine/bench.jsonl";

/// Whether the probe reads this PC, which decides whether anything is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probing {
    /// The shell's `MachineProbe`: the facts, the plan and the benchmarks are written under the
    /// machine root.
    Real,
    /// A fake or fixture probe: nothing is written.
    Fake,
}

/// The machine profile's component, which claims `EffectFamily::Machine`. The composition root
/// builds it with [`Probing::Real`] and `Store::machine()` around the shell's `MachineProbe`,
/// and with [`Probing::Fake`] around anything else.
pub struct MachineProfile {
    /// Where the facts and the load come from.
    pub probe: Arc<dyn MachineProbe>,
    /// Whether `probe` reads this PC.
    pub probing: Probing,
    /// The machine root, and the build slots' locks under it.
    pub machine: Store,
    /// The available memory a benchmark records among its conditions: a source of its own,
    /// not the sampler's, since each reading moves the paging rate's counter.
    pub memory: Arc<dyn SystemMemory>,
    /// The installed model file `DiskRead` reads, which the composition root picks; `None`
    /// before any model is installed, which fails the benchmark.
    pub disk_read_file: Option<PathBuf>,
    /// The time each reading is stamped with.
    pub clock: Arc<dyn Clock>,
}

impl fmt::Debug for MachineProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MachineProfile")
            .field("probing", &self.probing)
            .field("machine", &self.machine)
            .finish_non_exhaustive()
    }
}

impl Component for MachineProfile {
    fn name(&self) -> &'static str {
        NAME
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[EffectFamily::Machine]
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(run(*self, ctx))
    }
}

/// What the component does next.
#[derive(Debug)]
enum Work {
    /// The probe reported a change: read the facts again.
    Facts,
    /// The load is due, after the facts if they are owed.
    Load,
    /// Write the plan.
    Plan(Box<MachinePlan>),
    /// Run these benchmarks.
    Bench(Vec<BenchKind>),
}

/// The changes the probe reported since the last read, coalesced.
#[derive(Debug, Default)]
struct Changes {
    pending: AtomicBool,
    wake: Notify,
}

/// Serves until shutdown, or until the runtime closes the effect source.
async fn run(setup: MachineProfile, mut ctx: ComponentCtx) -> Result<(), ComponentError> {
    let changes = Arc::new(Changes::default());
    let heard = Arc::clone(&changes);
    let watched = setup.probe.watch(Box::new(move |change| {
        tracing::debug!(?change, "the machine changed");
        heard.pending.store(true, Ordering::Release);
        heard.wake.notify_one();
    }));
    // Held until the component ends; dropping it stops the watch.
    let _watch = match watched {
        Ok(subscription) => Some(subscription),
        Err(error) => {
            tracing::warn!(%error, "machine changes are not watched; the facts are read at start");
            None
        }
    };
    let mut profiling = Profiling::new(setup);
    let stopping = Arc::clone(&profiling.stop);
    let mut load = tokio::time::interval(LOAD_EVERY);
    load.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let work = tokio::select! {
            biased;
            () = ctx.shutdown.wait() => return Ok(()),
            effect = ctx.effects.recv() => {
                let Some(effect) = effect else { return Ok(()) };
                let Some(work) = work_for(effect.body) else { continue };
                work
            }
            // Before the changes, so a probe that keeps reporting them never holds the load up.
            _ = load.tick() => Work::Load,
            () = changes.wake.notified() => {
                // A wake left over from changes an earlier read already covered.
                if !changes.pending.swap(false, Ordering::AcqRel) {
                    continue;
                }
                Work::Facts
            }
        };
        let slow = if matches!(work, Work::Bench(_)) { BENCH_SLOW } else { SLOW };
        let mut step = eileen_rt::task::spawn_blocking("machine.work", move || {
            let inputs = profiling.work(work);
            (profiling, inputs)
        });
        let Some(done) = until_shutdown(&mut step, &*ctx.shutdown, slow).await else {
            stopping.store(true, Ordering::Release);
            return Ok(());
        };
        let inputs;
        (profiling, inputs) = done.map_err(|_| ComponentError {
            component: NAME,
            message: "a machine reading did not finish".to_owned(),
        })?;
        for input in inputs {
            let facts = matches!(input, Input::Machine(MachineEvent::Facts(_)));
            if let Err(full) = ctx.inputs.send(envelope(input)) {
                tracing::debug!(%full, facts, "a machine input was dropped");
                profiling.facts_due |= facts;
            }
        }
    }
}

/// The work an effect asks for, if any.
fn work_for(effect: Effect) -> Option<Work> {
    let family = effect.family();
    let Effect::Machine(command) = effect else {
        tracing::debug!(?family, "not a machine effect");
        return None;
    };
    match command {
        MachineCmd::WritePlan(plan) => Some(Work::Plan(Box::new(plan))),
        MachineCmd::Bench { kinds } => Some(Work::Bench(kinds)),
    }
}

/// Waits for one piece of work, warning once when it runs past `slow`. `None` at shutdown,
/// which leaves it to end on the blocking pool by itself.
async fn until_shutdown<T>(
    step: &mut JoinHandle<T>,
    shutdown: &dyn ShutdownSignal,
    slow: Duration,
) -> Option<Result<T, JoinError>> {
    let slow_s = slow.as_secs();
    let mut slow = pin!(tokio::time::sleep(slow));
    let mut warned = false;
    loop {
        tokio::select! {
            biased;
            () = shutdown.wait() => return None,
            done = &mut *step => return Some(done),
            () = &mut slow, if !warned => {
                tracing::warn!(slow_s, "a piece of machine work is slow; the next waits for it");
                warned = true;
            }
        }
    }
}

/// An input for the driver to stamp.
fn envelope(body: Input) -> Envelope<Input> {
    Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body }
}

/// The component's state between pieces of work, moved to the blocking pool for each one.
struct Profiling {
    setup: MachineProfile,
    /// Whether the core is owed the facts: at start, and after a read that failed or an input
    /// the queue refused.
    facts_due: bool,
    reads: Trouble,
    loads: Trouble,
    facts_file: Written,
    plan_file: Written,
    bench_file: bench::Pending,
    /// The last CPU busy figure, from the loads, for a benchmark's conditions; `None` after a
    /// load that failed, so a stale figure is never kept.
    cpu_busy_pct: Option<u8>,
    /// The newest power state, from the facts or the loads.
    power: Option<PowerState>,
    /// Set at shutdown, which stops a `DiskRead` early.
    stop: Arc<AtomicBool>,
}

impl Profiling {
    fn new(setup: MachineProfile) -> Self {
        Self {
            setup,
            facts_due: true,
            reads: Trouble::new("machine facts", "with the next load"),
            loads: Trouble::new("machine load", "in 30 s"),
            facts_file: Written::new(FACTS_FILE),
            plan_file: Written::new(PLAN_FILE),
            bench_file: bench::Pending::new(),
            cpu_busy_pct: None,
            power: None,
            stop: Arc::default(),
        }
    }

    /// Does `work` and returns the inputs it gives, in order.
    fn work(&mut self, work: Work) -> Vec<Input> {
        let mut inputs = Vec::new();
        match work {
            Work::Facts => inputs.extend(self.facts()),
            Work::Load => {
                if self.facts_due {
                    inputs.extend(self.facts());
                }
                inputs.extend(self.load());
                let root = self.setup.machine.root();
                self.facts_file.retry(root);
                self.plan_file.retry(root);
                self.bench_file.flush(root);
            }
            Work::Plan(plan) => {
                if self.setup.probing == Probing::Real {
                    let text = toml::to_string(&*plan).map_err(io::Error::other);
                    self.plan_file.put(self.setup.machine.root(), text);
                }
            }
            Work::Bench(kinds) => {
                let mut ran: Vec<BenchKind> = Vec::new();
                for kind in kinds {
                    if ran.contains(&kind) {
                        tracing::debug!(?kind, "a benchmark asked for twice runs once");
                        continue;
                    }
                    ran.push(kind.clone());
                    inputs.push(self.bench(kind));
                }
            }
        }
        inputs
    }

    /// Runs one benchmark: the runtime's own `DiskRead`, or for a speech kind a failure that
    /// says the speech process is not connected yet, so the core never waits for it. A failure,
    /// or a result whose conditions could not all be read, goes to the core but not to the
    /// file, so it never stands in for an earlier good result.
    fn bench(&mut self, kind: BenchKind) -> Input {
        let at = self.setup.clock.wall();
        let memory = self.setup.memory.sample();
        let (took_ms, result) = if kind == BenchKind::DiskRead {
            bench::disk_read(self.setup.disk_read_file.as_deref(), &*self.setup.clock, &self.stop)
        } else {
            (0, bench::failed("the speech process's benchmarks are not connected yet"))
        };
        let kept = !matches!(result, BenchResult::Failed { .. })
            && memory.is_ok()
            && self.cpu_busy_pct.is_some()
            && self.power.is_some();
        if let Err(error) = &memory {
            tracing::debug!(%error, "no memory reading for the benchmark's conditions");
        }
        let conditions = BenchConditions {
            available_mb: memory.map_or(0, |pressure| pressure.available_mb),
            cpu_busy_pct: self.cpu_busy_pct.unwrap_or(0),
            on_battery: self.power.is_some_and(|power| power.on_battery),
            eileen_version: env!("CARGO_PKG_VERSION").to_owned(),
        };
        let done = MachineBench { at, kind, took_ms, conditions, result };
        if self.setup.probing == Probing::Real && kept {
            self.bench_file.add(self.setup.machine.root(), done.clone());
        }
        Input::Machine(MachineEvent::Bench(done))
    }

    /// Reads the facts, stamps them and writes them for a real probe.
    fn facts(&mut self) -> Option<Input> {
        let clock = &self.setup.clock;
        let read_at = clock.wall();
        let started = clock.mono();
        let read = self.setup.probe.facts(Deadline::after(FACTS_DEADLINE));
        // Owed until a read succeeds, so a failed read after a change is tried again too.
        self.facts_due = true;
        let mut facts = self.reads.check(read)?;
        self.facts_due = false;
        self.power = Some(facts.power);
        let took_ms = clock.mono().0.saturating_sub(started.0) / 1_000_000;
        facts.read_at = read_at;
        facts.probe_ms = u32::try_from(took_ms).unwrap_or(u32::MAX);
        if self.setup.probing == Probing::Real {
            let text = toml::to_string(&facts).map_err(io::Error::other);
            self.facts_file.put(self.setup.machine.root(), text);
        }
        Some(Input::Machine(MachineEvent::Facts(Box::new(facts))))
    }

    /// The CPU busy figure and the power state, with whether a build slot is held.
    fn load(&mut self) -> Option<Input> {
        let Some((cpu_busy_pct, power)) = self.loads.check(self.setup.probe.load()) else {
            self.cpu_busy_pct = None;
            return None;
        };
        self.cpu_busy_pct = Some(cpu_busy_pct);
        self.power = Some(power);
        let build_slot_held = self.setup.machine.slot_held();
        Some(Input::Machine(MachineEvent::Load { cpu_busy_pct, power, build_slot_held }))
    }
}

/// One file under the machine root, with the text a failed write left to write.
struct Written {
    relative: &'static str,
    unwritten: Option<String>,
    trouble: Trouble,
}

impl Written {
    const fn new(relative: &'static str) -> Self {
        Self { relative, unwritten: None, trouble: Trouble::new(relative, "with the next load") }
    }

    /// Writes `text`, or keeps it for [`Written::retry`] when the write fails.
    fn put(&mut self, root: &Path, text: io::Result<String>) {
        let Some(text) = self.trouble.check(text) else { return };
        self.unwritten = Some(text);
        self.retry(root);
    }

    /// Tries the text a failed write left again.
    fn retry(&mut self, root: &Path) {
        let Some(text) = &self.unwritten else { return };
        if self.trouble.check(write_whole(&root.join(self.relative), text)).is_some() {
            self.unwritten = None;
        }
    }
}

/// Writes `text` to `path` whole: to a name of this process's own, flushed to the disk, then
/// renamed over the old file, so neither a reader, a second runtime writing at the same moment
/// nor a power cut leaves half a file.
fn write_whole(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial = with_suffix(path, &format!(".{}.partial", std::process::id()));
    let written = std::fs::File::create(&partial).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    let renamed = written.and_then(|()| std::fs::rename(&partial, path));
    if renamed.is_err() {
        // Best effort: a partial file left behind is replaced by the next attempt.
        drop(std::fs::remove_file(&partial));
    }
    renamed
}

/// `path` with `suffix` added to its file name.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().map(std::ffi::OsStr::to_os_string).unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

#[cfg(test)]
mod tests;
