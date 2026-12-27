//! Eileen's decisions (BUILD.md sections 2.2 to 2.12 and 3.3.3): one state machine with one entry
//! point, [`Core::step`], that turns every [`Input`] into [`Effect`]s and performs no IO. This is
//! the minimal core that slice S1 wires (section 6.3, "First pull request"); the full
//! `Core::step` grows from it.
//!
//! # Owns
//!
//! - [`Core`]: turn-taking and barge-in (pause, then decide, then resume or stop), the addressee
//!   gate's minimal form (the name, what goes on after a pause with something said to her, the
//!   conversation window, a full built-in command, `beside`: fewer of those while a video or music
//!   plays, and `judge`: what a small model says of the rest), fast-path dispatch of mute, unmute,
//!   stop, cancel, "go on" and "what time is it", one brain turn at a time spoken clause by clause,
//!   jobs (one or a fan-out of up to eight workers, each with a cold worker session, routed by
//!   policy or the user's override, steered,
//!   rerouted, focused and cancelled by name or pronoun, and app tasks that track an app's render
//!   with its progress), mute, the completion announcement, the lives of the speech process and the
//!   HUD's (`life`: started on the first step, hang-dumped, killed and restarted with a bounded
//!   backoff when one stops answering) and the primary brain process's (restarted after an exit
//!   with the same backoff), deep answers and the HUD's microphone state, reply line, hint and
//!   panel (`hud`). Later: the rest of section 6.3's list, turns heard late first
//!   (`wp1/speech-late`).
//! - [`turn`]: the pure, cloneable turn-taking machine `Core::step` delegates to.
//! - The mute's number (`mute`): every change of the core's mute counts once, kept in the
//!   snapshot's counters, and the compare and set of a `UserInput::MutePress`: it unmutes only
//!   the mute whose number it names, every other press mutes, and the HUD state names the last
//!   press taken (`HudState::mute`, `docs/wp/WP2-runtime.md`, `wp2/press-answer`). A click on the
//!   HUD's mic button mutes, or ends the mute it names when the person's own hand made it.
//! - Her question about paid usage credits (`credits`, section 2.3): the limits of the plan that
//!   credits pay past, what the user said to each, and the question for the brain that waits. A job
//!   that waits keeps so in `job`.
//! - [`handoff`], pure and cloneable: handoffs to screen drivers (section 2.18), not used yet.
//! - [`lifecycle`], pure and cloneable: the job registry `Core::step` keeps, with the job states
//!   and their one legal graph, names, slugs and fan-out ordinals given at accept, the approval
//!   deadline, which job a request names (names, ordinals, kind and route words, pronouns), the
//!   focus job, a restart, and a coding job's checkout, which the core does not send yet. And
//!   [`worker_policy`], pure: what a worker may do, here and on a Mesh node (section 6.13).
//! - [`guest`]: the agents outside Eileen that the user connected (section 2.19), pure and
//!   cloneable: the key and the level of each, what becomes of its calls, and how a stop closes
//!   the tools to it and tells it to stop. `Core::step` does not use it yet.
//! - The `UserError`s the core builds, with their sentences (`user_error`), put on the bus: the
//!   primary brain process stopped by itself, speech has no voice, a question ended since the model
//!   gave it no answer or not all of one, and `JobKindUnavailable`, the refusal of an `ml_project`
//!   dispatch before routing and admission, its sentence also the call's result.
//! - [`CorePorts`] and [`CoreConfig`]: what the runtime hands the core at start, with
//!   [`LocalTime`], the PC's offsets from UTC and when they change.
//! - [`shell`], pure: a worker's command line read as every shell reads it, with its folders and
//!   paths (section 2.12), which `eileen-runtime` looks up, and the `shell_command` fuzz target
//!   (`fuzz_entry`).
//! - [`tiers`], pure, not used yet: what a worker's tool call is, its tier and why (section 2.12),
//!   what it takes to run, and whether it meets a limit that holds in every mode (section 2.20).
//!
//! # Does not own
//!
//! - Any IO, clock or thread: drivers turn the world into inputs and carry out effects
//!   (`eileen-runtime`). The resolver, cleaner, settings validator and skill engine arrive through
//!   the ports of `eileen-contracts::ports`, implemented by WP7's and WP4's crates.
//!
//! # Invariants
//!
//! - No IO: the crate depends only on `eileen-contracts`, `eileen-stdx` and `eileen-trace` among
//!   Eileen's crates (check 24), plus `tracing` for spans and `serde_json` for tool arguments,
//!   and has no build dependencies (decision D84); time comes in as [`MonoTime`] and randomness as [`CoreRng`] (`disallowed-methods` bans the
//!   system clock and generated IDs). IDs are minted from the input's wall time and the RNG.
//! - Maps that can reach an effect are ordered (`disallowed-types` in
//!   `crates/eileen-core/clippy.toml` bans `HashMap`).
//! - One utterance holds the floor at a time; the announcement queue is bounded (invariant 10).
//! - No unaddressed speech becomes a bus event, and `Heard` follows `TurnRouted` (invariant 6).
//!   Outside calls its words show greyed on the HUD for 30 s. Nothing else has them but the judge
//!   (`judge`), on this computer, with the last lines before what it is asked about.
//!   A follow-up passes the gate on a score, so the brain is asked with `[addressee: unsure]`:
//!   its `Heard` waits until the brain answers or acts. Only there does `---ignore---`, never
//!   spoken on any turn, say that the words were not for Eileen: nothing is shown, no job starts,
//!   the window and the topic stay as they were, and the words show greyed on the HUD for 30 s,
//!   where the user's own click runs them. A marker that comes after the answer began only stops
//!   it: the window and the topic have moved. The words of an unsure turn that ended, failed or
//!   was cut off by a command with nothing said show the same way.
//! - Every question to the brain ends, and by then something was said or shown for it: the answer,
//!   what the brain did, why there is none, or the words of an unsure turn greyed (invariant 19).
//!   Text without a letter or a digit counts as nothing, since the voice is silent on it. When its
//!   calls to the model get no answer the HUD says so, and it ends with the reason within ten
//!   seconds of the first.
//! - Once paid credits go on in the place of a limit that is used up, no question goes to the brain,
//!   and no job begins or goes on, until the user says yes to her question: by voice, click or key,
//!   never with typed words or a tool. The yes holds until that limit resets, and so does a no. At
//!   the reset the jobs go on by themselves (invariant 19).
//! - Barge-in ducks at the first window, pauses at the third consecutive one and resolves within
//!   600 ms of the pause (invariant 2); the brain is told exactly the heard prefix (invariant 3).
//! - Mute and calls silence speech and earcons (invariant 9). During a call only speech that
//!   begins with the name is addressed, and its transcript stays off the bus. A turn is call
//!   speech when the capture frames it was heard in meet a call the audio component stamped
//!   (`call_frames`, decision D107), or when its start or end arrives while another app holds
//!   the microphone; either rule saying "call" wins. Replies go to the HUD during calls, on mute
//!   and when speech is down, and so does what no speaker plays of anything she says. The Markdown
//!   after a reply's `---hud---` line is never spoken: it goes to the HUD's panel a whole line at a
//!   time.
//! - A deep answer goes to the HUD's panel and replaces its turn's fast reply when no clause of
//!   that reply has arrived. It is spoken at most once, as up to two sentences at arrival, and
//!   only when the conversation is quiet, speech is available and the topic has not moved;
//!   otherwise a short notice waits for a pause, unless the user is talking while the request
//!   is current. During a call it counts in the summary after release, with no notice of its
//!   own. An anticipated lookup starts only when enabled, once per answered deep question and
//!   below the plan threshold, and its result is never spoken (section 2.3).
//! - The speech process is started on the core's first step, and so is the HUD's in a run that has
//!   one. A missed heartbeat (none for 5 s, or 10 s from the HUD, since its `Ready` or the latest
//!   `Heartbeat`) or no `Ready` within 120 s of a `Start` or `Restart`, or 30 s for the HUD, gets
//!   `HangDumpThenKill`, but not for a time in which the core itself did not run (`life`); every
//!   `Restart` waits a backoff step of 1 s doubling to 60 s, never more (simulator invariant 8).
//! - A worker binds once on `Ready`; a `Refused` fails its job with the refusal's sentence,
//!   and the `Exited` after it is ignored. Until the session's first checked `Init`, at most 64
//!   `PreToolUse` requests across all workers wait for it, each denied on overflow, after 10 s
//!   or once its session ends, and a steer sends its words alone, interrupting at that `Init`.
//! - A worker's `PreToolUse` is never allowed: no decision only for its kind's file tools when
//!   every path is in the job's folders and outside any git component, a deny with a
//!   do-not-retry reason for everything else, until W2's permission gate replaces this.
//! - A job starts, and `jobs_control` changes one, only from the brain's own shim, for the
//!   brain turn in flight, with the authority the core sent that turn with; an ambient turn
//!   starts and changes none (section 2.3). At most 16 worker sessions run at once.
//! - At most one unfinished job has the focus; when it ends, the focus moves to the newest
//!   unfinished job outside a fan-out, and to an app's own render only when no other job is open.
//!   A fan-out's parent ends once, after its last child, counted from a tally that outlives the
//!   children dropped to make room. A kind `JobKind::built_in_v0_1` rejects is refused with its
//!   `UserError` before routing and admission, and no session starts.
//! - A depth the brain chose is never recorded as the user's override; only an asked route or
//!   model, the turn's L1 depth or a reroute's is. A reroute's job keeps what the user told the
//!   old worker and the old job's taint, and starts only after the old session is ended.
//! - A render the apps sidecar reported ends, lost, when that sidecar exits.
//! - Job states change only by a `lifecycle::Step`, along the graph `lifecycle::legal` writes
//!   as pairs of states, and every job ends in exactly one terminal state (invariants 4 and
//!   5). The core's first step, and only that one, interrupts every job the snapshot held
//!   unfinished, however often the speech process stops and starts later; no ID the core mints
//!   repeats across a restart: each ID's timestamp is after the last one's, which the snapshot
//!   keeps (invariant 12). A core restarted muted turns capture off on that step too, which the
//!   runtime gives it before any component starts, so the new process's audio component takes
//!   that mute before it opens the microphone (invariant 9).
//! - A stop reaches every open handoff in its step. The driver is asked, its processes are ended
//!   2 s later unless it was seen to stop, and 3 s after that the user is told unless they were
//!   seen to go. Once the driver has its task, only looks at it that agree for half a second end
//!   the handoff, never a deadline (invariant 17).
//! - What an outside agent calls for runs only if its level has it, the user allowed it and a call
//!   waits for it, and every call is answered within 45 s. A stop closes the tools to it in its
//!   step (invariant 18).
//! - The brain's text never picks a job's folder: a repository it names is untrusted, and only
//!   an absolute path with no `.` or `..` part can become a checkout.
//! - Unmuting is for the user's hands: an `eileen say` turn never unmutes.
//! - Only the open speech turn can be routed, and only once. Mute and speech loss retire it.
//!   A replay under a new ID stays private while the ring can still contain call audio.
//! - The span-parent table holds for every span (invariant 13).
//!
//! # Boundaries
//!
//! - Called by `eileen-runtime` (one task owns the core), `eileen-replay` and `eileen-sim`.
//! - May depend on `eileen-contracts`, `eileen-stdx` and `eileen-trace`.
//! - Must not depend on any other Eileen crate, a native library or anything that can hang
//!   (check 24), or on rmcp, nor know vendor CLI flags (section 3.1).
//! - Wire types: none of its own; inputs, effects and the snapshot are contract types.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-core`.
//! - Layers: unit tests per module with a scripted resolver (`tests`), exhaustive turn-taking
//!   (`eileen-sim::it::turn::exhaustive`), every state of a handoff (`it::handoff`) and of a few
//!   scenes with outside agents (`it::guest`), the simulator's slice and barge-in tests
//!   (`it::slice`, `it::barge_in`), seeds and regressions, and scenario replay. The job registry
//!   is checked against a proptest-state-machine reference model on random command sequences
//!   (`tests/it/job_model.rs`), and one stop goes through the machines of the handoffs and the
//!   outside agents at once (`tests/it/one_stop.rs`).
//! - A bug here starts as a failing simulator seed or a scenario whose expectation broke.
//!
//! # Traps
//!
//! - A brain reply is one utterance: each clause cut from the streamed text goes to the speech
//!   process as a `SpeechCmd::Speak` naming the same `SpeakId`, numbered on from the last, and
//!   it ends once it is closed and drained. A `Drained` while the reply is still open means
//!   synthesis is behind, not that Eileen finished.
//! - The heard prefix is mapped from the samples handed to the device in proportion to time,
//!   by the core's own clause text, not by the speech process's character counts.
//! - A worker session's `SessionSpec` leaves its hook and shim endpoints empty: the runtime
//!   mints their tokens at spawn. Its working folder is the relative path of [`work_folder`],
//!   `run/<session>/cwd` for a coding job with a repository too, never a full one, and it names no
//!   worktree and no snapshot: the harness does not yet record the in-place snapshot or create
//!   worktrees, and the contract's `snapshot_ref` still reads as a snapshot to restore.
//! - A restart interrupts queued jobs as well as running ones: the admission queue is not in
//!   the snapshot, and no worker outlives the core.
//! - The local time is the offset in force at each step's wall time, from [`LocalTime`]'s
//!   changes, which the runtime reads at start for the current year and the next: a
//!   daylight-saving change is followed with no restart, a change of time zone only from the
//!   next start.
//! - Effects carry the core's own `seq`, one counter for every effect, kept in the snapshot.
//! - An `Exited` carries no generation. After `HangDumpThenKill` the core sends `Restart` only
//!   once the killed process's `Exited` came and the backoff step passed, or 10 s after the
//!   kill if the exit is never reported; only an `Exited` that comes later still is taken for
//!   the new process.
//! - The processes' lives and the HUD's state (its line, hint, answer panel and the topic that
//!   decides whether a deep answer is spoken) are not in the snapshot: a resumed core starts
//!   both processes again on its first step, with the backoff from its first step. A core
//!   restored from a checkpoint taken while speech was up therefore emits `Start` and treats
//!   speech as loading, so strict replay can start only from a checkpoint taken at the core's
//!   start until the snapshot carries them (section 3.3.16). The latest plan usage is in the
//!   snapshot; the anticipated lookup a deep answer allows is not.
//! - The user's yes to paid credits is not in the snapshot, nor is the model whose limit it was: a
//!   resumed core takes the limit for the brain's, and asks at the first question.
//! - The HUD's line holds at most 4 KiB, a call's job notice 2 KiB after JSON escaping and the
//!   answer panel 32 KiB after JSON escaping: model text has no bound, and the whole HUD state
//!   must fit one line of the HUD pipe. A line, notice or panel cut at its limit ends with
//!   " ..."; a cut line takes no more.
//!
//! # Logs and tracing
//!
//! - Spans `turn`, `addressee`, `router.decide`, `fastpath.run`, `brain.turn`, `job`,
//!   `worker.session`, `speak`, `audio.play` and `bargein`, from `eileen_trace::names`. No
//!   transcript, spoken text or model text goes into a span or a log line.
//!
//! # Do not change without a decision record
//!
//! - The signatures of [`Core::new`], [`Core::step`] and [`Core::snapshot`] (section 3.3.3), and
//!   the snapshot's version.

