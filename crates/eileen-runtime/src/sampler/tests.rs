//! The memory sampler on paused tokio time, against a scripted memory source and a machine root
//! in a temporary folder (WP2 acceptances 12 and 14). Every check happens between two samples,
//! at a half period, so no check races the tick it looks at.

use std::fmt::Write as _;
use std::fs::File;
use std::future::{Future, pending};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use eileen_buildguard::clock::RealClock;
use eileen_buildguard::samples::{
    Baseline, HOURS_FILE, HourSummary, LOCK_FILE, PAGING_FILE, PagingWindow, SAMPLES_FILE, Sample,
    Source, Store,
};
use eileen_contracts::config::AutoOr;
use eileen_contracts::core_io::{Effect, Input, MachineEvent};
use eileen_contracts::ids::{Envelope, MonoTime, SessionId, WallTime};
use eileen_contracts::jobs::MemoryPressure;
use eileen_contracts::machine::UsualMemory;
use eileen_contracts::ports::{
    Backpressure, Component, ComponentCtx, ComponentError, EffectSource, InputSink, ShutdownSignal,
};
use eileen_platform::{FakeSystemMemory, PlatformError, SystemMemory};
use eileen_stdx::clock::Clock;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until, timeout};

use super::{EVERY, MemorySampler, Reading, Sampling, Window};

/// 2026-01-01T00:00:00Z in milliseconds, the paused clock's wall time at its start.
const EPOCH_MS: u64 = 1_767_225_600_000;

/// Monotonic and wall time from tokio's clock, so on paused time they move only as it does.
struct Paused {
    start: Instant,
}

impl Clock for Paused {
    fn mono(&self) -> MonoTime {
        MonoTime(u64::try_from(self.start.elapsed().as_nanos()).unwrap())
    }

    fn wall(&self) -> WallTime {
        let ms = EPOCH_MS + u64::try_from(self.start.elapsed().as_millis()).unwrap();
        WallTime(i64::try_from(ms * 1_000).unwrap())
    }
}

/// Every input a sampler sent, and whether to refuse the next usual memory as a full queue
/// would.
#[derive(Clone, Default)]
struct Inputs {
    taken: Arc<Mutex<Vec<Input>>>,
    refuse_usual: Arc<AtomicBool>,
}

impl InputSink for Inputs {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        assert_eq!(input.seq, 0, "the driver stamps seq");
        let usual = matches!(input.body, Input::Machine(MachineEvent::Usual(_)));
        assert!(usual || matches!(input.body, Input::Memory(_)), "not a sampler input");
        if usual && self.refuse_usual.swap(false, Ordering::SeqCst) {
            return Err(Backpressure { capacity: 1 });
        }
        self.taken.lock().unwrap_or_else(PoisonError::into_inner).push(input.body);
        Ok(())
    }
}

impl Inputs {
    fn all(&self) -> Vec<Input> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn taken(&self) -> Vec<MemoryPressure> {
        let memory =
            |input| if let Input::Memory(pressure) = input { Some(pressure) } else { None };
        self.all().into_iter().filter_map(memory).collect()
    }

    fn usuals(&self) -> Vec<UsualMemory> {
        let usual = |input| {
            if let Input::Machine(MachineEvent::Usual(usual)) = input { Some(usual) } else { None }
        };
        self.all().into_iter().filter_map(usual).collect()
    }

    fn limits(&self) -> Vec<u32> {
        self.taken().iter().map(|p| p.paging_limit_kb_s).collect()
    }
}

/// The sampler claims no family, so nothing ever arrives.
struct NoEffects;

impl EffectSource for NoEffects {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(pending())
    }
}

struct Stop(watch::Receiver<bool>);

impl ShutdownSignal for Stop {
    fn wait(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        let mut stop = self.0.clone();
        Box::pin(async move { drop(stop.wait_for(|stop| *stop).await) })
    }
}

struct Running {
    inputs: Inputs,
    stop: watch::Sender<bool>,
    task: JoinHandle<Result<(), ComponentError>>,
}

