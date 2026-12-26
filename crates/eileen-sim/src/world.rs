//! The `World`: the real core among simulated parts, in virtual time.
//!
//! Each step takes one input, wraps it in an [`Envelope`] with the next `seq` and the virtual
//! time, calls `Core::step`, applies the effects to the simulated parts, checks every
//! invariant, writes one line of the step log and feeds the trace hash. The parts: timers the
//! core set, the speech process with its life and the playback device, a scripted brain and
//! scripted worker sessions ([`crate::parts`]), the PC with its memory, paging, CPU load and
//! power and a heavy app that grows and closes ([`crate::pc`]), read into `Input::Memory`
//! every 5 s, the bus with one slow subscriber, the HUD's last state, the supervised
//! children's lives (invariant 8), and the span collector ([`crate::collect`]), which keeps
//! every span and log line the core produces on the simulator's thread for invariant 13, and
//! knows by them which question the core waits for (invariant 19).
//! What the parts answer is scheduled at virtual times, and [`World::advance`] delivers it,
//! the timers and the memory readings, in time order, running the device's 10 ms callbacks as
//! time passes. Invariants 2, 3 and 9 follow every input, effect and callback as it happens,
//! so a seeded run checks them after every step without keeping the audio trace.
//!
//! A world a test builds is fault-free; a seeded run switches the fault points of
//! [`crate::faults`] on ([`World::set_faults`]), and every fault that fires is recorded with its
//! step. One of them restarts the core from its snapshot ([`World::restart_core`]), and every
//! child of the old core goes with it, as the supervisor's kill-on-close Job Objects have them.
//! The brain's pace comes from the profile, drawn from the world's own random stream, apart from
//! the core's and the generator's.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::{self, Write as _};

use eileen_contracts::bus::BusEvent;
use eileen_contracts::config::{Config, Proposal, SettingChange, SettingSpecView, ValidationError};
use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, PlaybackEvent, TimerId};
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainSlot, WorkerCmd, WorkerEvent};
use eileen_contracts::hud::HudState;
use eileen_contracts::ids::{Envelope, MonoTime, SpeakId, TraceCtx, WallTime, WorkerSessionId};
use eileen_contracts::jobs::MemoryPressure;
use eileen_contracts::ports::SettingsValidator;
use eileen_contracts::record::{FaultRecord, InputRecord};
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};
use eileen_core::{Core, CoreConfig, CorePorts};
use eileen_stdx::rng::CoreRng;
use serde_json::Value;
use tracing::subscriber::DefaultGuard;
use tracing_subscriber::layer::SubscriberExt as _;

use crate::collect::Collector;
use crate::faults::Faults;
use crate::hash::TraceHash;
use crate::invariants::{
    self, AudioEvent, AudioRecord, AudioWatch, CallWatch, ChildEvent, ChildRecord, Delivery,
    Violation,
};
use crate::parts::Brain as BrainPart;
use crate::parts::judge::Judge;
use crate::parts::{
    BrainReply, BrainTurn, CALLBACK_MS, Child, Device, Due, HUD_LOAD_MS, Outage, Process, Speech,
    WorkerFault, Workers, paid,
};
use crate::pc::{EileenUse, Load, MEMORY_SAMPLE_MS, Pc};
use crate::profile::Profile;
use crate::resolver::SimResolver;
use restart::Facts;

mod restart;

/// The wall clock the world starts at: 2026-01-01T00:00:00Z, in microseconds. Wall time only
/// stamps envelopes; nothing in a run depends on today's date.
const EPOCH_US: i64 = 1_767_225_600_000_000;
/// Nanoseconds in a millisecond, for `MonoTime`.
const NS_PER_MS: u64 = 1_000_000;
/// The width of the step log's input column.
const INPUT_COLUMN: usize = 32;

/// Whether the world's fault point `$site` fires in the step `$world` is taking: `buggify!`
/// draws in a seeded run, a replay fires what its records name, and a world a test drives by
/// hand fires nothing ([`Faults`]). Every site is listed in [`crate::faults::SITES`].
macro_rules! fault {
    ($world:ident, $site:literal) => {
        $world.faults.hit($world.seq, $site, eileen_stdx::buggify!($site))
    };
}

mod hud;

/// The settings validator the simulated core uses. `eileen-sim` may not depend on
/// `eileen-config` (BUILD.md section 3.1), so it carries its own; like the stub, it refuses
/// every change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SimSettings;

impl SettingsValidator for SimSettings {
    fn validate(
        &self,
        _current: &Config,
        _changes: &[SettingChange],
    ) -> Result<Proposal, ValidationError> {
        Err(ValidationError {
            key: String::new(),
            line: None,
            message: "the simulator refuses setting changes".to_owned(),
        })
    }

    fn specs(&self) -> &[SettingSpecView] {
        &[]
    }
}

/// The bus with one slow subscriber: a bounded queue it drains a few events per step. When the
/// queue is full an event is dropped and counted, and the next event that fits is preceded by
/// a `Lagged` notice with the count.
#[derive(Debug)]
struct Bus {
    queue: VecDeque<Delivery>,
    capacity: usize,
    drain: usize,
    missed: u64,
    delivered: Vec<Delivery>,
}

impl Bus {
    const fn new(capacity: usize, drain: usize) -> Self {
        Self { queue: VecDeque::new(), capacity, drain, missed: 0, delivered: Vec::new() }
    }

    fn publish(&mut self, seq: u64) {
        let room = self.capacity.saturating_sub(self.queue.len());
        match (room, self.missed) {
            (0, _) => self.missed = self.missed.saturating_add(1),
            (1, 1..) => {
                // Room for the notice only: it counts this event too.
                self.queue.push_back(Delivery::Lagged(self.missed.saturating_add(1)));
                self.missed = 0;
            }
            (_, 0) => self.queue.push_back(Delivery::Event(seq)),
            (_, missed) => {
                self.queue.push_back(Delivery::Lagged(missed));
                self.queue.push_back(Delivery::Event(seq));
                self.missed = 0;
            }
        }
    }

    fn take(&mut self) {
        for _ in 0..self.drain {
            let Some(item) = self.queue.pop_front() else { break };
            self.delivered.push(item);
        }
    }
}