#![forbid(unsafe_code)]

mod addressee;
mod announce;
mod app_task;
mod beside;
mod brain;
pub mod call_frames;
mod clauses;
mod clock;
mod control;
mod credits;
#[doc(hidden)]
pub mod fuzz_entry;
pub mod guest;
pub mod handoff;
mod hud;
mod job;
mod judge;
mod life;
pub mod lifecycle;
mod mute;
mod route;
mod router;
pub mod shell;
mod spans;
mod speech;
pub mod tiers;
mod timers;
mod tool_answer;
pub mod turn;
mod unserved;
mod user_error;
pub mod work_folder;
mod worker;
pub mod worker_policy;

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use eileen_contracts::bus::{BusEvent, CancelSource, SpeakCause};
use eileen_contracts::config::Config;
use eileen_contracts::connectors::{ConnectorEvent, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, PlaybackEvent, TimerId, UserInput};
use eileen_contracts::ids::{
    Envelope, JobId, MonoTime, PressId, SpeakId, TraceCtx, TurnId, WallTime, WorkerSessionId,
};
use eileen_contracts::jobs::{Job, JobKind, PlanUsage, TurnSource};
use eileen_contracts::ports::{DictationCleaner, IntentResolver, SettingsValidator, SkillEngine};
use eileen_contracts::record::CoreSnapshotV1;
use eileen_contracts::speech::{VoiceCalibration, VoiceEvent};
use eileen_stdx::rng::CoreRng;