impl Running {
    /// Asks the sampler to stop and checks it does, cleanly.
    async fn stop(self) -> Inputs {
        self.stop.send_replace(true);
        let ended = timeout(EVERY, self.task).await.expect("the sampler stops when asked");
        assert_eq!(ended.unwrap(), Ok(()), "a clean stop");
        self.inputs
    }
}

/// An empty folder that stands for `%LOCALAPPDATA%\eileen`.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("eileen-sampler-{}-{name}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Deletes the test's folders.
fn remove(folders: &[PathBuf]) {
    for dir in folders {
        drop(std::fs::remove_dir_all(dir));
    }
}

/// Every file under `root`, relative to it, sorted.
fn files(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(dir) = folders.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let relative = path.strip_prefix(root).unwrap();
                found.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found.sort();
    found
}

fn pressure(paging_kb_s: u32) -> MemoryPressure {
    MemoryPressure {
        available_mb: 2_000 + paging_kb_s,
        commit_headroom_mb: 6_000,
        paging_kb_s,
        paging_limit_kb_s: 0,
        largest_process: None,
    }
}

/// A day of free 30 s windows at 8,000 KB/s, ending at the paused clock's start, and one
/// slot-held window far above them: the `auto` limit they give is 10,000 KB/s.
fn learned_day(root: &Path) {
    let free = (1..=2_880_u64).rev().map(|k| (EPOCH_MS - k * 30_000, 8_000, false));
    let mut lines = String::new();
    for (at_ms, kb_s, held) in free.chain([(EPOCH_MS, 900_000, true)]) {
        writeln!(
            lines,
            "{{\"at_ms\": {at_ms}, \"paging_kb_s\": {kb_s}, \"slot_held\": {held}, \
             \"src\": \"runtime\"}}"
        )
        .unwrap();
    }
    std::fs::create_dir_all(root.join("machine")).unwrap();
    std::fs::write(root.join(PAGING_FILE), lines).unwrap();
}

/// Starts a sampler over `memory` with `root` as the machine root, its clock at `start`.
fn start(
    memory: &Arc<FakeSystemMemory>,
    reading: Reading,
    root: &Path,
    max_paging_kb_s: AutoOr<u32>,
    start: Instant,
) -> Running {
    launch(sampler(memory, reading, root, max_paging_kb_s, start), root)
}

fn sampler(
    memory: &Arc<FakeSystemMemory>,
    reading: Reading,
    root: &Path,
    max_paging_kb_s: AutoOr<u32>,
    start: Instant,
) -> MemorySampler {
    MemorySampler {
        memory: Arc::<FakeSystemMemory>::clone(memory),
        reading,
        machine: Store::at(root),
        max_paging_kb_s,
        plan_items_mb: Arc::default(),
        clock: Arc::new(Paused { start }),
    }
}

/// An hour of 720 readings ending `hours_before` hours before the paused clock's start, its
/// median available memory `available_mb`.
fn past_hour(hours_before: u64, available_mb: u32) -> HourSummary {
    HourSummary {
        at_ms: EPOCH_MS - hours_before * 3_600_000,
        avail_p10_mb: available_mb - 500,
        avail_p50_mb: available_mb,
        avail_p90_mb: available_mb + 500,
        headroom_p10_mb: 5_000,
        paging_p75_kb_s: 800,
        plan_items_mb: 500,
        slot_held_pct: 0,
        samples: 720,
        src: Source::Runtime,
    }
}

/// Runs `sampler` as the driver would, with a fresh data directory under `root`.
fn launch(sampler: MemorySampler, root: &Path) -> Running {
    let inputs = Inputs::default();
    let (stop, stopped) = watch::channel(false);
    let ctx = ComponentCtx {
        inputs: Box::new(inputs.clone()),
        effects: Box::new(NoEffects),
        // A fresh data directory: the sampler reads and writes only under the machine root.
        data_dir: root.join("fresh-data-dir"),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(Stop(stopped)),
    };
    let task = eileen_rt::task::spawn("memory-sampler-test", Box::new(sampler).start(ctx));
    Running { inputs, stop, task }
}

/// Runs `test` on a paused current-thread runtime and returns what it gives.
fn on_paused_time<T>(test: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(test)
}