/// What a step did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepOutcome {
    /// The step's line of the step log.
    pub line: String,
    /// The invariant it broke, if any.
    pub violation: Option<Violation>,
}

/// The core among simulated parts.
pub struct World {
    profile: Profile,
    now_ms: u64,
    seq: u64,
    steps: u32,
    core: Core,
    core_rng: CoreRng,
    id_rng: CoreRng,
    timers: BTreeMap<u64, MonoTime>,
    due: Due,
    speech: Speech,
    /// The judge of speech without the name, in the speech process.
    judge: Judge,
    device: Device,
    brain: BrainPart,
    workers: Workers,
    /// The PC: memory, paging, CPU load, power and the heavy app.
    pc: Pc,
    /// When the next memory reading is due, ms.
    next_reading_ms: u64,
    /// Worker sessions started and not yet exited, which hold memory.
    sessions: BTreeSet<WorkerSessionId>,
    /// Job deadlines, terminal states and time without a live worker (invariant 4).
    jobs: invariants::JobWatch,
    /// The primary brain's life (invariant 8).
    brain_life: invariants::BrainWatch,
    /// Each job's latest saved state, the IDs each core minted, and the jobs a restarted
    /// core must interrupt (invariants 5 and 12).
    rows: invariants::RowWatch,
    /// The seed, the core's settings and its resolver, to build the core again at a restart.
    seed: u64,
    config: CoreConfig,
    resolver: SimResolver,
    /// What the PC is doing that the runtime tells a new core: other audio playing, and
    /// another app using the microphone.
    facts: Facts,
    /// How many times the core has restarted.
    core_restarts: u32,
    /// Where the running core's bus events start in `published`: an utterance the old core
    /// was speaking ended with it (invariant 10).
    core_events_from: usize,
    /// The fault points and every fault that fired.
    faults: Faults,
    /// The random numbers the parts draw their pace from (the brain's delays and dispatches).
    parts_rng: CoreRng,
    /// The utterances the speech process holds, which playback events may name (invariant 10).
    speech_queue: Vec<SpeakId>,
    /// The supervised children's lives (invariant 8).
    children: Vec<ChildRecord>,
    /// The HUD state the core sent last.
    hud: Option<HudState>,
    /// The HUD's process, which a core without a HUD never starts.
    hud_process: Child,
    effects: Vec<Envelope<Effect>>,
    published: Vec<Envelope<BusEvent>>,
    /// The inputs, effects and playback callbacks in time order, kept when a test asks for
    /// them ([`World::record_audio`]).
    audio: Option<Vec<AudioRecord>>,
    /// Invariants 2, 3 and 9 over the running core's inputs, effects and callbacks.
    sound: AudioWatch,
    /// Invariant 9 checks routing even in runs that do not record audio.
    calls: CallWatch,
    /// Invariant 11 over the running core's inputs and effects.
    speeds: invariants::SpeedsWatch,
    /// Invariant 19 over the running core's effects and the brain's events.
    questions: invariants::QuestionWatch,
    /// Its part about paid credits, which wait for the user's yes.
    credits: invariants::CreditsWatch,
    /// Invariant 20 over the running core's inputs and effects.
    unnamed: invariants::UnnamedWatch,
    bus: Bus,
    inputs: Vec<InputRecord>,
    log: String,
    hash: TraceHash,
    collector: Collector,
    _trace: DefaultGuard,
}

impl fmt::Debug for World {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("World")
            .field("profile", &self.profile.name)
            .field("now_ms", &self.now_ms)
            .field("seq", &self.seq)
            .field("steps", &self.steps)
            .finish_non_exhaustive()
    }
}

impl World {
    /// A world around a fresh core with the default [`SimResolver`], its random numbers seeded
    /// from `seed`. Spans and log lines on this thread go to the world's collector until it is
    /// dropped.
    #[must_use]
    pub fn new(profile: Profile, seed: u64) -> Self {
        Self::with_resolver(profile, seed, SimResolver::default())
    }

    /// A world whose core resolves intents with `resolver`, and has a HUD where the profile has.
    #[must_use]
    pub fn with_resolver(profile: Profile, seed: u64, resolver: SimResolver) -> Self {
        let config = CoreConfig { hud: profile.hud, ..CoreConfig::default() };
        Self::build(profile, seed, resolver, config)
    }

    /// A fresh world with the given core settings and the default resolver.
    #[must_use]
    pub fn with_config(profile: Profile, seed: u64, config: CoreConfig) -> Self {
        Self::build(profile, seed, SimResolver::default(), config)
    }

    fn build(profile: Profile, seed: u64, resolver: SimResolver, config: CoreConfig) -> Self {
        let calls = CallWatch::new(&config);
        let core = Core::new(config.clone(), ports(resolver.clone()), None);
        let collector = Collector::default();
        let subscriber = tracing_subscriber::registry().with(collector.layer());
        let trace = tracing::subscriber::set_default(subscriber);
        // Two streams from the seed: the core's, and the one the generator mints IDs from, so a
        // replay, which mints none, hands the core the same numbers the run did.
        let mut core_rng = CoreRng::from_seed(seed);
        let id_rng = core_rng.fork();
        // The input buffer of a seeded run takes the third stream, so the parts take the fourth.
        let mut parts_rng = CoreRng::from_seed(seed);
        for _ in 0..3 {
            parts_rng.jump();
        }
        let mut due = Due::default();
        if profile.media_at_start {
            due.schedule(0, Input::Activity(ActivityEvent::OtherAudio { playing: true }));
        }
        let brain = BrainPart::started(&mut due);
        let pc = Pc::new(&profile.pc, profile.eileen);
        let bus = Bus::new(
            usize::try_from(profile.bus_subscriber_capacity).unwrap_or(usize::MAX),
            usize::try_from(profile.bus_subscriber_drain).unwrap_or(usize::MAX),
        );
        Self {
            profile,
            now_ms: 0,
            seq: 0,
            steps: 0,
            core,
            core_rng,
            id_rng,
            timers: BTreeMap::new(),
            due,
            speech: Speech::default(),
            judge: Judge::default(),
            device: Device::new(),
            brain,
            workers: Workers::default(),
            pc,
            next_reading_ms: MEMORY_SAMPLE_MS,
            sessions: BTreeSet::new(),
            jobs: invariants::JobWatch::default(),
            brain_life: invariants::BrainWatch::default(),
            rows: invariants::RowWatch::default(),
            seed,
            config,
            resolver,
            facts: Facts::default(),
            core_restarts: 0,
            core_events_from: 0,
            faults: Faults::off(),
            parts_rng,
            speech_queue: Vec::new(),
            children: Vec::new(),
            hud: None,
            hud_process: Child::new(SidecarId::Hud, HUD_LOAD_MS),
            effects: Vec::new(),
            published: Vec::new(),
            audio: None,
            sound: AudioWatch::default(),
            calls,
            speeds: invariants::SpeedsWatch::default(),
            questions: invariants::QuestionWatch::default(),
            credits: invariants::CreditsWatch::default(),
            unnamed: invariants::UnnamedWatch::default(),
            bus,
            inputs: Vec::new(),
            log: String::new(),
            hash: TraceHash::default(),
            collector,
            _trace: trace,
        }
    }