pub use crate::addressee::sounds_like;
pub use crate::clock::{LocalOffset, LocalTime};
pub use crate::mute::MuteKey;

use crate::addressee::{Floor, Window};
use crate::announce::{Announcement, Queue};
use crate::beside::Beside;
use crate::brain::Brain;
use crate::call_frames::CallFrames;
use crate::credits::Credits;
use crate::hud::{Hud, ScreenPart};
use crate::job::Jobs;
use crate::judge::Judge;
use crate::life::ProcessLife;
use crate::mute::MuteEpoch;
use crate::route::Handled;
use crate::spans::Spans;
use crate::speech::{AfterStop, Cut, LastSpoken};
use crate::timers::{TimerKind, Timers};
use crate::turn::Turns;

/// The ports the core calls inside [`Core::step`] (section 3.3.15).
pub struct CorePorts {
    /// The intent resolver (`eileen_intent::Resolver`).
    pub resolver: Box<dyn IntentResolver>,
    /// The dictation cleaner (`eileen_dictation::Cleaner`).
    pub cleaner: Box<dyn DictationCleaner>,
    /// The settings validator (`eileen_config::Validator`).
    pub settings: Box<dyn SettingsValidator>,
    /// The skill engine (`eileen_skills::Engine`).
    pub skills: Box<dyn SkillEngine>,
}