/// The instant `seconds` after `start`.
fn at(start: Instant, seconds: f64) -> Instant {
    start + Duration::from_secs_f64(seconds)
}

#[test]
fn a_fake_source_reads_the_limit_and_writes_nothing() {
    let empty = folder("fake-empty");
    let learned = folder("fake-learned");
    learned_day(&learned);
    let before = std::fs::read(learned.join(PAGING_FILE)).unwrap();
    on_paused_time(async {
        let memory = Arc::new(FakeSystemMemory::default());
        memory.push(pressure(100));
        let t0 = Instant::now();
        let quiet = start(&memory, Reading::Fake, &empty, AutoOr::Auto, t0);
        let reading = start(&memory, Reading::Fake, &learned, AutoOr::Auto, t0);
        sleep_until(at(t0, 3_602.5)).await;
        let quiet = quiet.stop().await;
        let reading = reading.stop().await;
        assert_eq!(quiet.limits(), [5_000; 721], "no windows and no baseline: the default");
        assert_eq!(reading.limits(), [10_000; 721], "the machine-wide windows' limit");
        let usuals = (quiet.usuals().len(), reading.usuals().len());
        assert_eq!(usuals, (2, 2), "the first minute's and the hour's: an hour closed in each");
    });
    assert_eq!(files(&empty), Vec::<String>::new(), "nothing under an empty machine root");
    assert_eq!(files(&learned), [PAGING_FILE], "no samples, windows, hours or lock file");
    assert_eq!(std::fs::read(learned.join(PAGING_FILE)).unwrap(), before, "windows untouched");
    remove(&[empty, learned]);
}

#[test]
fn real_memory_appends_each_sample_and_one_window_per_30_s() {
    let root = folder("real");
    on_paused_time(async {
        let memory = Arc::new(FakeSystemMemory::default());
        for i in 0..14 {
            memory.push(pressure(i * 100));
        }
        let t0 = Instant::now();
        let running = start(&memory, Reading::Real, &root, AutoOr::Auto, t0);
        // A build holds slot 0 over the sample at 15 s only.
        sleep_until(at(t0, 12.5)).await;
        let slot = File::create(root.join("build-slot-0.lock")).unwrap();
        slot.lock().unwrap();
        sleep_until(at(t0, 17.5)).await;
        slot.unlock().unwrap();
        sleep_until(at(t0, 67.5)).await;
        let inputs = running.stop().await;
        assert_eq!(inputs.taken().len(), 14, "one input every 5 s from 0 to 65 s");
    });

    let samples: Vec<String> =
        std::fs::read_to_string(root.join(SAMPLES_FILE)).unwrap().lines().map(Into::into).collect();
    let expected: Vec<String> = (1..14_u64)
        .map(|i| {
            let held = i == 3;
            format!(
                "{{\"at_ms\": {}, \"avail_mb\": {}, \"headroom_mb\": 6000, \"paging_kb_s\": {}, \
                 \"slot_held\": {held}, \"src\": \"runtime\"}}",
                EPOCH_MS + i * 5_000,
                2_000 + i * 100,
                i * 100,
            )
        })
        .collect();
    assert_eq!(samples, expected, "every sample after the first, with the slot seen at 15 s");

    let store = Store::at(&root);
    let windows = store.paging_windows_at(EPOCH_MS + 70_000, 1).unwrap();
    let window = |at_s: u64, paging_kb_s, slot_held| PagingWindow {
        at_ms: EPOCH_MS + at_s * 1_000,
        paging_kb_s,
        slot_held,
        src: Source::Runtime,
    };
    assert_eq!(
        windows,
        [window(30, 350, true), window(60, 950, false)],
        "the samples from 5 to 30 s, then from 35 to 60 s; the one at 0 s starts the grid",
    );
    assert!(root.join(LOCK_FILE).exists(), "appended under the lock");
    remove(&[root]);
}