    /// The profile.
    #[must_use]
    pub const fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Virtual time, ms since the run began.
    #[must_use]
    pub const fn now_ms(&self) -> u64 {
        self.now_ms
    }

    /// Steps taken.
    #[must_use]
    pub const fn steps(&self) -> u32 {
        self.steps
    }

    /// Utterances the simulated speech process holds, which playback events may name.
    #[must_use]
    pub fn speaking(&self) -> &[SpeakId] {
        &self.speech_queue
    }

    /// The bus events published so far.
    #[must_use]
    pub fn published(&self) -> &[Envelope<BusEvent>] {
        &self.published
    }

    /// Every effect the core emitted so far, in order.
    #[must_use]
    pub fn effects(&self) -> &[Envelope<Effect>] {
        &self.effects
    }

    /// Keeps the audio trace. Tests opt in from the first step so seeded runs need not keep
    /// every playback callback; the world checks invariants 2, 3 and 9 either way.
    pub fn record_audio(&mut self) {
        self.audio.get_or_insert_with(Vec::new);
    }

    /// Every input and effect since [`World::record_audio`], with each playback callback while
    /// the device holds an utterance and the first one after it holds none, in time order, as
    /// invariants 2, 3 and 9 read them; empty when the trace is not kept.
    #[must_use]
    pub fn audio(&self) -> &[AudioRecord] {
        self.audio.as_deref().unwrap_or_default()
    }

    /// Follows a record of the audio path for invariants 2, 3 and 9, and keeps it in the trace.
    fn note(&mut self, event: AudioEvent) {
        self.sound.follow(self.now_ms, &event);
        self.keep(event);
    }

    /// Keeps a record in the audio trace, when it is kept.
    fn keep(&mut self, event: AudioEvent) {
        if let Some(audio) = self.audio.as_mut() {
            audio.push(AudioRecord { at_ms: self.now_ms, event });
        }
    }

    /// The simulated playback device.
    #[must_use]
    pub const fn device(&self) -> &Device {
        &self.device
    }

    /// The simulated speech process.
    #[must_use]
    pub const fn speech(&self) -> &Speech {
        &self.speech
    }

    /// The HUD state the core sent last.
    #[must_use]
    pub const fn hud(&self) -> Option<&HudState> {
        self.hud.as_ref()
    }

    /// The simulated PC.
    #[must_use]
    pub const fn pc(&self) -> &Pc {
        &self.pc
    }

    /// Which of Eileen's processes hold memory now.
    #[must_use]
    pub fn eileen_use(&self) -> EileenUse {
        EileenUse {
            speech: matches!(self.speech.process(), Process::Loading | Process::Up | Process::Hung),
            workers: u32::try_from(self.sessions.len()).unwrap_or(u32::MAX),
            brains: self.brain.running(),
        }
    }

    /// The memory reading the runtime would send now.
    #[must_use]
    pub fn memory(&self) -> MemoryPressure {
        self.pc.reading(self.now_ms, self.eileen_use())
    }

    /// The CPU load and power now.
    #[must_use]
    pub fn load(&self) -> Load {
        self.pc.load(self.now_ms)
    }

    /// Switches the fault points to `faults`: [`Faults::live`] for a seeded run,
    /// [`Faults::scripted`] for a replay, [`Faults::every`] for a test that breaks one part.
    pub fn set_faults(&mut self, faults: Faults) {
        self.faults = faults;
    }

    /// Every fault that fired so far, each with the step it fired in.
    #[must_use]
    pub fn faults(&self) -> &[FaultRecord] {
        self.faults.records()
    }

    /// How many times the core has restarted so far.
    #[must_use]
    pub const fn core_restarts(&self) -> u32 {
        self.core_restarts
    }

    /// The supervised children's lives so far.
    #[must_use]
    pub fn children(&self) -> &[ChildRecord] {
        &self.children
    }

    /// The speech process hangs: it sends nothing more until the core has it killed.
    pub fn hang_speech(&mut self) {
        let event = match self.speech.process() {
            Process::Up => ChildEvent::Hung,
            Process::Loading => ChildEvent::Stuck,
            Process::Off | Process::Hung | Process::Dead => return,
        };
        self.speech.hang(&mut self.due);
        self.child(SidecarId::Speech, event);
    }

    /// The speech process crashes: the supervisor reports its exit now, and the utterances it
    /// held that never reached the device are gone with it.
    pub fn crash_speech(&mut self) {
        self.speech.crash(self.now_ms, &mut self.due);
        self.speech_gone();
    }

    /// Gives the speech process a judge of speech without the name, from its next start on.
    pub const fn set_judge(&mut self, judge: Judge) {
        self.judge = judge;
    }

    /// Makes every later load of the speech process never send `Ready` (`true`), or finish
    /// again (`false`).
    pub const fn stick_speech_loads(&mut self, stuck: bool) {
        self.speech.stick_loads(stuck);
    }

    /// Makes the supervisor report each later kill of the speech process `ms` after it, as a
    /// slow hang dump would.
    pub const fn slow_speech_exits(&mut self, ms: u64) {
        self.speech.slow_exits(ms);
    }

    /// The speech process ended: it holds no utterance now, and the device plays on only what
    /// it was given.
    fn speech_gone(&mut self) {
        let playing = self.device.speaking();
        self.speech_queue.retain(|queued| playing.contains(queued));
    }