impl fmt::Debug for CorePorts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CorePorts").finish_non_exhaustive()
    }
}

/// What the runtime read from disk at start. WP1 adds `machine` and `speaker_bar` (section
/// 3.3.17) once their contract types exist.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CoreConfig {
    /// The configuration (section 3.3.11).
    pub config: Config,
    /// `voices\<user>\calibration.toml`, when the first run measured one.
    pub calibration: Option<VoiceCalibration>,
    /// The measured peak working set per job kind, in MB (section 2.5).
    pub cost_estimates: BTreeMap<JobKind, u32>,
    /// The PC's offsets from UTC and when they change, which the runtime read from the time
    /// zone's rules at start: the fast path's "what time is it" speaks the offset in force at
    /// the turn's wall time.
    pub local_time: LocalTime,
    /// The key that ends a mute in this run. Without one, only a new start does where a click may
    /// not.
    pub mute_key: Option<MuteKey>,
    /// The run has a HUD process, whose life the core decides (section 6.4).
    pub hud: bool,
}

/// One step's context: the time, the random numbers and where effects go.
struct Cx<'a> {
    now: MonoTime,
    at: WallTime,
    rng: &'a mut CoreRng,
    effects: &'a mut Vec<Envelope<Effect>>,
    seq: u64,
    /// The timestamp of the last ID minted, in milliseconds.
    minted_ms: u64,
}