#[test]
fn a_second_runtime_beside_the_first_adds_no_duplicate_window() {
    let root = folder("two");
    on_paused_time(async {
        let memory = Arc::new(FakeSystemMemory::default());
        memory.push(pressure(400));
        let t0 = Instant::now();
        let first = start(&memory, Reading::Real, &root, AutoOr::Auto, t0);
        sleep_until(at(t0, 10.0)).await;
        let second = start(&memory, Reading::Real, &root, AutoOr::Auto, t0);
        sleep_until(at(t0, 312.5)).await;
        let first = first.stop().await;
        let second = second.stop().await;
        assert_eq!((first.taken().len(), second.taken().len()), (63, 61), "both sample");
    });
    let store = Store::at(&root);
    let windows = store.paging_windows_at(EPOCH_MS + 400_000, 1).unwrap();
    let ends: Vec<u64> = windows.iter().map(|w| (w.at_ms - EPOCH_MS) / 1_000).collect();
    assert_eq!(ends, (1..=10).map(|k| k * 30).collect::<Vec<_>>(), "the first runtime's alone");
    let samples = store.samples().unwrap();
    assert_eq!(samples.len(), 62 + 60, "each runtime's samples after its first");
    assert!(samples.iter().all(|s: &Sample| s.src == Source::Runtime), "from the runtime");
    remove(&[root]);
}

#[test]
fn a_real_runtime_reports_the_machine_wide_limit_and_a_setting_wins() {
    let root = folder("fresh");
    learned_day(&root);
    on_paused_time(async {
        let memory = Arc::new(FakeSystemMemory::default());
        memory.push(pressure(100));
        let t0 = Instant::now();
        let learned = start(&memory, Reading::Real, &root, AutoOr::Auto, t0);
        let set = start(&memory, Reading::Real, &root, AutoOr::Value(12_345), t0);
        sleep_until(at(t0, 2.5)).await;
        assert_eq!(learned.stop().await.limits(), [10_000], "learned from the PC's windows");
        assert_eq!(set.stop().await.limits(), [12_345], "memory.max_paging_kb_s as set");
    });
    remove(&[root]);
}

#[test]
fn the_auto_limit_is_computed_again_once_an_hour() {
    let root = folder("hourly");
    on_paused_time(async {
        let memory = Arc::new(FakeSystemMemory::default());
        memory.push(pressure(100));
        let t0 = Instant::now();
        let running = start(&memory, Reading::Fake, &root, AutoOr::Auto, t0);
        sleep_until(at(t0, 600.0)).await;
        let baseline = Baseline {
            measured_from: "2025-12-30".to_owned(),
            measured_to: "2025-12-30".to_owned(),
            samples: 17_280,
            slot_held_excluded: 0,
            slot0_paging_kb_s: 12_000,
            recheck_paging_kb_s: 24_000,
            headroom_floor_mb: 2_048,
        };
        Store::at(&root).write_baseline(&baseline).unwrap();
        sleep_until(at(t0, 3_602.5)).await;
        let limits = running.stop().await.limits();
        assert_eq!(limits.len(), 721, "a sample every 5 s for an hour");
        let (hour, after) = limits.split_at(720);
        assert!(hour.iter().all(|&kb_s| kb_s == 5_000), "the first hour keeps the default");
        assert_eq!(after, [12_000], "the baseline from the next hour on");
    });
    remove(&[root]);
}

#[test]
fn a_failed_limit_read_is_tried_again_at_the_next_sample() {
    let root = folder("unreadable");
    // A folder where the windows file should be: reading it fails, which is not "missing".
    std::fs::create_dir_all(root.join(PAGING_FILE)).unwrap();
    on_paused_time(async {
        let memory = Arc::new(FakeSystemMemory::default());
        memory.push(pressure(100));
        let t0 = Instant::now();
        let running = start(&memory, Reading::Fake, &root, AutoOr::Auto, t0);
        sleep_until(at(t0, 2.5)).await;
        std::fs::remove_dir(root.join(PAGING_FILE)).unwrap();
        learned_day(&root);
        sleep_until(at(t0, 7.5)).await;
        assert_eq!(running.stop().await.limits(), [5_000, 10_000], "read again 5 s later");
    });
    remove(&[root]);
}