    /// Makes every worker turn's work from now on take `ms`, so jobs run side by side.
    pub const fn set_worker_ms(&mut self, ms: u64) {
        self.workers.set_work_ms(ms);
    }

    /// Makes the calls to the model of each worker's turn from now on go as `outage` says.
    pub const fn set_worker_outage(&mut self, outage: Outage) {
        self.workers.set_outage(outage);
    }

    /// Queues the scripted brain's reply to the next turn it is sent.
    pub fn script_brain(&mut self, reply: BrainReply) {
        self.brain.script(reply);
    }

    /// The decoded inputs so far, as a `SimRegression` records them.
    #[must_use]
    pub fn inputs(&self) -> &[InputRecord] {
        &self.inputs
    }

    /// The step log so far.
    #[must_use]
    pub fn log(&self) -> &str {
        &self.log
    }

    /// The trace hash so far: the step log, every input and every effect.
    #[must_use]
    pub const fn hash(&self) -> u64 {
        self.hash.value()
    }

    /// The random numbers the generator mints IDs with (the core has its own stream).
    pub const fn id_rng(&mut self) -> &mut CoreRng {
        &mut self.id_rng
    }

    /// Moves virtual time forward by up to `ms`, running the device's 10 ms callbacks, and
    /// returns the first input due on the way: a part's answer, a memory reading or a timer,
    /// which the next step should deliver. Time stops at the millisecond that input is due,
    /// between callbacks too, so a timer fires on time; with nothing due it moves the whole way
    /// and returns `None`.
    pub fn advance(&mut self, ms: u64) -> Option<Input> {
        if let Some(input) = self.take_due() {
            return Some(input);
        }
        let target = self.now_ms.saturating_add(ms);
        while self.now_ms < target {
            let next_tick =
                (self.now_ms / CALLBACK_MS).saturating_add(1).saturating_mul(CALLBACK_MS);
            let due = self.next_due_ms().filter(|at| *at > self.now_ms);
            self.now_ms = due.map_or(next_tick, |due| due.min(next_tick)).min(target);
            if self.now_ms == next_tick {
                // While the device holds nothing, which is most of a run, the trace keeps only
                // the first callback: the one after a stop or a mute, which invariants 2 and 9
                // judge. A paused utterance's empty callbacks all stay, being the silence
                // invariant 2 checks.
                let idle = self.audio.is_some() && self.device.speaking().is_empty();
                let handed = self.device.callback(self.now_ms, &mut self.due);
                let idle_again = idle && self.audio().last().is_some_and(
                    |record| matches!(&record.event, AudioEvent::Callback(last) if last.is_empty()),
                );
                let callback = AudioEvent::Callback(handed);
                self.sound.follow(self.now_ms, &callback);
                if !idle_again {
                    self.keep(callback);
                }
            }
            if let Some(input) = self.take_due() {
                return Some(input);
            }
        }
        None
    }

    /// The millisecond the next timer, part's answer or memory reading is due.
    fn next_due_ms(&self) -> Option<u64> {
        let timer = self.timers.values().map(|at| at.0.div_ceil(NS_PER_MS)).min();
        [timer, self.due.next_at(), Some(self.next_reading_ms)].into_iter().flatten().min()
    }

    /// How long until the earliest timer the core set is due, ms (0 when one is due).
    #[must_use]
    pub fn until_next_timer(&self) -> Option<u64> {
        let at = self.timers.values().min()?;
        Some(at.0.div_ceil(NS_PER_MS).saturating_sub(self.now_ms))
    }

    /// Delivers everything due within `ms` of virtual time, one step each, and returns the
    /// steps' outcomes.
    pub fn settle(&mut self, ms: u64) -> Vec<StepOutcome> {
        let target = self.now_ms.saturating_add(ms);
        let mut outcomes = Vec::new();
        while let Some(input) = self.advance(target.saturating_sub(self.now_ms)) {
            outcomes.push(self.step(input));
        }
        outcomes
    }

    /// The earliest timer or part's answer due now; a timer goes first only when it is due
    /// strictly earlier. The sound of a clause comes before the word that it is ready, so a lost
    /// device says first that it takes none.
    fn take_due(&mut self) -> Option<Input> {
        let now = self.mono();
        let timer = self
            .timers
            .iter()
            .filter(|(_, at)| **at <= now)
            .min_by_key(|(id, at)| (**at, **id))
            .map(|(id, at)| (*id, *at));
        let item = self.due.next_at().filter(|at| *at <= self.now_ms);
        let reading = Some(self.next_reading_ms).filter(|at| *at <= self.now_ms);
        // A memory reading goes first only when it is due strictly before the rest.
        if let Some(at) = reading
            && timer.is_none_or(|(_, timer_at)| at.saturating_mul(NS_PER_MS) < timer_at.0)
            && item.is_none_or(|item| at < item)
        {
            self.next_reading_ms = at.saturating_add(MEMORY_SAMPLE_MS);
            return Some(Input::Memory(self.memory()));
        }
        let timer_first = match (timer, item) {
            (Some((_, at)), Some(item)) => at.0 < item.saturating_mul(NS_PER_MS),
            (Some(_), None) => true,
            (None, _) => false,
        };
        if timer_first && let Some((id, _)) = timer {
            self.timers.remove(&id);
            return Some(Input::Timer(TimerId(id)));
        }
        if let Some(Input::Voice(VoiceEvent::ClauseReady { speak, .. })) =
            self.due.peek(self.now_ms)
            && self.device.stalls(*speak)
        {
            return Some(Input::Playback(PlaybackEvent::Stalled));
        }
        self.due.pop(self.now_ms)
    }

    /// Moves to a recorded input's time, running the device's callbacks on the way, as the run
    /// did, so a replay judges invariants 2, 3 and 9 as the run judged them. What the parts
    /// scheduled is discarded, because the recording supplies the inputs to the core.
    pub fn set_time(&mut self, mono: MonoTime) {
        let target = mono.0 / NS_PER_MS;
        while self.advance(target.saturating_sub(self.now_ms)).is_some() {}
    }

    /// A record that broke invariant 2, 3 or 9 since the last step, between steps: the device's
    /// callbacks run as time passes, and the next step reports it.
    #[must_use]
    pub const fn pending_violation(&self) -> Option<&Violation> {
        self.sound.broken()
    }

