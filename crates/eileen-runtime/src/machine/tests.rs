//! The machine profile's component on paused tokio time, against WP0's fixture probe and a
//! machine root in a temporary folder (WP2 acceptance 14). Every check happens between two
//! pieces of work, so no check races the one it looks at.

use std::fs::File;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eileen_buildguard::samples::Store;
use eileen_contracts::core_io::{Effect, Input, MachineCmd, MachineEvent};
use eileen_contracts::ids::{Envelope, MonoTime, SessionId, TraceCtx, WallTime};
use eileen_contracts::jobs::MemoryPressure;
use eileen_contracts::machine::{
    AudioFacts, BenchConditions, BenchKind, BenchResult, MachineBench, MachineClass, MachineFacts,
    MachinePlan, PLAN_VERSION, PowerState, UsualMemory,
};
use eileen_contracts::ports::{
    Backpressure, Component, ComponentCtx, ComponentError, EffectSource, InputSink, ShutdownSignal,
};
use eileen_platform::{
    Deadline, FakeMachineProbe, FakeSystemMemory, FixtureMachine, MachineChange, MachineProbe,
    PlatformError, Subscription,
};
use eileen_stdx::clock::{Clock, ManualClock};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until, timeout};

use super::{BENCH_FILE, FACTS_FILE, LOAD_EVERY, MachineProfile, PLAN_FILE, Probing};

/// 2026-01-01T00:00:00Z in microseconds, the manual clock's wall time at its start.
const EPOCH_US: i64 = 1_767_225_600_000_000;

/// Every input the component sent, and whether to refuse the next facts as a full queue would.
#[derive(Clone, Default)]
struct Inputs {
    taken: Arc<Mutex<Vec<Input>>>,
    refuse_facts: Arc<AtomicBool>,
}

impl InputSink for Inputs {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        assert_eq!(input.seq, 0, "the driver stamps seq");
        let facts = matches!(input.body, Input::Machine(MachineEvent::Facts(_)));
        if facts && self.refuse_facts.swap(false, Ordering::SeqCst) {
            return Err(Backpressure { capacity: 1 });
        }
        self.taken.lock().unwrap_or_else(PoisonError::into_inner).push(input.body);
        Ok(())
    }
}

impl Inputs {
    /// Each input as `F` for facts, with its power state, or `L` for a load.
    fn kinds(&self) -> Vec<String> {
        let taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner).clone();
        taken.iter().map(kind).collect()
    }

    fn all(&self) -> Vec<Input> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

fn kind(input: &Input) -> String {
    let Input::Machine(event) = input else { panic!("not a machine input: {input:?}") };
    if let MachineEvent::Facts(facts) = event {
        return format!("F battery={}", facts.power.on_battery);
    }
    if let MachineEvent::Bench(bench) = event {
        return format!("B {:?}", bench.kind);
    }
    let MachineEvent::Load { cpu_busy_pct, build_slot_held, .. } = event else {
        panic!("not facts or a load: {event:?}")
    };
    format!("L {cpu_busy_pct}% slot={build_slot_held}")
}

/// The effects a test sends.
struct Effects(mpsc::Receiver<Envelope<Effect>>);

impl EffectSource for Effects {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(self.0.recv())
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
    effects: mpsc::Sender<Envelope<Effect>>,
    stop: watch::Sender<bool>,
    task: JoinHandle<Result<(), ComponentError>>,
}

impl Running {
    /// Asks the component to stop and checks it does, cleanly.
    async fn stop(self) -> Inputs {
        self.stop.send_replace(true);
        let ended = timeout(LOAD_EVERY, self.task).await.expect("the component stops when asked");
        assert_eq!(ended.unwrap(), Ok(()), "a clean stop");
        self.inputs
    }

    async fn send(&self, effect: Effect) {
        let envelope = Envelope {
            seq: 0,
            at: WallTime(0),
            mono: MonoTime(0),
            ctx: TraceCtx::default(),
            body: effect,
        };
        self.effects.send(envelope).await.unwrap();
    }
}