impl Cx<'_> {
    /// Appends an effect with the next `seq`.
    fn push(&mut self, ctx: TraceCtx, effect: Effect) {
        self.seq = self.seq.saturating_add(1);
        self.effects.push(Envelope {
            seq: self.seq,
            at: self.at,
            mono: self.now,
            ctx,
            body: effect,
        });
    }

    /// Publishes a bus event.
    fn emit(&mut self, ctx: TraceCtx, event: BusEvent) {
        self.push(ctx, Effect::Emit(event));
    }

    /// The timestamp part of the next ID the core mints: the step's wall-clock millisecond, or
    /// one after the last ID minted, whichever is later. The last one is kept in the snapshot,
    /// so a core restarted from it, whose monotonic clock and random numbers start again, never
    /// mints an ID twice (invariant 12); a core restarted from an older snapshot is past it by
    /// the wall clock.
    const fn mint(&mut self) -> u64 {
        let ms = if self.at.0 > 0 { self.at.0.unsigned_abs() / 1_000 } else { 0 };
        let next = self.minted_ms.saturating_add(1);
        self.minted_ms = if ms > next { ms } else { next };
        self.minted_ms
    }

    /// 80 random bits for an ID.
    fn random(&mut self) -> u128 {
        self.rng.ulid_random()
    }
}

/// A turn's correlation.
const fn turn_ctx(turn: TurnId) -> TraceCtx {
    TraceCtx { turn: Some(turn), job: None, call: None }
}

/// A job's correlation.
const fn job_ctx(job: JobId) -> TraceCtx {
    TraceCtx { turn: None, job: Some(job), call: None }
}

/// The utterance and its owner, kept through the final playback report.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Current {
    speak: SpeakId,
    cause: SpeakCause,
    turn: Option<TurnId>,
    job: Option<JobId>,
    /// A mute, a call or a lost device stopped this reply, so its unheard part belongs on the HUD.
    show_rest: bool,
    /// The announcement it is, which waits again when a lost speaker cut it off.
    news: Option<Announcement>,
}

/// The core: every decision Eileen makes, as one state machine.
pub struct Core {
    config: CoreConfig,
    ports: CorePorts,
    turns: Turns,
    window: Window,
    /// Whether the user may still be talking to Eileen after a pause.
    floor: Floor,
    /// The latest partial transcript of the turn being heard.
    partial: Option<(TurnId, String)>,
    /// The speech ring can replay unconfirmed call audio under new turn IDs.
    replay_may_include_call: bool,
    /// The capture frames calls held the microphone in, and the open turn's start frame.
    calls: CallFrames,
    /// Whether a video or music plays, and the turn it was heard beside.
    beside: Beside,
    /// The judge of speech without the name, and the words that wait for it.
    judge: Judge,
    current: Option<Current>,
    /// The answer that a turn cut, while that turn may still turn out not to be for Eileen.
    cut: Option<Cut>,
    after_stop: Option<AfterStop>,
    last_spoken: Option<LastSpoken>,
    brain: Brain,
    jobs: Jobs,
    plan_usage: PlanUsage,
    /// Whether paid credits pay for answers, and what the user said to that.
    credits: Credits,
    held_hooks: VecDeque<worker::HeldHook>,
    announcements: Queue,
    timers: Timers,
    spans: Spans,
    /// The speech turns already routed, so a repeated `EndOfTurn` is dropped.
    handled: Handled,
    /// The speech process's life.
    life: ProcessLife,
    /// The HUD process's, in a run that has one.
    hud_life: ProcessLife,
    /// No device took her sound the last time one was tried, so nobody hears an earcon either. The
    /// HUD shows more then, and only news waits (`can_be_heard`).
    no_speaker: bool,
    /// The HUD's reply, lookup hint, answer panel and the state last sent.
    hud: Hud,
    seq: u64,
    /// The number of the core's mute: how many times it has changed (`mute`).
    mute_epoch: MuteEpoch,
    /// The last `UserInput::MutePress` taken, changed or not, which the HUD state names. Not
    /// kept in the snapshot: a shell forgets what it saw when the core starts again.
    mute_answers: Option<PressId>,
    /// The timestamp of the last ID minted, in milliseconds.
    minted_ms: u64,
    /// Whether a step has run, and with it the interruption of the jobs the snapshot held
    /// unfinished: once per core, whatever the speech process does later.
    stepped: bool,
    /// The snapshot the core started from, for the fields it does not run yet.
    resumed: CoreSnapshotV1,
}