    /// One step: `input` into the core at the current virtual time.
    pub fn step(&mut self, input: Input) -> StepOutcome {
        self.seq = self.seq.saturating_add(1);
        self.steps = self.steps.saturating_add(1);
        let (mono, at) = (self.mono(), self.wall());
        let ctx = TraceCtx { turn: turn_of(&input), ..TraceCtx::default() };
        let label = label_of(&input);
        let record = InputRecord { seq: self.seq, mono, at, ctx, input: input.clone() };
        self.hash.record(&serde_json::to_vec(&record).unwrap_or_default());
        self.apply_input(&input);
        self.calls.input(&input);
        self.speeds.input(&input);
        self.questions.input(self.now_ms, &input);
        self.credits.input(self.now_ms, at, &input);
        self.unnamed.input(&input);
        self.jobs.input(&input);
        self.note(AudioEvent::Input(input.clone()));
        self.inputs.push(record);
        let envelope = Envelope { seq: self.seq, at, mono, ctx, body: input };
        let mut effects = Vec::new();
        self.core.step(mono, &mut self.core_rng, envelope, &mut effects);
        let count = effects.len();
        let first_effect = self.effects.len();
        for effect in effects {
            self.hash.record(&serde_json::to_vec(&effect).unwrap_or_default());
            self.apply_effect(effect);
        }
        if !fault!(self, "sim.bus.stall") {
            self.bus.take();
        }
        self.faults.sync(self.seq);
        let violation = self.check(first_effect);
        let status =
            violation.as_ref().map_or_else(|| "ok".to_owned(), |v| format!("FAIL {}", v.number));
        let line = format_line(self.steps, self.now_ms, &label, count, &status);
        self.log.push_str(&line);
        self.log.push('\n');
        self.hash.record(line.as_bytes());
        StepOutcome { line, violation }
    }

    const fn mono(&self) -> MonoTime {
        MonoTime(self.now_ms.saturating_mul(NS_PER_MS))
    }

    fn wall(&self) -> WallTime {
        let us = i64::try_from(self.now_ms.saturating_mul(1_000)).unwrap_or(i64::MAX);
        WallTime(EPOCH_US.saturating_add(us))
    }

    /// Before the core sees an input, deliver clause samples to the device, retire drained
    /// utterances and those with no clause, record child exits and pass `Ready` and heartbeats
    /// to the process they came from. Machine events go straight to the core.
    fn apply_input(&mut self, input: &Input) {
        match input {
            Input::Playback(PlaybackEvent::Drained { speak }) => {
                self.speech_queue.retain(|queued| queued != speak);
                self.device.forget(*speak);
            }
            Input::Voice(VoiceEvent::ClauseReady { speak, clause, samples, .. }) => {
                self.device.clause_ready(*speak, *clause, *samples);
            }
            Input::Playback(PlaybackEvent::Stalled) => self.device.lose(),
            Input::Playback(PlaybackEvent::DeviceChanged) => {
                self.device.found(self.now_ms, &mut self.due);
            }
            Input::Voice(VoiceEvent::SpeakDone { speak })
                if !self.device.speaking().contains(speak) =>
            {
                // Done with no clause on the device: nothing of it will ever play.
                self.speech_queue.retain(|queued| queued != speak);
            }
            Input::Sidecar(child, SidecarEvent::Exited { .. }) => {
                self.child(*child, ChildEvent::Down);
            }
            Input::Brain(event @ BrainEvent::Exited { which, instance, .. }) => {
                self.brain_life.event(self.now_ms, event);
                self.brain.exited(*which, *instance);
            }
            Input::Sidecar(SidecarId::Speech, event) => {
                self.speech.delivered(self.now_ms, event, &mut self.due);
                self.judge.delivered(self.now_ms, event, &mut self.due);
                if matches!(event, SidecarEvent::Heartbeat) && self.speech.process() == Process::Up
                {
                    if fault!(self, "sim.speech.crash") {
                        self.crash_speech();
                    } else if fault!(self, "sim.speech.hang") {
                        self.hang_speech();
                    }
                }
            }
            Input::Sidecar(SidecarId::Hud, event) => self.hud_event(event),
            Input::Worker(session, WorkerEvent::Exited { .. }) => {
                self.sessions.remove(session);
            }
            Input::Memory(_) => {
                if fault!(self, "sim.core.restart") {
                    self.restart_core();
                }
            }
            Input::Activity(ActivityEvent::OtherAudio { playing }) => {
                self.facts.other_audio = *playing;
            }
            Input::Activity(ActivityEvent::MicInUseElsewhere(taken)) => {
                self.facts.mic_elsewhere = *taken;
            }
            Input::Playback(_)
            | Input::Voice(_)
            | Input::Sidecar(..)
            | Input::Brain(_)
            | Input::Worker(..)
            | Input::Hook(..)
            | Input::ToolCall(_)
            | Input::ToolResult(..)
            | Input::Learn(_)
            | Input::User(_)
            | Input::Activity(_)
            | Input::Settings(_)
            | Input::Store(_)
            | Input::Timer(_)
            | Input::Machine(_) => {}
        }
    }

    /// Notes an event in a child's life.
    fn child(&mut self, child: SidecarId, event: ChildEvent) {
        self.children.push(ChildRecord { at_ms: self.now_ms, child, event });
    }