/// Starts the component over `probe` with `root` as the machine root, stamping from `clock`.
fn launch(
    probe: &Arc<FakeMachineProbe>,
    probing: Probing,
    root: &Path,
    clock: &Arc<ManualClock>,
) -> Running {
    let profile = MachineProfile {
        probe: Arc::<FakeMachineProbe>::clone(probe),
        probing,
        machine: Store::at(root),
        memory: memory(),
        disk_read_file: None,
        clock: Arc::<ManualClock>::clone(clock),
    };
    start(profile, root)
}

/// Runs `profile` as the driver would, with a fresh data directory under `root`.
fn start(profile: MachineProfile, root: &Path) -> Running {
    let inputs = Inputs::default();
    let (effects, received) = mpsc::channel(4);
    let (stop, stopped) = watch::channel(false);
    let ctx = ComponentCtx {
        inputs: Box::new(inputs.clone()),
        effects: Box::new(Effects(received)),
        data_dir: root.join("fresh-data-dir"),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(Stop(stopped)),
    };
    let task = eileen_rt::task::spawn("machine-profile-test", Box::new(profile).start(ctx));
    Running { inputs, effects, stop, task }
}

/// An empty folder that stands for `%LOCALAPPDATA%\eileen`.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("eileen-machine-{}-{name}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    dir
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

/// A memory source that always reads 2,500 MB available.
fn memory() -> Arc<FakeSystemMemory> {
    let memory = FakeSystemMemory::default();
    memory.push(MemoryPressure {
        available_mb: 2_500,
        commit_headroom_mb: 6_000,
        paging_kb_s: 0,
        paging_limit_kb_s: 0,
        largest_process: None,
    });
    Arc::new(memory)
}

fn manual_clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(WallTime(EPOCH_US)))
}

/// The fixture's facts as the probe reads them, stamped as the component stamps them.
fn as_read(machine: &FixtureMachine, read_at: WallTime, probe_ms: u32) -> MachineFacts {
    MachineFacts {
        read_at,
        probe_ms,
        audio: AudioFacts::default(),
        execution_providers: Vec::new(),
        ..machine.facts.clone()
    }
}

fn plan() -> MachinePlan {
    MachinePlan {
        v: PLAN_VERSION,
        at: WallTime(EPOCH_US),
        class: MachineClass::Tight,
        usual: UsualMemory {
            hours: 24,
            available_mb: 1_300,
            plan_items_mb: 500,
            headroom_p10_mb: 4_000,
        },
        reserve_mb: 1_024,
        budget_mb: 776,
        choices: Vec::new(),
        staged: Vec::new(),
        paused: Vec::new(),
        summary: "This PC is tight on memory.".to_owned(),
    }
}

/// Runs `test` on a paused current-thread runtime.
fn on_paused_time(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(test);
}

/// The instant `seconds` after `start`.
fn at(start: Instant, seconds: f64) -> Instant {
    start + Duration::from_secs_f64(seconds)
}