#[test]
fn a_failed_sample_sends_nothing_and_the_next_one_goes() {
    let root = folder("failed");
    on_paused_time(async {
        let memory = Arc::new(FakeSystemMemory::default());
        let t0 = Instant::now();
        let running = start(&memory, Reading::Real, &root, AutoOr::Auto, t0);
        sleep_until(at(t0, 2.5)).await;
        assert_eq!(running.inputs.taken(), [], "the source had nothing at 0 s");
        memory.push(pressure(300));
        sleep_until(at(t0, 12.5)).await;
        assert_eq!(running.stop().await.taken().len(), 2, "the samples at 5 and 10 s");
    });
    let samples = Store::at(&root).samples().unwrap();
    let at: Vec<u64> = samples.iter().map(|s| s.at_ms - EPOCH_MS).collect();
    assert_eq!(at, [10_000], "the first reading that came starts the grid and is not written");
    remove(&[root]);
}

/// A source whose sample waits until the test opens its gate.
#[derive(Default)]
struct Stuck {
    entered: AtomicBool,
    open: Mutex<bool>,
    opened: Condvar,
}

impl SystemMemory for Stuck {
    fn sample(&self) -> Result<MemoryPressure, PlatformError> {
        self.entered.store(true, Ordering::SeqCst);
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        drop(self.opened.wait_while(open, |open| !*open));
        Ok(pressure(0))
    }
}

#[test]
fn a_stop_during_a_stuck_sample_ends_the_sampler_at_once() {
    let root = folder("stuck");
    let stuck = Arc::new(Stuck::default());
    on_paused_time(async {
        let sampler = MemorySampler {
            memory: Arc::<Stuck>::clone(&stuck),
            reading: Reading::Real,
            machine: Store::at(&root),
            max_paging_kb_s: AutoOr::Auto,
            plan_items_mb: Arc::default(),
            clock: Arc::new(Paused { start: Instant::now() }),
        };
        let running = launch(sampler, &root);
        while !stuck.entered.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        assert_eq!(running.stop().await.taken(), [], "stopped while the sample hangs");
        // The runtime waits for its blocking pool when it is dropped.
        *stuck.open.lock().unwrap() = true;
        stuck.opened.notify_all();
    });
    remove(&[root]);
}

#[test]
fn uneven_ticks_never_get_a_window_refused() {
    let root = folder("uneven");
    let store = Store::at(&root);
    let mut window = Window::default();
    // Ticks a few ms early or late, a gap of 10 s, and one of 70 s.
    let ticks = [
        0, 5_004, 9_998, 15_001, 20_003, 24_997, 29_999, 35_002, 40_000, 45_006, 50_001, 54_998,
        59_997, 70_000, 75_000, 80_000, 85_000, 90_001, 160_000, 165_000,
    ];
    let mut closed = Vec::new();
    for (i, ms) in ticks.into_iter().enumerate() {
        let kb_s = u32::try_from(i).unwrap() * 10;
        if let Some(w) = window.add(MonoTime(ms * 1_000_000), EPOCH_MS + ms, kb_s, false) {
            assert!(store.append_paging(&w, &RealClock).unwrap(), "{} refused", w.at_ms);
            closed.push(((w.at_ms - EPOCH_MS) / 1_000, w.paging_kb_s));
        }
    }
    assert_eq!(
        closed,
        [(30, 35), (60, 95), (90, 150), (150, 180)],
        "stamped on the grid: 5 to 29.999 s, 35 to 59.997 s, 70 to 90.001 s, then 160 s alone",
    );
    remove(&[root]);
}