    fn apply_effect(&mut self, effect: Envelope<Effect>) {
        let now = self.now_ms;
        self.note(AudioEvent::Effect(effect.body.clone()));
        self.questions.effect(now, &effect, self.brain.instance(BrainSlot::Primary));
        self.credits.effect(now, &effect);
        self.unnamed.effect(now, &effect);
        match &effect.body {
            Effect::Emit(event) => {
                self.bus.publish(effect.seq);
                let published = Envelope {
                    seq: effect.seq,
                    at: effect.at,
                    mono: effect.mono,
                    ctx: effect.ctx,
                    body: event.clone(),
                };
                self.published.push(published);
            }
            Effect::Speech(cmd) => {
                if let SpeechCmd::Speak { speak, .. } = cmd
                    && !self.speech_queue.contains(speak)
                {
                    self.speech_queue.push(*speak);
                }
                if let SpeechCmd::Cancel { speak } = cmd {
                    self.speech_queue.retain(|queued| queued != speak);
                }
                self.speech.command(now, cmd, &mut self.due);
                if self.speech.process() == Process::Up {
                    self.judge.command(now, cmd, &mut self.due);
                }
            }
            Effect::Audio(cmd) => self.device.command(now, cmd, &mut self.due),
            Effect::Brain(cmd) => {
                let pace = match cmd {
                    BrainCmd::Turn { .. } => self.brain_turn(),
                    BrainCmd::Interrupt { .. }
                    | BrainCmd::Recycle { .. }
                    | BrainCmd::Promote { .. }
                    | BrainCmd::Start { .. }
                    | BrainCmd::Stop { .. } => BrainTurn::default(),
                };
                self.brain_life.command(now, cmd, self.brain.instance(BrainSlot::Primary));
                self.brain.command(now, cmd, pace, &mut self.due);
            }
            Effect::Worker(session, cmd) => self.worker_command(*session, cmd),
            Effect::Sidecar(child, cmd) => self.sidecar_command(*child, *cmd),
            Effect::Hud(state) => self.hud = Some((**state).clone()),
            Effect::SetTimer { id, at } => {
                self.timers.insert(id.0, *at);
            }
            Effect::CancelTimer(id) => {
                self.timers.remove(&id.0);
            }
            // The world records and hashes these effects until it models their components.
            Effect::Hook(..)
            | Effect::ToolForward { .. }
            | Effect::ToolReply { .. }
            | Effect::Learn(_)
            | Effect::Settings(_)
            | Effect::Persist(_)
            | Effect::Incident(_)
            | Effect::Notify(_)
            | Effect::Machine(_) => {}
        }
        self.effects.push(effect);
    }

    /// A worker command reaches the session: a `Start` holds memory until the session exits, and a
    /// `Bind` may crash or slow the session, or the calls to the model of the turn that it or a
    /// `Prompt` begins may get no answer or cost extra.
    fn worker_command(&mut self, session: WorkerSessionId, cmd: &WorkerCmd) {
        let fault = match cmd {
            WorkerCmd::Start(_) => {
                self.sessions.insert(session);
                WorkerFault::None
            }
            WorkerCmd::Bind(_) if fault!(self, "sim.worker.crash") => WorkerFault::Crash,
            WorkerCmd::Bind(_) if fault!(self, "sim.worker.slow") => WorkerFault::Slow,
            WorkerCmd::Bind(_) | WorkerCmd::Prompt { .. }
                if fault!(self, "sim.worker.no_answer") =>
            {
                let kind = self.parts_rng.below(Outage::KINDS);
                WorkerFault::NoAnswer(Outage::kind(kind, self.wall()))
            }
            WorkerCmd::Bind(_) | WorkerCmd::Prompt { .. } if fault!(self, "sim.worker.paid") => {
                WorkerFault::Paid(paid::kind(self.parts_rng.below(paid::KINDS), self.wall()))
            }
            WorkerCmd::Bind(_)
            | WorkerCmd::Prompt { .. }
            | WorkerCmd::Interrupt
            | WorkerCmd::SetBypass { .. }
            | WorkerCmd::Cancel
            | WorkerCmd::Recycle
            | WorkerCmd::RemoveWorktree
            | WorkerCmd::RestoreSnapshot { .. } => WorkerFault::None,
        };
        self.workers.command(self.now_ms, session, cmd, fault, &mut self.due);
    }

    /// The supervisor carries out a command for a child: the child's life is noted, and the
    /// process starts (slowly, when the fault fires), restarts or is killed.
    fn sidecar_command(&mut self, child: SidecarId, cmd: SidecarCmd) {
        let event = match cmd {
            SidecarCmd::Start => ChildEvent::Started,
            SidecarCmd::Restart => ChildEvent::Restarted,
            SidecarCmd::HangDumpThenKill => ChildEvent::Down,
        };
        self.child(child, event);
        match child {
            SidecarId::Speech => {}
            SidecarId::Hud => return self.hud_command(cmd),
            SidecarId::Desktop | SidecarId::Apps => return,
        }
        if cmd != SidecarCmd::HangDumpThenKill {
            if self.speech.loads_stuck() {
                self.child(child, ChildEvent::Stuck);
            }
            if fault!(self, "sim.speech.slow_load") {
                self.speech.slow_next_load();
            }
        }
        self.speech.sidecar(self.now_ms, cmd, &mut self.due);
        if cmd == SidecarCmd::HangDumpThenKill {
            self.speech_gone();
        }
    }

    /// How the brain answers the turn being sent: its pace drawn from the profile, and the
    /// faults that fire for it.
    fn brain_turn(&mut self) -> BrainTurn {
        let brain = self.profile.brain;
        let most = u64::from(brain.first_jitter_ms);
        let jitter = if most == 0 { 0 } else { self.parts_rng.below(most.saturating_add(1)) };
        let dispatch =
            brain.dispatch_pct > 0 && self.parts_rng.chance(u32::from(brain.dispatch_pct), 100);
        let stall = fault!(self, "sim.brain.stall").then_some(u64::from(brain.stall_ms));
        let fail = fault!(self, "sim.brain.fail");
        let no_start = fault!(self, "sim.brain.no_start");
        if no_start {
            self.brain.fail_next_start();
        }
        let crash = fault!(self, "sim.brain.crash") || no_start;
        let empty = fault!(self, "sim.brain.empty");
        let taken = stall.is_some() || fail || crash;
        let outage = (!taken && fault!(self, "sim.brain.no_answer"))
            .then(|| Outage::kind(self.parts_rng.below(Outage::KINDS), self.wall()));
        let paid = (!taken && outage.is_none() && fault!(self, "sim.brain.paid"))
            .then(|| paid::kind(self.parts_rng.below(paid::KINDS), self.wall()));
        BrainTurn {
            first_ms: u64::from(brain.first_ms).saturating_add(jitter),
            delta_ms: u64::from(brain.delta_ms),
            dispatch,
            stall_ms: stall,
            fail,
            crash,
            empty,
            outage,
            paid,
        }
    }