impl fmt::Debug for Core {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Core")
            .field("phase", &self.turns.phase())
            .field("muted", &self.turns.muted())
            .field("seq", &self.seq)
            .finish_non_exhaustive()
    }
}

impl Core {
    /// A core with this configuration and these ports, resumed from `snapshot` when given.
    #[must_use]
    pub fn new(config: CoreConfig, ports: CorePorts, snapshot: Option<CoreSnapshotV1>) -> Self {
        let resumed = snapshot.unwrap_or_else(fresh_snapshot);
        let counter = |name: &str| resumed.counters.get(name).copied().unwrap_or(0);
        let timers = Timers::after(counter(COUNTER_TIMERS));
        let minted_ms = counter(COUNTER_MINTED).max(latest_id_ms(&resumed.jobs));
        Self {
            config,
            ports,
            turns: Turns::new(resumed.muted),
            window: Window::resumed(resumed.conversation_until),
            floor: Floor::default(),
            partial: None,
            replay_may_include_call: false,
            calls: CallFrames::default(),
            beside: Beside::default(),
            judge: Judge::default(),
            current: None,
            after_stop: None,
            cut: None,
            last_spoken: None,
            brain: Brain::default(),
            jobs: Jobs::resumed(resumed.jobs.clone()),
            plan_usage: resumed.plan_usage,
            credits: Credits::default(),
            held_hooks: VecDeque::new(),
            announcements: Queue::default(),
            timers,
            spans: Spans::default(),
            handled: Handled::default(),
            life: ProcessLife::default(),
            hud_life: ProcessLife::default(),
            no_speaker: false,
            hud: Hud::default(),
            seq: counter(COUNTER_SEQ),
            mute_epoch: MuteEpoch(counter(COUNTER_MUTE)),
            mute_answers: None,
            minted_ms,
            stepped: false,
            resumed,
        }
    }

    /// Takes one input at `now` and appends the effects it causes. The first step, whatever its
    /// input, also interrupts the jobs the snapshot held unfinished and turns capture off when
    /// the snapshot held a mute, and the first step with the speech process off starts it, and the
    /// HUD's in a run that has one.
    pub fn step(
        &mut self,
        now: MonoTime,
        rng: &mut CoreRng,
        input: Envelope<Input>,
        effects: &mut Vec<Envelope<Effect>>,
    ) {
        let Envelope { at, ctx, body, .. } = input;
        let mut cx = Cx { now, at, rng, effects, seq: self.seq, minted_ms: self.minted_ms };
        if !self.stepped {
            self.stepped = true;
            self.interrupt_unfinished(&mut cx);
            self.resume_mute(&mut cx);
            self.resume_credits(&cx);
        }
        self.credits_due(&mut cx);
        if !self.life.started() {
            self.boot(&mut cx);
        }
        match body {
            Input::Voice(event) => self.voice(&mut cx, event),
            Input::Playback(event) => self.playback(&mut cx, event),
            Input::Brain(event) => {
                self.tell_ready(&mut cx, &event);
                self.brain_event(&mut cx, event);
            }
            Input::Worker(session, event) => self.worker_event(&mut cx, session, event),
            Input::Hook(session, request) => self.hook(&mut cx, session, request),
            Input::ToolCall(request) => self.tool_call(&mut cx, ctx, request),
            Input::User(input) => self.user(&mut cx, input),
            Input::Timer(id) => self.timer(&mut cx, id),
            Input::Sidecar(
                SidecarId::Apps,
                SidecarEvent::Event(ConnectorEvent::App { app, event }),
            ) => self.app_event(&mut cx, &app, event),
            Input::Sidecar(SidecarId::Apps, SidecarEvent::Exited { .. }) => {
                self.apps_exited(&mut cx);
            }
            Input::Sidecar(which, event) => self.sidecar(&mut cx, which, &event),
            Input::Activity(ActivityEvent::MicInUseElsewhere(in_use)) => {
                self.set_mic_in_use_elsewhere(&mut cx, in_use);
            }
            Input::Activity(ActivityEvent::OtherAudio { playing }) => {
                self.other_audio(&mut cx, playing);
            }
            Input::ToolResult(..)
            | Input::Learn(_)
            | Input::Activity(_)
            | Input::Memory(_)
            | Input::Settings(_)
            | Input::Store(_)
            | Input::Machine(_) => {}
        }
        self.answer_held_hooks(&mut cx);
        self.settle_jobs(&mut cx);
        self.ask_about_credits(&mut cx);
        self.announce(&mut cx);
        self.refresh_hud(&mut cx);
        self.seq = cx.seq;
        self.minted_ms = cx.minted_ms;
    }