#[test]
fn a_real_probe_writes_the_facts_at_start_and_sends_them_before_the_load() {
    let root = folder("start");
    let probe = Arc::new(FakeMachineProbe::new(FixtureMachine::owners_shape()));
    let power = PowerState { has_battery: true, on_battery: false, battery_saver: false };
    probe.set_load(12, power);
    on_paused_time(async {
        let clock = manual_clock();
        probe.set_probe_time(Arc::clone(&clock), Duration::from_millis(150));
        let t0 = Instant::now();
        let running = launch(&probe, Probing::Real, &root, &clock);
        sleep_until(at(t0, 0.5)).await;
        let expected = as_read(&probe.machine(), WallTime(EPOCH_US), 150);
        let facts = Input::Machine(MachineEvent::Facts(Box::new(expected.clone())));
        let load =
            Input::Machine(MachineEvent::Load { cpu_busy_pct: 12, power, build_slot_held: false });
        assert_eq!(
            running.stop().await.all(),
            [facts, load],
            "the facts stamped when the read began, with its 150 ms, then the load",
        );
        let written = std::fs::read_to_string(root.join(FACTS_FILE)).unwrap();
        let written: MachineFacts = toml::from_str(&written).unwrap();
        assert_eq!(written, expected, "machine/facts.toml holds what the core got");
    });
    assert_eq!(files(&root), [FACTS_FILE], "no partial file left behind");
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn changes_reported_together_are_read_once_and_sent_at_once() {
    let root = folder("change");
    let probe = Arc::new(FakeMachineProbe::new(FixtureMachine::one_class_laptop()));
    let mut plugged_in = probe.machine().facts;
    plugged_in.power.on_battery = false;
    probe.set_facts(plugged_in);
    probe.set_load(5, probe.machine().facts.power);
    on_paused_time(async {
        let t0 = Instant::now();
        let running = launch(&probe, Probing::Real, &root, &manual_clock());
        sleep_until(at(t0, 10.0)).await;
        let mut unplugged = probe.machine().facts;
        unplugged.power.on_battery = true;
        probe.set_facts(unplugged);
        probe.change(MachineChange::PowerSource);
        probe.change(MachineChange::BatterySaver);
        probe.change(MachineChange::Displays);
        sleep_until(at(t0, 10.5)).await;
        assert_eq!(
            running.inputs.kinds(),
            ["F battery=false", "L 5% slot=false", "F battery=true"],
            "three changes, one read, within half a second",
        );
        sleep_until(at(t0, 30.5)).await;
        assert_eq!(running.stop().await.kinds().len(), 4, "then only the load at 30 s");
        assert_eq!(probe.watchers(), 0, "the watch ended with the component");
    });
    let written = std::fs::read_to_string(root.join(FACTS_FILE)).unwrap();
    let written: MachineFacts = toml::from_str(&written).unwrap();
    assert!(written.power.on_battery, "the file holds the latest reading");
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn the_load_goes_every_30_s_with_whether_a_build_slot_is_held() {
    let root = folder("load");
    let probe = Arc::new(FakeMachineProbe::new(FixtureMachine::desktop()));
    probe.set_load(37, probe.machine().facts.power);
    on_paused_time(async {
        let t0 = Instant::now();
        let running = launch(&probe, Probing::Fake, &root, &manual_clock());
        // A build holds slot 1 over the load at 30 s only.
        sleep_until(at(t0, 25.0)).await;
        let slot = File::create(root.join("build-slot-1.lock")).unwrap();
        slot.lock().unwrap();
        sleep_until(at(t0, 35.0)).await;
        slot.unlock().unwrap();
        sleep_until(at(t0, 60.5)).await;
        assert_eq!(
            running.stop().await.kinds(),
            ["F battery=false", "L 37% slot=false", "L 37% slot=true", "L 37% slot=false"],
            "at 0, 30 and 60 s",
        );
    });
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn a_plan_is_written_whole_for_a_real_probe_only() {
    let real = folder("plan-real");
    let fake = folder("plan-fake");
    let probe = Arc::new(FakeMachineProbe::new(FixtureMachine::owners_shape()));
    on_paused_time(async {
        let t0 = Instant::now();
        let clock = manual_clock();
        let real_one = launch(&probe, Probing::Real, &real, &clock);
        let fake_one = launch(&probe, Probing::Fake, &fake, &clock);
        sleep_until(at(t0, 1.0)).await;
        for running in [&real_one, &fake_one] {
            running.send(Effect::Machine(MachineCmd::WritePlan(plan()))).await;
            running.send(Effect::Machine(MachineCmd::Bench { kinds: Vec::new() })).await;
        }
        probe.change(MachineChange::Displays);
        sleep_until(at(t0, 31.5)).await;
        let from_real = real_one.stop().await.kinds();
        let from_fake = fake_one.stop().await.kinds();
        assert_eq!(from_real, from_fake, "the same inputs either way");
        assert_eq!(from_real.len(), 4, "facts at start and after the change, and two loads");
    });
    let written = std::fs::read_to_string(real.join(PLAN_FILE)).unwrap();
    assert_eq!(toml::from_str::<MachinePlan>(&written).unwrap(), plan(), "the plan as sent");
    assert_eq!(files(&real), [FACTS_FILE, PLAN_FILE], "no partial file left behind");
    assert_eq!(files(&fake), Vec::<String>::new(), "a fake probe writes nothing");
    for root in [real, fake] {
        drop(std::fs::remove_dir_all(root));
    }
}

#[test]
fn a_read_past_its_deadline_is_tried_again_with_the_next_load() {
    let root = folder("deadline");
    let probe = Arc::new(FakeMachineProbe::new(FixtureMachine::owners_shape()));
    on_paused_time(async {
        let clock = manual_clock();
        probe.set_probe_time(Arc::clone(&clock), Duration::from_secs(3));
        let t0 = Instant::now();
        let running = launch(&probe, Probing::Real, &root, &clock);
        sleep_until(at(t0, 0.5)).await;
        assert_eq!(running.inputs.kinds(), ["L 0% slot=false"], "3 s is past the 2 s deadline");
        probe.set_probe_time(Arc::clone(&clock), Duration::from_millis(100));
        sleep_until(at(t0, 30.5)).await;
        let inputs = running.inputs.all();
        let kinds: Vec<String> = inputs.iter().map(kind).collect();
        assert_eq!(kinds, ["L 0% slot=false", "F battery=false", "L 0% slot=false"]);
        let Input::Machine(MachineEvent::Facts(facts)) = &inputs[1] else { panic!("not facts") };
        assert_eq!(facts.probe_ms, 100, "the read that worked");
        // A change whose read fails is tried again with the next load as well.
        probe.set_probe_time(Arc::clone(&clock), Duration::from_secs(3));
        let mut unplugged = probe.machine().facts;
        unplugged.power.on_battery = true;
        probe.set_facts(unplugged);
        probe.change(MachineChange::PowerSource);
        sleep_until(at(t0, 40.5)).await;
        assert_eq!(running.inputs.kinds().len(), 3, "the read after the change failed");
        probe.set_probe_time(Arc::clone(&clock), Duration::from_millis(100));
        sleep_until(at(t0, 60.5)).await;
        assert_eq!(
            running.stop().await.kinds()[3..],
            ["F battery=true", "L 0% slot=false"],
            "read again at 60 s",
        );
    });
    assert_eq!(files(&root), [FACTS_FILE], "written once read");
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn facts_the_queue_refuses_go_again_with_the_next_load() {
    let root = folder("refused");
    let probe = Arc::new(FakeMachineProbe::new(FixtureMachine::owners_shape()));
    on_paused_time(async {
        let t0 = Instant::now();
        let running = launch(&probe, Probing::Fake, &root, &manual_clock());
        running.inputs.refuse_facts.store(true, Ordering::SeqCst);
        sleep_until(at(t0, 30.5)).await;
        assert_eq!(
            running.stop().await.kinds(),
            ["L 0% slot=false", "F battery=false", "L 0% slot=false"],
            "refused at start, read and sent again at 30 s",
        );
    });
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn the_component_ends_when_its_effects_close_and_stops_watching() {
    let root = folder("closed");
    let probe = Arc::new(FakeMachineProbe::new(FixtureMachine::desktop()));
    on_paused_time(async {
        let t0 = Instant::now();
        let Running { effects, task, stop, .. } =
            launch(&probe, Probing::Fake, &root, &manual_clock());
        sleep_until(at(t0, 0.5)).await;
        assert_eq!(probe.watchers(), 1, "watching while it runs");
        drop(effects);
        let ended = timeout(Duration::from_secs(1), task).await.expect("it ends");
        assert_eq!(ended.unwrap(), Ok(()), "a clean end");
        assert_eq!(probe.watchers(), 0, "the watch ended with it");
        drop(stop);
    });
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn a_failed_write_is_tried_again_with_the_next_load() {
    let root = folder("unwritable");
    // A folder where the facts file should be: the rename over it fails.
    std::fs::create_dir_all(root.join(FACTS_FILE)).unwrap();
    let probe = Arc::new(FakeMachineProbe::new(FixtureMachine::owners_shape()));
    on_paused_time(async {
        let t0 = Instant::now();
        let running = launch(&probe, Probing::Real, &root, &manual_clock());
        sleep_until(at(t0, 0.5)).await;
        assert_eq!(running.inputs.kinds().len(), 2, "the facts and the load go all the same");
        assert_eq!(files(&root), Vec::<String>::new(), "no partial file left behind");
        std::fs::remove_dir(root.join(FACTS_FILE)).unwrap();
        sleep_until(at(t0, 30.5)).await;
        let inputs = running.stop().await.all();
        let Input::Machine(MachineEvent::Facts(sent)) = &inputs[0] else { panic!("not facts") };
        let written = std::fs::read_to_string(root.join(FACTS_FILE)).unwrap();
        let written: MachineFacts = toml::from_str(&written).unwrap();
        assert_eq!(&written, &**sent, "written at 30 s, as sent at start");
    });
    assert_eq!(files(&root), [FACTS_FILE], "no partial file left behind");
    drop(std::fs::remove_dir_all(&root));
}

/// The fixture probe, which reports a change during the next read when asked to, as the OS can
/// while a slow read runs.
struct ChangingProbe {
    inner: Arc<FakeMachineProbe>,
    change_during_read: AtomicBool,
}

impl MachineProbe for ChangingProbe {
    fn facts(&self, deadline: Deadline) -> Result<MachineFacts, PlatformError> {
        if self.change_during_read.swap(false, Ordering::SeqCst) {
            self.inner.change(MachineChange::Displays);
        }
        self.inner.facts(deadline)
    }

    fn load(&self) -> Result<(u8, PowerState), PlatformError> {
        self.inner.load()
    }

    fn watch(
        &self,
        sink: Box<dyn Fn(MachineChange) + Send + Sync>,
    ) -> Result<Subscription, PlatformError> {
        self.inner.watch(sink)
    }
}

#[test]
fn a_change_during_a_read_gives_one_more_read() {
    let root = folder("during");
    let inner = Arc::new(FakeMachineProbe::new(FixtureMachine::desktop()));
    let probe = Arc::new(ChangingProbe {
        inner: Arc::clone(&inner),
        change_during_read: AtomicBool::new(false),
    });
    on_paused_time(async {
        let t0 = Instant::now();
        let profile = MachineProfile {
            probe: Arc::<ChangingProbe>::clone(&probe),
            probing: Probing::Fake,
            machine: Store::at(&root),
            memory: memory(),
            disk_read_file: None,
            clock: manual_clock(),
        };
        let running = start(profile, &root);
        sleep_until(at(t0, 10.0)).await;
        probe.change_during_read.store(true, Ordering::SeqCst);
        inner.change(MachineChange::Displays);
        sleep_until(at(t0, 10.5)).await;
        assert_eq!(
            running.stop().await.kinds(),
            ["F battery=false", "L 0% slot=false", "F battery=false", "F battery=false"],
            "the change that came while the read ran gets a read of its own",
        );
    });
    drop(std::fs::remove_dir_all(&root));
}

/// A manual clock that moves 1 ms each time its monotonic time is read, so a benchmark takes
/// time to run.
struct Ticking(ManualClock);

impl Clock for Ticking {
    fn mono(&self) -> MonoTime {
        let now = self.0.mono();
        self.0.advance(Duration::from_millis(1));
        now
    }

    fn wall(&self) -> WallTime {
        self.0.wall()
    }
}

/// What each profile sent when asked for an `Asr` benchmark and `DiskRead` twice, one second
/// after its start: each run is a probing, a machine root, a memory source and a model file.
fn bench_runs(
    probe: &Arc<FakeMachineProbe>,
    runs_on: Vec<(Probing, &Path, Arc<FakeSystemMemory>, Option<PathBuf>)>,
) -> Vec<Vec<Input>> {
    let mut sent = Vec::new();
    on_paused_time(async {
        let t0 = Instant::now();
        let mut runs = Vec::new();
        for (probing, root, memory, disk_read_file) in runs_on {
            let profile = MachineProfile {
                probe: Arc::<FakeMachineProbe>::clone(probe),
                probing,
                machine: Store::at(root),
                memory,
                disk_read_file,
                clock: Arc::new(Ticking(ManualClock::new(WallTime(EPOCH_US)))),
            };
            runs.push(start(profile, root));
        }
        sleep_until(at(t0, 1.0)).await;
        let asr = BenchKind::Asr { engine: "nemotron".to_owned(), threads: 2 };
        for running in &runs {
            let kinds = vec![asr.clone(), BenchKind::DiskRead, BenchKind::DiskRead];
            running.send(Effect::Machine(MachineCmd::Bench { kinds })).await;
        }
        sleep_until(at(t0, 1.5)).await;
        for running in runs {
            sent.push(running.stop().await.all());
        }
    });
    sent
}

#[test]
fn disk_read_runs_on_request_and_only_a_real_probe_keeps_what_it_could_measure() {
    let real = folder("bench-real");
    let fake = folder("bench-fake");
    let unknown = folder("bench-unknown");
    let failing = folder("bench-failing");
    let model = real.join("model.onnx");
    std::fs::write(&model, vec![7_u8; 3 * 1024 * 1024]).unwrap();
    let probe = Arc::new(FakeMachineProbe::new(FixtureMachine::owners_shape()));
    let power = PowerState { has_battery: true, on_battery: true, battery_saver: false };
    probe.set_load(40, power);
    let sent = bench_runs(
        &probe,
        vec![
            (Probing::Real, &real, memory(), Some(model.clone())),
            (Probing::Fake, &fake, memory(), Some(model.clone())),
            (Probing::Real, &unknown, Arc::default(), Some(model)),
            (Probing::Real, &failing, memory(), None),
        ],
    );
    let kinds: Vec<String> = sent[0].iter().map(kind).collect();
    assert_eq!(
        kinds,
        [
            "F battery=false",
            "L 40% slot=false",
            "B Asr { engine: \"nemotron\", threads: 2 }",
            "B DiskRead",
        ],
        "a result for every kind asked for, each once",
    );
    let bench = |input: &Input| {
        let Input::Machine(MachineEvent::Bench(bench)) = input else { panic!("not a bench") };
        bench.clone()
    };
    let asr_failed = BenchResult::Failed {
        reason: "the speech process's benchmarks are not connected yet".to_owned(),
    };
    assert_eq!(bench(&sent[0][2]).result, asr_failed, "the core never waits for a speech kind");
    let disk = bench(&sent[0][3]);
    let conditions = BenchConditions {
        available_mb: 2_500,
        cpu_busy_pct: 40,
        on_battery: true,
        eileen_version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    assert_eq!(disk.conditions, conditions, "the last load and a fresh memory reading");
    assert_eq!((disk.took_ms, disk.result), (5, BenchResult::Read { mb_s: 600 }), "3 MB in 5 ms");
    let without_memory = bench(&sent[2][3]).conditions;
    assert_eq!(without_memory.available_mb, 0, "sent with what it has");
    let no_model = BenchResult::Failed { reason: "no model file is installed yet".to_owned() };
    assert_eq!(bench(&sent[3][3]).result, no_model, "a failure goes to the core");

    let lines = std::fs::read_to_string(real.join(BENCH_FILE)).unwrap();
    for line in lines.lines() {
        let written: MachineBench = serde_json::from_str(line).unwrap();
        assert_eq!(written.kind, BenchKind::DiskRead, "only what the runtime measured");
    }
    assert_eq!(lines.lines().count(), 1, "one line for the DiskRead");
    assert_eq!(files(&fake), Vec::<String>::new(), "a fake probe writes nothing");
    assert!(!unknown.join(BENCH_FILE).exists(), "no file for a result without its memory reading");
    assert!(!failing.join(BENCH_FILE).exists(), "a failure never stands in for a good result");
    for root in [real, fake, unknown, failing] {
        drop(std::fs::remove_dir_all(root));
    }
}