    /// Every invariant the world checks, in number order; the first broken one. This step's
    /// effects start at `first_effect`.
    fn check(&mut self, first_effect: usize) -> Option<Violation> {
        // Invariants 4, 5, 11, 12 and 19 run every step, whatever comes before them, as their
        // watches follow the jobs, the answers, the IDs and the questions. Invariants 2, 3 and 9
        // followed each record as it came.
        let step = self.effects.get(first_effect..).unwrap_or_default();
        let jobs = invariants::jobs_end_on_time(&mut self.jobs, self.now_ms, step, &self.sessions);
        let speeds = self.speeds.step(step);
        let restarts = invariants::restarts_interrupt_jobs_and_repeat_no_id(&mut self.rows, step);
        let graph = invariants::job_states_follow_the_graph(&mut self.rows, step);
        let questions = self.questions.check(self.now_ms, &self.collector.waiting(), &self.due);
        let credits = self.credits.check(self.now_ms);
        let unnamed = self.unnamed.check(self.now_ms);
        let queue_max = usize::try_from(self.profile.speech_queue_max).unwrap_or(usize::MAX);
        self.sound
            .broke(&[2, 3])
            .and(jobs)
            .and(graph)
            .and_then(|()| {
                invariants::bus_events_are_attributed(&self.published, &self.bus.delivered)
            })
            .and_then(|()| {
                invariants::children_restart_with_bounded_backoff(&self.children, self.now_ms)
            })
            .and_then(|()| self.brain_life.check(self.now_ms))
            .and_then(|()| self.sound.broke(&[9]))
            .and_then(|()| self.calls.call_turns_require_a_leading_name(step))
            .and_then(|()| {
                invariants::utterances_do_not_overlap(
                    self.published.get(self.core_events_from..).unwrap_or_default(),
                    self.speech_queue.len(),
                    queue_max,
                )
            })
            .and(speeds)
            .and(restarts)
            .and_then(|()| self.collector.check().map_or(Ok(()), Err))
            .and(questions)
            .and(credits)
            .and(unnamed)
            .err()
    }
}

/// The core's ports: the resolver given, and the world's own cleaner, settings validator and
/// skill engine.
fn ports(resolver: SimResolver) -> CorePorts {
    CorePorts {
        resolver: Box::new(resolver),
        cleaner: Box::new(eileen_dictation::Cleaner),
        settings: Box::new(SimSettings),
        skills: Box::new(eileen_skills::Engine),
    }
}

/// The turn an input belongs to, for its envelope's context.
const fn turn_of(input: &Input) -> Option<eileen_contracts::ids::TurnId> {
    let Input::Voice(event) = input else { return None };
    match event {
        VoiceEvent::SpeechStarted { turn, .. }
        | VoiceEvent::Partial { turn, .. }
        | VoiceEvent::SpeechEnded { turn }
        | VoiceEvent::EndOfTurn { turn, .. } => Some(*turn),
        VoiceEvent::Calibration(_)
        | VoiceEvent::BargeInWindow { .. }
        | VoiceEvent::ClauseReady { .. }
        | VoiceEvent::SpeakDone { .. }
        | VoiceEvent::Embedding { .. }
        | VoiceEvent::CheckResult { .. }
        | VoiceEvent::SpeakerMatch { .. }
        | VoiceEvent::Health { .. }
        | VoiceEvent::VoiceLost { .. }
        | VoiceEvent::Judge(_)
        | VoiceEvent::Judged { .. }
        | VoiceEvent::MicElsewhereAt { .. } => None,
    }
}

/// An input's name in the step log: its variant and, for an enum inside, that variant too, as
/// they are serialized (`voice.speech_started`, `user.set_mute`, `timer`).
#[must_use]
pub fn label_of(input: &Input) -> String {
    let Ok(Value::Object(outer)) = serde_json::to_value(input) else { return "?".to_owned() };
    let Some((name, inner)) = outer.into_iter().next() else { return "?".to_owned() };
    match inner {
        Value::Object(map) => match map.into_iter().next() {
            Some((variant, _)) => format!("{name}.{variant}"),
            None => name,
        },
        Value::String(variant) => format!("{name}.{variant}"),
        Value::Array(items) => match items.into_iter().find_map(|item| match item {
            Value::Object(map) => map.into_iter().next().map(|(variant, _)| variant),
            Value::String(variant) => Some(variant),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => None,
        }) {
            Some(variant) => format!("{name}.{variant}"),
            None => name,
        },
        Value::Null | Value::Bool(_) | Value::Number(_) => name,
    }
}

/// One line of the step log: step, virtual ms, the input, the effects it caused and the
/// invariants' status, in fixed-width columns.
#[must_use]
pub fn format_line(step: u32, now_ms: u64, input: &str, effects: usize, status: &str) -> String {
    let mut column: String = input.chars().take(INPUT_COLUMN).collect();
    while column.len() < INPUT_COLUMN {
        column.push(' ');
    }
    let mut line = String::new();
    // Writing to a String cannot fail.
    let _written: fmt::Result =
        write!(line, "{step:>6} {now_ms:>10} {column} {effects:>4} {status}");
    line
}

#[cfg(test)]
mod mute_press;
#[cfg(test)]
mod pronouns;

#[cfg(test)]
mod tests {
    use eileen_contracts::bus::{BusEvent, TurnRoute};
    use eileen_contracts::core_io::{ActivityEvent, Effect, Input, TimerId, UserInput};
    use eileen_contracts::harness::{BrainCmd, BrainSlot};
    use eileen_contracts::ids::{Envelope, Personal, TraceCtx, TurnId, WallTime};
    use eileen_contracts::speech::{TurnEndReason, VoiceEvent};

    use super::{Bus, World, format_line, label_of};
    use crate::invariants::Delivery;
    use crate::profile::Profile;

    #[test]
    fn the_step_log_has_fixed_columns() {
        let line = format_line(7, 1_234, "voice.speech_started", 0, "ok");
        assert_eq!(
            line, "     7       1234 voice.speech_started                0 ok",
            "step (6), virtual ms (10), input (32), effects (4), status"
        );
        let long = format_line(1, 0, &"x".repeat(40), 12, "FAIL 6");
        assert_eq!(
            long.len(),
            "     1          0 ".len() + 32 + " ".len() + 4 + " FAIL 6".len(),
            "{long}"
        );
    }