#[test]
fn real_memory_writes_one_summary_per_hour_and_a_second_runtime_adds_none() {
    let root = folder("hours");
    let store = Store::at(&root);
    // 23 hours of history: one short of the usual memory's 24.
    for hours_before in (0..23).rev() {
        assert!(store.append_hour(&past_hour(hours_before, 3_000), &RealClock).unwrap());
    }
    let (first, second) = on_paused_time(async {
        let memory = Arc::new(FakeSystemMemory::default());
        memory.push(pressure(400));
        let t0 = Instant::now();
        let mut owner = sampler(&memory, Reading::Real, &root, AutoOr::Auto, t0);
        owner.plan_items_mb = Arc::new(AtomicU32::new(700));
        let first = launch(owner, &root);
        // Between the first runtime's ticks, so the two never wait on each other's lock.
        sleep_until(at(t0, 12.5)).await;
        let mut beside = sampler(&memory, Reading::Real, &root, AutoOr::Auto, t0);
        beside.plan_items_mb = Arc::new(AtomicU32::new(900));
        let second = launch(beside, &root);
        sleep_until(at(t0, 7_214.0)).await;
        (first.stop().await, second.stop().await)
    });

    let hours = store.hours_at(EPOCH_MS + 7_300_000, 7).unwrap();
    assert_eq!(hours.len(), 25, "the history and two hours, none from the second runtime");
    let ours = HourSummary {
        at_ms: EPOCH_MS + 3_600_000,
        avail_p10_mb: 2_400,
        avail_p50_mb: 2_400,
        avail_p90_mb: 2_400,
        headroom_p10_mb: 6_000,
        paging_p75_kb_s: 400,
        plan_items_mb: 700,
        slot_held_pct: 0,
        samples: 720,
        src: Source::Runtime,
    };
    assert_eq!(
        hours[23..],
        [ours, HourSummary { at_ms: EPOCH_MS + 7_200_000, ..ours }],
        "the first runtime's hours from 5 s to 3,600 s and on to 7,200 s",
    );

    let first_minute =
        UsualMemory { hours: 0, available_mb: 2_400, plan_items_mb: 700, headroom_p10_mb: 6_000 };
    let learned = |hours| UsualMemory {
        hours,
        available_mb: 3_000,
        plan_items_mb: 500,
        headroom_p10_mb: 5_000,
    };
    assert_eq!(
        first.usuals(),
        [first_minute, learned(24), learned(25)],
        "the first minute's until the hour it wrote made 24, then the file's after each hour",
    );
    assert_eq!(
        second.usuals(),
        [UsualMemory { plan_items_mb: 900, ..first_minute }, learned(24), learned(25)],
        "the runtime beside it reads the same file",
    );
    remove(&[root]);
}

#[test]
fn the_usual_memory_comes_from_the_file_at_start_once_it_has_24_hours() {
    let learned = folder("usual-learned");
    let empty = folder("usual-empty");
    let store = Store::at(&learned);
    for hours_before in (0..30).rev() {
        let mut hour = past_hour(hours_before, 3_000 + u32::try_from(hours_before).unwrap() * 10);
        // Under 360 readings: this hour does not count.
        if hours_before == 5 {
            hour.samples = 359;
        }
        assert!(store.append_hour(&hour, &RealClock).unwrap());
    }
    on_paused_time(async {
        let steady = Arc::new(FakeSystemMemory::default());
        steady.push(pressure(0));
        let varied = Arc::new(FakeSystemMemory::default());
        for available in [2_000, 2_600, 2_300] {
            varied.push(MemoryPressure { available_mb: available, ..pressure(0) });
        }
        let t0 = Instant::now();
        let from_file = start(&steady, Reading::Fake, &learned, AutoOr::Auto, t0);
        let from_minute = start(&varied, Reading::Fake, &empty, AutoOr::Auto, t0);
        sleep_until(at(t0, 2.5)).await;
        let file_usual = UsualMemory {
            hours: 29,
            available_mb: 3_080,
            plan_items_mb: 500,
            headroom_p10_mb: 5_000,
        };
        assert_eq!(from_file.inputs.usuals(), [file_usual], "read at the first reading");
        assert_eq!(from_minute.inputs.usuals(), [], "nothing until the first minute is over");
        sleep_until(at(t0, 57.5)).await;
        assert_eq!(from_minute.inputs.usuals(), [], "55 s in, the minute is not over");
        sleep_until(at(t0, 62.5)).await;
        assert_eq!(from_file.stop().await.usuals(), [file_usual], "the minute changes nothing");
        assert_eq!(
            from_minute.stop().await.usuals(),
            [UsualMemory {
                hours: 0,
                available_mb: 2_600,
                plan_items_mb: 0,
                headroom_p10_mb: 6_000
            }],
            "the highest available reading of the minute, sent as it ends",
        );
    });
    assert_eq!(files(&empty), Vec::<String>::new(), "read only");
    remove(&[learned, empty]);
}