    /// The state to checkpoint and replay from (section 3.3.16), built from the live state.
    #[must_use]
    pub fn snapshot(&self) -> CoreSnapshotV1 {
        let mut snapshot = self.resumed.clone();
        snapshot.v = 1;
        snapshot.jobs = self.jobs.all().to_vec();
        snapshot.plan_usage = self.plan_to_keep();
        snapshot.muted = self.turns.muted();
        snapshot.conversation_until = self.window.closes_at();
        snapshot.counters.insert(COUNTER_SEQ.to_owned(), self.seq);
        snapshot.counters.insert(COUNTER_TIMERS.to_owned(), self.timers.last());
        snapshot.counters.insert(COUNTER_MINTED.to_owned(), self.minted_ms);
        snapshot.counters.insert(COUNTER_MUTE.to_owned(), self.mute_epoch.0);
        snapshot
    }

    /// The turn-taking state, for tests and the exhaustive enumeration.
    #[must_use]
    pub const fn turns(&self) -> &Turns {
        &self.turns
    }

    /// Repeated starts after a pause belong to the same turn. A new ID supersedes it. `frame`
    /// is the start's, or `None` for a turn first seen by a later event because its start was
    /// lost.
    fn hear(&mut self, turn: TurnId, replayed: bool, frame: Option<u64>) {
        if self.turns.hearing() != Some(turn) {
            self.retire_hearing();
        }
        self.turns.speech_started(turn);
        self.beside.hears(turn, replayed);
        if let Some(frame) = frame {
            self.calls.started(turn, frame);
        }
        // A start already in a call is marked now, so its partial words are never kept for a
        // barge-in decided before its end comes (decision D107).
        let in_a_call = frame.is_some_and(|frame| self.calls.during_call(frame, frame));
        if in_a_call || (replayed && self.replay_may_include_call) {
            self.turns.mark_call_overlap();
            self.partial = None;
        }
    }

    fn voice(&mut self, cx: &mut Cx<'_>, event: VoiceEvent) {
        match event {
            // Queued recognition events can arrive after capture stops. A later
            // start for the same ID must not revive that speech after unmute.
            VoiceEvent::SpeechStarted { turn, .. }
            | VoiceEvent::Partial { turn, .. }
            | VoiceEvent::SpeechEnded { turn }
                if self.turns.muted() =>
            {
                self.handled.first_time(turn);
            }
            VoiceEvent::SpeechStarted { turn, .. }
            | VoiceEvent::Partial { turn, .. }
            | VoiceEvent::SpeechEnded { turn }
                if self.handled.contains(turn) => {}
            VoiceEvent::SpeechStarted { turn, replayed, frame, .. } => {
                // An open turn goes on after a pause here, or its start was lost.
                let begins = !replayed && self.turns.hearing() != Some(turn);
                self.credits.hears(turn, begins.then_some(cx.now));
                self.hear(turn, replayed, Some(frame));
                self.floor.started(turn, cx.now, frame);
                self.judge.hears(turn, replayed, cx.now);
            }
            // The audio link can lose a start. Retain just the ID of speech observed
            // during a call, even if the next event is a fresh start for the same turn.
            VoiceEvent::Partial { turn, .. } | VoiceEvent::SpeechEnded { turn }
                if self.turns.mic_in_use_elsewhere() =>
            {
                self.hear(turn, false, None);
            }
            VoiceEvent::Partial { turn, text, .. } => {
                if self.turns.hearing() == Some(turn) && !self.turns.heard_during_call(turn) {
                    self.partial = Some((turn, text.into_inner()));
                }
            }
            VoiceEvent::EndOfTurn { turn, text, frame, level_db, .. } => {
                // By its frames, whenever its events came (decision D107); the rule by arrival
                // stays beside it, either saying "call" winning.
                if self.turns.hearing() == Some(turn) && self.calls.ended(turn, frame) {
                    self.turns.mark_call_overlap();
                }
                self.floor.ended(frame);
                self.judge_level(turn, level_db);
                self.end_of_turn(cx, turn, text.get());
            }
            VoiceEvent::MicElsewhereAt { held: true, frame } => self.calls.taken(frame),
            VoiceEvent::MicElsewhereAt { held: false, frame } => self.calls.released(frame),
            VoiceEvent::Calibration(calibration) => self.config.calibration = calibration,
            VoiceEvent::BargeInWindow { speak, window, .. } => {
                let mut out = Vec::new();
                self.turns.barge_in_window(cx.now, speak, window, &mut out);
                self.apply(cx, out);
            }
            VoiceEvent::ClauseReady { speak, clause, samples, .. } => {
                let mut out = Vec::new();
                self.turns.clause_ready(speak, clause, samples, &mut out);
                self.apply(cx, out);
            }
            VoiceEvent::SpeakDone { speak } => {
                let mut out = Vec::new();
                self.turns.speak_done(speak, &mut out);
                self.apply(cx, out);
            }
            VoiceEvent::Judge(state) => self.judge_state(state),
            VoiceEvent::Judged { turn, verdict } => self.judged(cx, turn, verdict),
            VoiceEvent::VoiceLost { why } => {
                let error = user_error::voice_lost(why);
                cx.emit(TraceCtx::default(), BusEvent::UserError(error));
            }
            VoiceEvent::SpeechEnded { .. }
            | VoiceEvent::Embedding { .. }
            | VoiceEvent::CheckResult { .. }
            | VoiceEvent::SpeakerMatch { .. }
            | VoiceEvent::Health { .. } => {}
        }
    }