    #[test]
    fn inputs_are_labelled_by_their_variants() {
        assert_eq!(label_of(&Input::Timer(TimerId(3))), "timer", "a timer");
        assert_eq!(label_of(&Input::User(UserInput::SetMute(true))), "user.set_mute", "mute");
        assert_eq!(
            label_of(&Input::User(UserInput::Typed { text: Personal::new("hi".to_owned()) })),
            "user.typed",
            "typed text"
        );
        assert_eq!(label_of(&Input::User(UserInput::ToggleMute)), "user.toggle_mute", "toggle");
    }

    #[test]
    fn a_full_bus_drops_events_and_says_so_before_the_next() {
        let mut bus = Bus::new(2, 0);
        for seq in 1..=4 {
            bus.publish(seq);
        }
        assert_eq!(bus.missed, 2, "two events found the queue full");
        bus.drain = 2;
        bus.take();
        bus.publish(5);
        bus.drain = 2;
        bus.take();
        assert_eq!(
            bus.delivered,
            [Delivery::Event(1), Delivery::Event(2), Delivery::Lagged(2), Delivery::Event(5)],
            "the notice comes before the next event delivered"
        );
    }

    #[test]
    fn timers_fire_when_virtual_time_reaches_them() {
        let mut world = World::new(Profile::default_profile().unwrap(), 1);
        // Only the timers here: not the primary brain's `Ready`, due at once.
        world.due.drop_where(|input| matches!(input, Input::Brain(_)));
        world.timers.insert(9, eileen_contracts::ids::MonoTime(50_000_000));
        assert_eq!(world.advance(10), None, "10 ms: not yet");
        assert_eq!(world.advance(40), Some(Input::Timer(TimerId(9))), "50 ms: due");
        assert_eq!(world.advance(100), None, "fired once");
    }

    #[test]
    fn a_timer_between_callbacks_fires_at_its_own_millisecond() {
        let mut world = World::new(Profile::default_profile().unwrap(), 1);
        // Only the timers here: not the primary brain's `Ready`, due at once.
        world.due.drop_where(|input| matches!(input, Input::Brain(_)));
        // The decision on a pause at 51 ms is due 600 ms later, at 651 ms, between the callbacks
        // at 650 and 660 ms; invariant 2 allows it no later.
        world.timers.insert(4, eileen_contracts::ids::MonoTime(651_000_000));
        world.timers.insert(5, eileen_contracts::ids::MonoTime(652_500_000));
        assert_eq!(world.advance(1_000), Some(Input::Timer(TimerId(4))), "the first timer");
        assert_eq!(world.now_ms(), 651, "at its millisecond, not the next callback's");
        assert_eq!(world.advance(1_000), Some(Input::Timer(TimerId(5))), "the second timer");
        assert_eq!(world.now_ms(), 653, "at the first millisecond it is due by");
    }

    #[test]
    fn the_fault_points_written_here_are_exactly_the_known_sites() {
        // `buggify!` needs a literal, so each site is spelled at its `fault!` call; a typo there
        // would fire in a run and leave a regression that cannot replay.
        let written: std::collections::BTreeSet<&str> =
            [include_str!("world.rs"), include_str!("world/hud.rs")]
                .iter()
                .flat_map(|text| text.split("fault!(self, \"").skip(1))
                .filter_map(|after| after.split('"').next())
                .collect();
        assert!(!written.is_empty(), "the world has fault points");
        let known: std::collections::BTreeSet<&str> =
            crate::faults::SITES.iter().map(|(site, _)| *site).collect();
        assert_eq!(written, known, "every fault! call names a site in faults::SITES, and back");
    }

    #[test]
    fn a_step_keeps_every_invariant() {
        let mut world = World::new(Profile::default_profile().unwrap(), 1);
        let outcome = world.step(Input::User(UserInput::ToggleMute));
        assert_eq!(outcome.violation, None, "{outcome:?}");
        assert!(outcome.line.ends_with(" ok"), "{}", outcome.line);
        assert_eq!(world.inputs().len(), 1, "the input is recorded");
    }

    #[test]
    fn invariant_9_catches_a_silent_route_without_a_leading_name() {
        for text in ["mute", "mute, Eileen"] {
            let mut world = World::new(Profile::default_profile().unwrap(), 1);
            let turn = TurnId::from_parts(1, 1);
            world.step(Input::Activity(ActivityEvent::MicInUseElsewhere(true)));
            world.step(Input::Voice(VoiceEvent::SpeechStarted {
                turn,
                source: 0,
                replayed: false,
                frame: 0,
            }));
            world.step(Input::Activity(ActivityEvent::MicInUseElsewhere(false)));
            world.step(Input::Voice(VoiceEvent::EndOfTurn {
                turn,
                text: Personal::new(text.to_owned()),
                smart_turn_pct: 90,
                silence_ms: 250,
                asr_confidence_pct: 95,
                reason: TurnEndReason::SmartTurn,
                source: 0,
                level_db: -30,
                frame: 0,
            }));
            assert_eq!(world.check(0), None, "ignored by the real core");
            // A broken core routes the command without playing a sound.
            world.apply_effect(Envelope {
                seq: 100,
                at: WallTime(0),
                mono: world.mono(),
                ctx: TraceCtx { turn: Some(turn), ..TraceCtx::default() },
                body: Effect::Emit(BusEvent::TurnRouted {
                    route: TurnRoute::FastPath,
                    reason: "mute".to_owned(),
                }),
            });
            let violation = world.check(0).expect("a silent route still needs the name");
            assert_eq!(violation.number, 9, "{violation}");
        }
    }

    #[test]
    fn invariant_19_catches_a_question_that_nobody_ends() {
        let mut world = World::new(Profile::default_profile().unwrap(), 1);
        world.step(Input::User(UserInput::Typed { text: Personal::new("tell me".to_owned()) }));
        assert_eq!(world.check(0), None, "asked by the real core");
        // A broken core takes it back and tells nobody.
        world.apply_effect(Envelope {
            seq: 100,
            at: WallTime(0),
            mono: world.mono(),
            ctx: TraceCtx::default(),
            body: Effect::Brain(BrainCmd::Interrupt { slot: BrainSlot::Primary }),
        });
        let violation = world.check(0).expect("the question is lost");
        assert_eq!(violation.number, 19, "{violation}");
    }
}