#[test]
fn a_usual_memory_the_queue_refuses_goes_again_with_the_next_sample() {
    let root = folder("usual-refused");
    on_paused_time(async {
        let memory = Arc::new(FakeSystemMemory::default());
        memory.push(pressure(0));
        let t0 = Instant::now();
        let running = start(&memory, Reading::Fake, &root, AutoOr::Auto, t0);
        running.inputs.refuse_usual.store(true, Ordering::SeqCst);
        sleep_until(at(t0, 62.5)).await;
        assert_eq!(running.inputs.usuals(), [], "refused at 60 s");
        sleep_until(at(t0, 72.5)).await;
        let inputs = running.stop().await;
        assert_eq!(inputs.usuals().len(), 1, "sent at 65 s, and only once");
        let at_65_s = inputs.all().iter().position(|input| matches!(input, Input::Machine(_)));
        assert_eq!(at_65_s, Some(14), "after the memory inputs from 0 to 65 s");
    });
    remove(&[root]);
}

#[test]
fn a_failed_usual_memory_read_is_tried_again_at_the_next_sample() {
    let root = folder("usual-unreadable");
    // A folder where the hours file should be: reading it fails, which is not "missing".
    std::fs::create_dir_all(root.join(HOURS_FILE)).unwrap();
    on_paused_time(async {
        let memory = Arc::new(FakeSystemMemory::default());
        memory.push(pressure(0));
        let t0 = Instant::now();
        let running = start(&memory, Reading::Fake, &root, AutoOr::Auto, t0);
        sleep_until(at(t0, 2.5)).await;
        assert_eq!(running.inputs.usuals(), [], "nothing read at start");
        std::fs::remove_dir(root.join(HOURS_FILE)).unwrap();
        let store = Store::at(&root);
        for hours_before in (0..24).rev() {
            assert!(store.append_hour(&past_hour(hours_before, 3_000), &RealClock).unwrap());
        }
        sleep_until(at(t0, 62.5)).await;
        let file_usual = UsualMemory {
            hours: 24,
            available_mb: 3_000,
            plan_items_mb: 500,
            headroom_p10_mb: 5_000,
        };
        assert_eq!(
            running.stop().await.usuals(),
            [file_usual],
            "read again at 5 s and sent then; the first minute's figure is not needed",
        );
    });
    remove(&[root]);
}

#[test]
fn an_hour_stamped_just_ahead_of_the_clock_counts_at_once() {
    let root = folder("ahead");
    let store = Store::at(&root);
    for hours_before in (0..23).rev() {
        assert!(store.append_hour(&past_hour(hours_before, 3_000), &RealClock).unwrap());
    }
    let memory = Arc::new(FakeSystemMemory::default());
    memory.push(pressure(400));
    // The sample steps below carry their own times; the clock is never read.
    let setup = sampler(&memory, Reading::Real, &root, AutoOr::Auto, Instant::now());
    let mut sampling = Sampling::new(setup);
    let mut usuals = Vec::new();
    // Each reading 2 s before its 5 s mark, so the hour closes with the one at 3,598 s and is
    // stamped with its end, 2 s after that reading.
    for i in 0..=720_u64 {
        let ms = if i == 0 { 0 } else { i * 5_000 - 2_000 };
        let wall = WallTime(i64::try_from((EPOCH_MS + ms) * 1_000).unwrap());
        let (_, usual) = sampling.step(MonoTime(ms * 1_000_000), wall).unwrap();
        usuals.extend(usual.map(|usual| (ms / 1_000, usual.hours)));
    }
    let newest = store.hours_at(EPOCH_MS + 3_600_000, 1).unwrap().last().map(|hour| hour.at_ms);
    assert_eq!(newest, Some(EPOCH_MS + 3_600_000), "stamped with the hour's end, 2 s ahead");
    assert_eq!(usuals, [(58, 0), (3_598, 24)], "the hour just written makes 24 at once");
    remove(&[root]);
}