    fn playback(&mut self, cx: &mut Cx<'_>, event: PlaybackEvent) {
        let mut out = Vec::new();
        match event {
            PlaybackEvent::Played { speak, clause, samples_played } => {
                self.no_speaker = false;
                self.turns.played(speak, clause, samples_played);
            }
            PlaybackEvent::Paused { speak, clause, samples_played } => {
                self.turns.device_paused(speak, clause, samples_played);
            }
            PlaybackEvent::Stopped { speak, clause, samples_played } => {
                self.turns.device_stopped(speak, clause, samples_played, &mut out);
            }
            PlaybackEvent::Drained { speak } => self.turns.drained(speak, &mut out),
            PlaybackEvent::Stalled => self.speaker_lost(cx),
            PlaybackEvent::DeviceChanged => self.no_speaker = false,
        }
        self.apply(cx, out);
    }

    fn user(&mut self, cx: &mut Cx<'_>, input: UserInput) {
        match input {
            UserInput::SetMute(muted) => self.set_mute(cx, muted, false),
            UserInput::ToggleMute => {
                let muted = !self.turns.muted();
                self.set_mute(cx, muted, false);
            }
            UserInput::MutePress { press, seen } => self.mute_press(cx, press, seen),
            UserInput::Typed { text } => self.typed(cx, text.get(), &TurnSource::Typed),
            UserInput::Cli { text } => self.typed(cx, text.get(), &TurnSource::Cli),
            UserInput::CancelJob(id) => self.cancel(cx, id, CancelSource::Hud),
            UserInput::Hud { input, physical } => self.clicked(cx, &input, physical),
            UserInput::Approve(id) => self.answers_by_hand(cx, id, true, TurnSource::Hotkey),
            UserInput::Deny(id) => self.answers_by_hand(cx, id, false, TurnSource::Hotkey),
            UserInput::PauseDesktopJobs
            | UserInput::StartAnyway(_)
            | UserInput::DictationKey(_)
            | UserInput::SaveIncident
            | UserInput::SaveScenario => {}
        }
    }

    fn timer(&mut self, cx: &mut Cx<'_>, id: TimerId) {
        match self.timers.fired(id) {
            Some(TimerKind::BargeIn) => self.barge_in_deadline(cx),
            Some(TimerKind::Stop) => {
                let mut out = Vec::new();
                self.turns.complete_stop(&mut out);
                self.apply(cx, out);
            }
            Some(TimerKind::Window) => self.window_deadline(cx),
            Some(TimerKind::Sidecar(which)) => self.sidecar_timer(cx, which),
            Some(TimerKind::Brain) => self.brain_timer(cx),
            Some(TimerKind::Greyed) => self.hud.ungrey(),
            Some(TimerKind::Panel) => self.show_screen(cx, ScreenPart::Lines),
            Some(TimerKind::Patience) => self.brain_patience_over(cx),
            Some(TimerKind::Question) => self.question_timer(cx),
            Some(TimerKind::Reset) => self.reset_timer(),
            Some(TimerKind::Judge) => self.judge_timer(cx),
            Some(TimerKind::Announce | TimerKind::WorkerHooks | TimerKind::Answer) | None => {}
        }
    }
}

/// The snapshot counter of effect sequence numbers.
const COUNTER_SEQ: &str = "effect_seq";
/// The snapshot counter of timer IDs.
const COUNTER_TIMERS: &str = "timer_ids";
/// The snapshot counter of the last minted ID's timestamp, in milliseconds.
const COUNTER_MINTED: &str = "minted_ms";
/// The snapshot counter of the mute's changes.
const COUNTER_MUTE: &str = "mute_epoch";

/// The latest timestamp among the IDs of `jobs` and their sessions, for a snapshot written
/// before it kept [`COUNTER_MINTED`].
fn latest_id_ms(jobs: &[Job]) -> u64 {
    let ids =
        jobs.iter().flat_map(|job| [Some(job.id.ulid()), job.session.map(WorkerSessionId::ulid)]);
    ids.flatten().map(|id| id.timestamp_ms()).max().unwrap_or(0)
}

/// The snapshot of a core that has never run.
fn fresh_snapshot() -> CoreSnapshotV1 {
    CoreSnapshotV1 { v: 1, ..CoreSnapshotV1::default() }
}

#[cfg(test)]
mod tests;
