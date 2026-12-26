//! The simulated parts that answer the core's effects (BUILD.md section 4.7): the speech
//! process, the playback device, a scripted brain and scripted workers. Each part turns an
//! effect into inputs scheduled on [`Due`] at virtual times; the world delivers them in time
//! order.
//!
//! - The speech process answers `Speak` with one `ClauseReady` per clause, a synthesis time
//!   apart, then `SpeakDone`; `Cancel` drops what it has not delivered. It answers the core's
//!   `Start` and `Restart` with `Ready` after a load, and the audio component's pings with a
//!   `Heartbeat` every second while it is ready; `HangDumpThenKill` ends it with `Exited`. A
//!   test or a fault can hang it (no more heartbeats or clauses), crash it (`Exited` at once),
//!   slow its next load or make its loads never finish. While it is not ready the audio
//!   component answers `Speak` with `SpeakDone` and no clause.
//! - The device plays the clauses whose `ClauseReady` was delivered, in 10 ms callbacks of
//!   240 samples (24 kHz), reports `Played` at most every 50 ms, and honours `Duck`, `Pause`
//!   (with a `Paused` report), `Resume` and `Stop` (with a `Stopped` report). It reports
//!   `Drained` when every sample it was given has played. From a `Stalled` on it is lost, as when
//!   the only headset is gone: it takes and keeps no samples and reports the first of each later
//!   utterance as `Stalled`, before their `ClauseReady`, as the audio component does. It answers
//!   the `Stop` of such an utterance at once, and of one that it played only when a
//!   `DeviceChanged` has brought another device.
//! - The brain runs one process per slot, each with its own instance number, which it stamps on
//!   everything it sends: the primary from the start as instance 1, and each `Start`,
//!   `Recycle` and `Promote` a new one with the next number and its `Ready`, or its `Exited` when
//!   a fault keeps it from starting; `Stop` ends one with `Exited`. A slot answers each `Turn`
//!   sent to it with the next scripted reply (text in deltas, an optional `jobs_dispatch` call and
//!   an optional `jobs_control` call, `TurnDone`), after a delay the profile draws
//!   ([`BrainTurn`]); `Interrupt` drops the rest of the slot's turn, with its `TurnDone` if the
//!   process was asked, and nothing if the turn still waited for it. A stalled turn sends
//!   nothing for the stall, then its whole answer; its process hears no interrupt until then,
//!   and a later turn to the same slot waits for it, as a stuck process would, while the other
//!   slots answer at once. A failed turn ends in an error with no text, an empty one with no text
//!   and no error, and a crashed one in its process's `Exited` after its first text; a turn sent
//!   to a slot with no process ends at once with an errored `TurnDone` from instance 0, as the
//!   harness ends it. A turn's calls to the model can fail too, before its answer or in the middle
//!   of it, until one gets through or the turn ends in an error ([`Outage`]). The model then goes on
//!   from what had come, or gives all of the answer anew.
//!   A reply nobody scripted dispatches a job when the user asked for a file or the profile
//!   draws a dispatch: a deep answer for "tell me about", and the general hello file otherwise.
//!   Room talk in a turn marked unsure is ignored.
//! - A worker session answers `Start` with `Ready`, `Bind` with the first turn's `Init`, one
//!   `PreToolUse` for a write in its job folder (none for a deep answer, which only reads) and
//!   then `TurnDone` (three sentences for a deep answer; later when slow, or `Exited` when it
//!   crashes), `Prompt` with a `TurnDone` after the same work, `Interrupt` with an errored
//!   `TurnDone` in place of the turn in progress, if one is, and `Cancel` with `Exited`. The calls
//!   to the model of any of a job's turns can fail as a brain's can ([`Outage`]). A test can make
//!   every turn's work take longer ([`Workers::set_work_ms`]), so jobs overlap.

use std::collections::{BTreeMap, VecDeque};

use eileen_contracts::connectors::{
    ConnectorManifest, Platform, RunsIn, SidecarCmd, SidecarEvent, SidecarId,
};
use eileen_contracts::core_io::{
    AudioCmd, Caller, Input, PathAccess, PathClass, PathFact, PlaybackEvent, ShimRole,
    ToolCallRequest,
};
use eileen_contracts::harness::{
    BrainCmd, BrainEvent, BrainExit, BrainSlot, FailedCall, HookRequest, WorkerCmd, WorkerEvent,
};
use eileen_contracts::ids::{
    ConnectorId, Personal, SpeakId, ToolName, TurnId, Untrusted, WorkerSessionId,
};
use eileen_contracts::jobs::{CallOrigin, Cost, JobKind, PaidCredits, Route, TurnAuthority};
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};
use serde_json::{Value, json};

mod outage;
pub(crate) mod paid;

pub use self::outage::{Came, Outage, Then};
use crate::invariants::Handed;

/// The device's callback period, ms.
pub const CALLBACK_MS: u64 = 10;
/// Samples the device takes per callback: 10 ms at 24 kHz.
const SAMPLES_PER_CALLBACK: u32 = 240;
/// How often the device reports `Played`, ms.
const REPORT_MS: u64 = 50;
/// Samples synthesized per character of a clause: about 15 characters a second at 24 kHz.
const SAMPLES_PER_CHAR: u32 = 1_600;
/// How long the speech process takes to synthesize one clause, ms.
const SYNTH_MS: u64 = 60;
/// How long the speech process takes from `Start` or `Restart` to `Ready`, ms.
pub const LOAD_MS: u64 = 2_000;
/// How often the audio component pings the speech process, ms.
pub const HEARTBEAT_MS: u64 = 1_000;
/// How long the supervisor takes to report the exit of a process the guard killed, ms,
/// unless a test makes the hang dump slower.
const EXIT_MS: u64 = 50;
/// The exit code of a crashed speech process.
const CRASH_CODE: i32 = 1;
/// How long the brain takes to its first text, and between deltas, ms, unless the profile
/// says otherwise.
const BRAIN_FIRST_MS: u64 = 800;
const BRAIN_DELTA_MS: u64 = 150;
/// How long after an interrupt the brain reports the turn done, and after a stop or a kill
/// the process's exit, ms.
const BRAIN_INTERRUPT_MS: u64 = 50;
/// How long a brain process the core starts takes to load and send `Ready`, ms.
pub const BRAIN_START_MS: u64 = 2_000;
/// The model every simulated brain process reports.
const BRAIN_MODEL: &str = "sim-brain";
/// What the core adds to a turn that may not be for Eileen.
pub(crate) const UNSURE: &str = "[addressee: unsure]";
/// Why a brain process that never gets ready exits.
const START_EXITS: [BrainExit; 6] = [
    BrainExit::Other,
    BrainExit::CliNotFound,
    BrainExit::CliTooOld,
    BrainExit::SignedOut,
    BrainExit::TimedOut,
    BrainExit::BadSetting,
];
/// What a brain sends that ends a turn well with no words: nothing, or marks that the voice is
/// silent on, or a screen part of them.
const NO_WORDS: [&[&str]; 4] = [&[], &["..."], &["\u{1f44d}"], &["---hud---\n```\n```\n"]];
/// Time to readiness, then time from the bind to init, the first hook and completion, ms.
const WORKER_START_MS: u64 = 500;
const WORKER_INIT_MS: u64 = 100;
const WORKER_HOOK_MS: u64 = 300;
const WORKER_DONE_MS: u64 = 1_200;
/// What a worker's bound turn ends with: the file it wrote, or for a deep answer three
/// sentences, one more than the brief the core may speak (section 2.3).
const WRITTEN: &str = "Created hello.txt with hi.";
const DEEP_ANSWER: &str = "Rivers carry rain and melted snow downhill to the sea. The Nile and the \
                           Amazon are the longest. Their deltas hold some of the richest farmland.";
/// How long after an `Interrupt` the interrupted turn's `TurnDone` comes, ms.
const WORKER_INTERRUPT_MS: u64 = 50;
/// When a crashing worker session exits after its `Bind`, ms: after its hook, before its end.
const WORKER_CRASH_MS: u64 = 600;
/// The exit code of a crashed worker session.
const WORKER_CRASH_CODE: i32 = 1;
/// How much longer a slow load of the speech process takes, ms (the fault
/// [`crate::faults::SPEECH_SLOW_LOAD`]): well inside the core's 120 s.
pub const SLOW_LOAD_MS: u64 = 10_000;
/// How much longer a slow worker session takes over its job, ms (the fault
/// [`crate::faults::WORKER_SLOW`]).
pub const SLOW_WORKER_MS: u64 = 5_000;

/// Inputs the parts scheduled, in time order (ties in the order scheduled).
#[derive(Debug, Default)]
pub struct Due {
    items: BTreeMap<(u64, u64), Input>,
    order: u64,
}

impl Due {
    /// Schedules `input` for virtual time `at_ms`.
    pub fn schedule(&mut self, at_ms: u64, input: Input) {
        self.order = self.order.saturating_add(1);
        self.items.insert((at_ms, self.order), input);
    }

    /// When the next item is due.
    #[must_use]
    pub fn next_at(&self) -> Option<u64> {
        self.items.keys().next().map(|(at, _)| *at)
    }

    /// The next item due at or before `now_ms`, left where it is.
    #[must_use]
    pub fn peek(&self, now_ms: u64) -> Option<&Input> {
        self.items.iter().next().filter(|((at, _), _)| *at <= now_ms).map(|(_, input)| input)
    }

    /// The next item due at or before `now_ms`.
    pub fn pop(&mut self, now_ms: u64) -> Option<Input> {
        let key = *self.items.keys().next().filter(|(at, _)| *at <= now_ms)?;
        self.items.remove(&key)
    }

    /// Whether a scheduled item is one `pick` picks.
    pub fn any(&self, pick: impl Fn(&Input) -> bool) -> bool {
        self.items.values().any(pick)
    }

    /// When the first scheduled item is due that `pick` picks.
    pub fn first_at(&self, pick: impl Fn(&Input) -> bool) -> Option<u64> {
        self.items.iter().find(|(_, input)| pick(input)).map(|((at, _), _)| *at)
    }

    /// Drops every item scheduled until `at_ms` that `drop` picks.
    pub fn drop_until(&mut self, at_ms: u64, drop: impl Fn(&Input) -> bool) {
        self.items.retain(|(at, _), input| *at > at_ms || !drop(input));
    }

    /// Drops every scheduled item `drop` picks.
    pub fn drop_where(&mut self, drop: impl Fn(&Input) -> bool) {
        self.items.retain(|_, input| !drop(input));
    }

    /// How many items wait.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether nothing waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Where the simulated speech process stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Process {
    /// Not started.
    #[default]
    Off,
    /// Loading its models after a `Start` or `Restart`.
    Loading,
    /// Ready: it synthesizes, and the audio component's pings come back as heartbeats.
    Up,
    /// Hung: it answers nothing until it is killed.
    Hung,
    /// Ended, by a crash or a kill.
    Dead,
}

/// The simulated speech process: synthesis and its life (recognition comes from the
/// generator).
#[derive(Debug, Default)]
pub struct Speech {
    /// The next clause number of each utterance, and when its synthesis is free.
    utterances: BTreeMap<SpeakId, (u16, u64)>,
    process: Process,
    /// Its loads never finish: no `Ready` comes (a fault a test injects).
    stuck_loads: bool,
    /// How long a kill's `Exited` takes instead of [`EXIT_MS`] (a slow hang dump a test
    /// injects).
    exit_ms: Option<u64>,
    /// The next load takes [`SLOW_LOAD_MS`] longer (a fault).
    slow_load: bool,
}

/// What the speech process sends that stops when it ends or hangs: clauses, `SpeakDone`,
/// `Ready` and heartbeats.
const fn from_the_process(input: &Input) -> bool {
    matches!(
        input,
        Input::Voice(VoiceEvent::ClauseReady { .. } | VoiceEvent::SpeakDone { .. })
            | Input::Sidecar(
                SidecarId::Speech,
                SidecarEvent::Ready { .. } | SidecarEvent::Heartbeat
            )
    )
}

/// The speech process's `Ready`. The speech process serves no MCP, so the transport fills its
/// manifest, with no tools.
fn ready() -> Option<Input> {
    let manifest = ConnectorManifest {
        id: ConnectorId::new("pc.speech").ok()?,
        version: "0.1.0".to_owned(),
        runs: RunsIn::Sidecar { binary: "eileen-speech".to_owned() },
        platforms: vec![Platform::Windows, Platform::Linux],
        tools: Vec::new(),
        events: Vec::new(),
        checks: Vec::new(),
        senses_room: false,
        requires_opt_in: false,
    };
    Some(Input::Sidecar(SidecarId::Speech, SidecarEvent::Ready { manifest: Box::new(manifest) }))
}

impl Speech {
    /// Where the process stands.
    #[must_use]
    pub const fn process(&self) -> Process {
        self.process
    }

    /// Makes every later load never send `Ready` (`true`), or finish again (`false`).
    pub const fn stick_loads(&mut self, stuck: bool) {
        self.stuck_loads = stuck;
    }

    /// Whether its loads never finish.
    #[must_use]
    pub const fn loads_stuck(&self) -> bool {
        self.stuck_loads
    }

    /// Makes the supervisor report each later kill's `Exited` `ms` after the kill.
    pub const fn slow_exits(&mut self, ms: u64) {
        self.exit_ms = Some(ms);
    }

    /// Makes the next load take [`SLOW_LOAD_MS`] longer than [`LOAD_MS`].
    pub const fn slow_next_load(&mut self) {
        self.slow_load = true;
    }

    /// Answers the core's command for the process: `Start` and `Restart` load it, and
    /// `HangDumpThenKill` ends it.
    pub fn sidecar(&mut self, now_ms: u64, cmd: SidecarCmd, due: &mut Due) {
        match cmd {
            SidecarCmd::Start | SidecarCmd::Restart => {
                due.drop_where(from_the_process);
                self.utterances.clear();
                self.process = Process::Loading;
                let load =
                    if self.slow_load { LOAD_MS.saturating_add(SLOW_LOAD_MS) } else { LOAD_MS };
                self.slow_load = false;
                if !self.stuck_loads
                    && let Some(ready) = ready()
                {
                    due.schedule(now_ms.saturating_add(load), ready);
                }
            }
            SidecarCmd::HangDumpThenKill => {
                if matches!(self.process, Process::Off | Process::Dead) {
                    return;
                }
                self.end(due);
                let exited = Input::Sidecar(SidecarId::Speech, SidecarEvent::Exited { code: None });
                due.schedule(now_ms.saturating_add(self.exit_ms.unwrap_or(EXIT_MS)), exited);
            }
        }
    }

    /// The world delivered `input`: a `Ready` makes a loading process ready, and while it is,
    /// each heartbeat brings the next a second later.
    pub fn delivered(&mut self, now_ms: u64, input: &Input, due: &mut Due) {
        let Input::Sidecar(SidecarId::Speech, event) = input else { return };
        let beats = match event {
            SidecarEvent::Ready { .. } if self.process == Process::Loading => {
                self.process = Process::Up;
                true
            }
            SidecarEvent::Heartbeat => self.process == Process::Up,
            SidecarEvent::Ready { .. } | SidecarEvent::Event(_) | SidecarEvent::Exited { .. } => {
                false
            }
        };
        if beats {
            let beat = Input::Sidecar(SidecarId::Speech, SidecarEvent::Heartbeat);
            due.schedule(now_ms.saturating_add(HEARTBEAT_MS), beat);
        }
    }

    /// The process hangs: no heartbeat, clause or `Ready` comes until it is killed.
    pub fn hang(&mut self, due: &mut Due) {
        if matches!(self.process, Process::Loading | Process::Up) {
            due.drop_where(from_the_process);
            self.process = Process::Hung;
        }
    }

    /// The process crashes: the supervisor reports `Exited` at once.
    pub fn crash(&mut self, now_ms: u64, due: &mut Due) {
        if matches!(self.process, Process::Off | Process::Dead) {
            return;
        }
        self.end(due);
        let exited = SidecarEvent::Exited { code: Some(CRASH_CODE) };
        due.schedule(now_ms, Input::Sidecar(SidecarId::Speech, exited));
    }

    /// The core that started the process is gone, and the process with it: nothing it had
    /// not sent comes now, and the next core starts it afresh. A test's stuck loads and slow
    /// exits stay.
    pub fn core_gone(&mut self, due: &mut Due) {
        due.drop_where(from_the_process);
        self.utterances.clear();
        self.process = Process::Off;
    }

    /// The process is gone, with everything it had not sent.
    fn end(&mut self, due: &mut Due) {
        due.drop_where(from_the_process);
        self.utterances.clear();
        self.process = Process::Dead;
    }

    /// Answers a speech command. Only a ready process synthesizes; while none is, the audio
    /// component answers `Speak` with `SpeakDone` and no clause, and a hung one answers
    /// nothing.
    pub fn command(&mut self, now_ms: u64, cmd: &SpeechCmd, due: &mut Due) {
        match self.process {
            Process::Up => {}
            Process::Hung => return,
            Process::Off | Process::Loading | Process::Dead => {
                if let SpeechCmd::Speak { speak, .. } = cmd {
                    due.schedule(now_ms, Input::Voice(VoiceEvent::SpeakDone { speak: *speak }));
                }
                return;
            }
        }
        match cmd {
            SpeechCmd::Speak { speak, clauses, .. } => {
                let (next, free) = self.utterances.entry(*speak).or_insert((0, now_ms));
                let mut at = (*free).max(now_ms);
                for clause in clauses {
                    at = at.saturating_add(SYNTH_MS);
                    let chars = u32::try_from(clause.chars().count()).unwrap_or(u32::MAX);
                    let event = VoiceEvent::ClauseReady {
                        speak: *speak,
                        clause: *next,
                        chars,
                        samples: chars.saturating_mul(SAMPLES_PER_CHAR).max(1),
                    };
                    due.schedule(at, Input::Voice(event));
                    *next = next.saturating_add(1);
                }
                *free = at;
                due.schedule(at, Input::Voice(VoiceEvent::SpeakDone { speak: *speak }));
            }
            SpeechCmd::Cancel { speak } => {
                let speak = *speak;
                due.drop_where(|input| {
                    matches!(
                        input,
                        Input::Voice(
                            VoiceEvent::ClauseReady { speak: s, .. } | VoiceEvent::SpeakDone { speak: s }
                        ) if *s == speak
                    )
                });
            }
            SpeechCmd::Resume { .. }
            | SpeechCmd::SetMode(_)
            | SpeechCmd::SetHotwords { .. }
            | SpeechCmd::Embed { .. }
            | SpeechCmd::Check { .. }
            | SpeechCmd::Judge { .. }
            | SpeechCmd::LoadModel { .. }
            | SpeechCmd::UnloadModel { .. }
            | SpeechCmd::Enroll { .. }
            | SpeechCmd::CloneFromRecording { .. }
            | SpeechCmd::DeleteVoice { .. } => {}
        }
    }
}

/// One utterance on the device.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Playing {
    speak: SpeakId,
    /// Clauses given and not started: number and samples.
    queued: VecDeque<(u16, u32)>,
    /// The clause playing: number, samples, samples played.
    current: Option<(u16, u32, u32)>,
    /// The last position reported or reached, for reports between clauses.
    last: (u16, u32),
    paused: bool,
    since_report: u64,
}

/// The simulated playback device.
#[derive(Debug, Default)]
pub struct Device {
    playing: VecDeque<Playing>,
    ducked: bool,
    capture: bool,
    lost: bool,
    /// The utterance that was last reported `Stalled`.
    stalled: Option<SpeakId>,
    /// The answer to the `Stop` of what it played, which came while it was lost.
    owed: Option<PlaybackEvent>,
}

impl Device {
    /// A device with capture on.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            playing: VecDeque::new(),
            ducked: false,
            capture: true,
            lost: false,
            stalled: None,
            owed: None,
        }
    }

    /// Whether other audio is ducked.
    #[must_use]
    pub const fn ducked(&self) -> bool {
        self.ducked
    }

    /// Whether the microphone is captured.
    #[must_use]
    pub const fn capture(&self) -> bool {
        self.capture
    }

    /// The utterances it holds, the one playing first.
    #[must_use]
    pub fn speaking(&self) -> Vec<SpeakId> {
        self.playing.iter().map(|playing| playing.speak).collect()
    }

    /// The core heard that the device is lost.
    pub fn lose(&mut self) {
        if !self.lost {
            self.lost = true;
            self.stalled = self.playing.back().map(|playing| playing.speak);
        }
    }

    /// The core heard of another device, which takes the samples from here on.
    pub fn found(&mut self, now_ms: u64, due: &mut Due) {
        self.lost = false;
        if let Some(stopped) = self.owed.take() {
            due.schedule(now_ms, Input::Playback(stopped));
        }
    }

    /// The sound of a clause of `speak` comes, and then the word that the clause is ready. Whether
    /// the device is lost and has still to say so of this utterance.
    pub fn stalls(&mut self, speak: SpeakId) -> bool {
        self.lost && self.stalled.replace(speak) != Some(speak)
    }

    /// A clause's samples arrived (its `ClauseReady` was delivered). A lost device keeps none.
    pub fn clause_ready(&mut self, speak: SpeakId, clause: u16, samples: u32) {
        if self.lost {
            return;
        }
        if let Some(playing) = self.playing.iter_mut().find(|p| p.speak == speak) {
            playing.queued.push_back((clause, samples));
            return;
        }
        self.playing.push_back(Playing {
            speak,
            queued: VecDeque::from([(clause, samples)]),
            current: None,
            last: (clause, 0),
            paused: false,
            since_report: 0,
        });
    }

    /// The device forgets an utterance (a `Drained` was delivered).
    pub fn forget(&mut self, speak: SpeakId) {
        self.playing.retain(|playing| playing.speak != speak);
    }

    /// Answers an audio command.
    pub fn command(&mut self, now_ms: u64, cmd: &AudioCmd, due: &mut Due) {
        match cmd {
            AudioCmd::SetCapture(on) => self.capture = *on,
            AudioCmd::Duck { .. } => self.ducked = true,
            AudioCmd::Unduck => self.ducked = false,
            AudioCmd::Pause { speak } => {
                if let Some(playing) = self.playing.iter_mut().find(|p| p.speak == *speak) {
                    playing.paused = true;
                    let (clause, samples_played) = playing.position();
                    let event = PlaybackEvent::Paused { speak: *speak, clause, samples_played };
                    due.schedule(now_ms, Input::Playback(event));
                }
            }
            AudioCmd::Resume { speak } => {
                if let Some(playing) = self.playing.iter_mut().find(|p| p.speak == *speak) {
                    playing.paused = false;
                }
            }
            AudioCmd::Stop { speak } => {
                if let Some(playing) = self.playing.iter().find(|p| p.speak == *speak) {
                    let (clause, samples_played) = playing.position();
                    let event = PlaybackEvent::Stopped { speak: *speak, clause, samples_played };
                    if self.lost {
                        self.owed = Some(event);
                    } else {
                        due.schedule(now_ms, Input::Playback(event));
                    }
                } else if self.lost && self.stalled == Some(*speak) {
                    let event =
                        PlaybackEvent::Stopped { speak: *speak, clause: 0, samples_played: 0 };
                    due.schedule(now_ms, Input::Playback(event));
                }
                self.forget(*speak);
            }
            AudioCmd::PlayPhrase { .. }
            | AudioCmd::Earcon(_)
            | AudioCmd::Record { .. }
            | AudioCmd::MicElsewhere(_) => {}
        }
    }

    /// The clause playing and its samples played, or the last position reached, of `speak`
    /// while the device holds it.
    #[must_use]
    pub fn position(&self, speak: SpeakId) -> Option<(u16, u32)> {
        self.playing.iter().find(|playing| playing.speak == speak).map(Playing::position)
    }

    /// One 10 ms callback at `now_ms`: the first utterance takes its samples. Returns the
    /// samples it handed to the device, clause by clause.
    pub fn callback(&mut self, now_ms: u64, due: &mut Due) -> Vec<Handed> {
        let mut handed = Vec::new();
        let Some(playing) = self.playing.front_mut().filter(|_| !self.lost) else { return handed };
        if playing.paused {
            return handed;
        }
        if !playing.take(SAMPLES_PER_CALLBACK, &mut handed) {
            let speak = playing.speak;
            self.playing.pop_front();
            due.schedule(now_ms, Input::Playback(PlaybackEvent::Drained { speak }));
            return handed;
        }
        playing.since_report = playing.since_report.saturating_add(CALLBACK_MS);
        if playing.since_report >= REPORT_MS {
            playing.since_report = 0;
            let (clause, samples_played) = playing.position();
            let speak = playing.speak;
            due.schedule(
                now_ms,
                Input::Playback(PlaybackEvent::Played { speak, clause, samples_played }),
            );
        }
        handed
    }
}

impl Playing {
    /// The clause playing and its samples played, or the last position reached.
    fn position(&self) -> (u16, u32) {
        self.current.map_or(self.last, |(clause, _, played)| (clause, played))
    }

    /// Takes up to `budget` samples, noting them in `handed`; false when nothing was left to
    /// play.
    fn take(&mut self, mut budget: u32, handed: &mut Vec<Handed>) -> bool {
        let mut took = false;
        while budget > 0 {
            let next = self
                .current
                .or_else(|| self.queued.pop_front().map(|(clause, total)| (clause, total, 0)));
            let Some((clause, total, played)) = next else { break };
            let step = budget.min(total.saturating_sub(played));
            budget -= step;
            let played = played.saturating_add(step);
            took = took || step > 0;
            if step > 0 {
                handed.push(Handed { speak: self.speak, clause, samples: step });
            }
            self.last = (clause, played);
            self.current = (played < total).then_some((clause, total, played));
        }
        took
    }
}

/// One scripted brain reply.
#[derive(Debug, Clone, PartialEq)]
pub struct BrainReply {
    /// The text, in the deltas it streams in.
    pub deltas: Vec<String>,
    /// A `jobs_dispatch` call's arguments, sent just after the first delta, or where that would
    /// have come.
    pub dispatch: Option<Value>,
    /// A `jobs_control` call's arguments, sent after any dispatch.
    pub control: Option<Value>,
    /// Whether the turn ends in an error.
    pub fail: bool,
    /// How long the brain sends nothing before this answer, ms: a stalled instance, which
    /// hears no interrupt until the stall ends and then sends its whole answer.
    pub stall_ms: Option<u64>,
    /// How its calls to the model fail, if they do.
    pub outage: Option<Outage>,
}

impl BrainReply {
    /// A reply of these deltas.
    #[must_use]
    pub fn text(deltas: &[&str]) -> Self {
        Self {
            deltas: deltas.iter().map(|d| (*d).to_owned()).collect(),
            dispatch: None,
            control: None,
            fail: false,
            stall_ms: None,
            outage: None,
        }
    }

    /// The same reply, dispatching a general job named `title` that does `task`.
    #[must_use]
    pub fn dispatching(mut self, title: &str, task: &str) -> Self {
        self.dispatch = Some(json!({ "kind": "general", "task": task, "title_hint": title }));
        self
    }

    /// The same reply, dispatching a job with exactly these `jobs_dispatch` arguments.
    #[must_use]
    pub fn dispatching_args(mut self, args: Value) -> Self {
        self.dispatch = Some(args);
        self
    }

    /// The same reply, calling `jobs_control` with these arguments.
    #[must_use]
    pub fn controlling(mut self, args: Value) -> Self {
        self.control = Some(args);
        self
    }

    /// The same reply after the brain stalls for `ms`.
    #[must_use]
    pub const fn stalling(mut self, ms: u64) -> Self {
        self.stall_ms = Some(ms);
        self
    }

    /// The same reply, whose calls to the model fail.
    #[must_use]
    pub const fn failing(mut self, outage: Outage) -> Self {
        self.outage = Some(outage);
        self
    }
}

/// How the brain answers one turn: its pace, which the profile draws, and the faults that
/// fired for it.
#[expect(clippy::struct_excessive_bools, reason = "each is drawn by itself")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrainTurn {
    /// Time to the first text, ms.
    pub first_ms: u64,
    /// Time between two deltas, ms.
    pub delta_ms: u64,
    /// A reply nobody scripted dispatches a job.
    pub dispatch: bool,
    /// The turn stalls this long first, unless its scripted reply says otherwise.
    pub stall_ms: Option<u64>,
    /// The turn ends in an error with no text.
    pub fail: bool,
    /// The process exits after the answer's first text, and nothing more of it comes.
    pub crash: bool,
    /// The turn ends well with no words, after any job it starts or changes.
    pub empty: bool,
    /// The turn's calls to the model fail like this, unless its scripted reply says otherwise.
    pub outage: Option<Outage>,
    /// Paid usage credits pay for the answer, which tells of them.
    pub paid: Option<PaidCredits>,
}

impl Default for BrainTurn {
    /// The fixed pace a world a test drives by hand uses, with no fault.
    fn default() -> Self {
        Self {
            first_ms: BRAIN_FIRST_MS,
            delta_ms: BRAIN_DELTA_MS,
            dispatch: false,
            stall_ms: None,
            fail: false,
            crash: false,
            empty: false,
            outage: None,
            paid: None,
        }
    }
}

/// A turn as one brain process has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Answering {
    turn: TurnId,
    /// When the process is asked, ms: until then the turn waits for it, to start or to end the
    /// answer before.
    asked_at: u64,
    /// When the answer ends, ms.
    ends_at: u64,
}

/// One brain process: the instance a slot runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Instance {
    /// Its number, never reused, which it stamps on everything it sends.
    number: u32,
    /// When it has loaded and can answer, ms.
    ready_at: u64,
    /// The newest turn it was sent; an interrupt before its answer ends takes it back.
    live: Option<Answering>,
    /// Until when it is stuck in a stalled answer, ms: it hears no interrupt before then, and a
    /// later turn's answer starts no sooner.
    busy_until: u64,
    /// Whether it dies as it starts or part way through the answer it gives: it keeps its slot
    /// until its `Exited` is delivered, which ends a turn sent to it before then too.
    dying: bool,
}

/// The scripted brain: one process per slot, each with its own instance number. The primary
/// runs from the start as instance 1 (the harness starts it with the run, unasked);
/// `Start`, `Recycle` and `Promote` start a process with the next number and send its `Ready`
/// after a load, and `Stop` ends one. A turn is answered by the slot it was sent to, so a stall
/// in one slot holds up only that slot.
#[derive(Debug)]
pub struct Brain {
    script: VecDeque<BrainReply>,
    slots: BTreeMap<BrainSlot, Instance>,
    /// The last instance number given out.
    last: u32,
    /// The next process started exits in place of its `Ready` (a fault).
    fail_start: bool,
    /// How many did so, each for the next of [`START_EXITS`].
    failed_starts: usize,
    /// How many answers had no words (a fault): each has the next of [`NO_WORDS`].
    empty_answers: usize,
}

impl Default for Brain {
    fn default() -> Self {
        let primary = Instance { number: 1, ready_at: 0, live: None, busy_until: 0, dying: false };
        Self {
            script: VecDeque::new(),
            slots: BTreeMap::from([(BrainSlot::Primary, primary)]),
            last: 1,
            fail_start: false,
            failed_starts: 0,
            empty_answers: 0,
        }
    }
}

impl Brain {
    /// Queues the reply to the next turn.
    pub fn script(&mut self, reply: BrainReply) {
        self.script.push_back(reply);
    }

    /// The brain as the harness starts it with the run, unasked: the primary, instance 1, whose
    /// `Ready` comes at once.
    pub fn started(due: &mut Due) -> Self {
        let brain = Self::default();
        brain.primary_ready(0, due);
        brain
    }

    /// The core is gone, and every brain process with it. The harness starts a fresh
    /// primary with the next core, as it did with the first, with the next instance number and
    /// its `Ready` at once. The script stays.
    pub fn core_gone(&mut self, now_ms: u64, due: &mut Due) {
        self.last = self.last.saturating_add(1);
        let primary =
            Instance { number: self.last, ready_at: 0, live: None, busy_until: 0, dying: false };
        self.slots = BTreeMap::from([(BrainSlot::Primary, primary)]);
        self.primary_ready(now_ms, due);
    }

    /// The `Exited` of `instance`, which ran in `slot`, was delivered: a process that died
    /// leaves its slot now.
    pub fn exited(&mut self, slot: BrainSlot, instance: u32) {
        if self.slots.get(&slot).is_some_and(|running| running.number == instance) {
            self.slots.remove(&slot);
        }
    }

    /// Schedules the primary's `Ready` for `now_ms`.
    fn primary_ready(&self, now_ms: u64, due: &mut Due) {
        if let Some(primary) = self.slots.get(&BrainSlot::Primary) {
            let ready = BrainEvent::Ready {
                which: BrainSlot::Primary,
                instance: primary.number,
                route: Route::CLAUDE,
                model: BRAIN_MODEL.to_owned(),
            };
            due.schedule(now_ms, Input::Brain(ready));
        }
    }

    /// How many brain processes run, each of which holds memory.
    #[must_use]
    pub fn running(&self) -> u32 {
        u32::try_from(self.slots.len()).unwrap_or(u32::MAX)
    }

    /// The instance `slot` runs, if it runs one.
    #[must_use]
    pub fn instance(&self, slot: BrainSlot) -> Option<u32> {
        self.slots.get(&slot).map(|instance| instance.number)
    }

    /// The next process started never gets ready.
    pub const fn fail_next_start(&mut self) {
        self.fail_start = true;
    }

    /// The reply to a turn nobody scripted: a short answer, and a job when the user asked
    /// for a file or `dispatch` says so. That job is a deep answer when the user asked to be
    /// told about something (section 2.3's two speeds), and the general hello file otherwise.
    /// What the user asked to be shown comes on the screen alone, a line at a time. Talk to
    /// someone else in the room, in a turn marked unsure, is ignored.
    fn default_reply(message: &str, dispatch: bool) -> BrainReply {
        let room_talk = message.to_lowercase().contains("want coffee?");
        if room_talk && message.contains(UNSURE) {
            BrainReply::text(&["---ignore---"])
        } else if message.contains("show me") {
            BrainReply::text(&["---hud---\n| River | Length |\n", "| Nile | 6,650 km |\n"])
        } else if dispatch && message.contains("tell me about") && !message.contains("file") {
            BrainReply::text(&["Rivers carry rain to the sea. ", "I'm checking for more."])
                .dispatching_args(json!({
                    "kind": "deep_answer", "task": "Find out more about rivers", "depth": "deep",
                    "title_hint": "the rivers question", "topic": "rivers"
                }))
        } else if dispatch || message.contains("file") {
            BrainReply::text(&["Sure, I will start that. ", "It takes a moment."])
                .dispatching("the hello file", "create hello.txt containing hi")
        } else {
            BrainReply::text(&[
                "Here is a short answer, ",
                "in two clauses. ",
                "And a last sentence.",
            ])
        }
    }

    /// Starts a fresh process in `slot`: the next instance number, and after a load its `Ready`,
    /// or its `Exited` when it cannot start.
    fn start(&mut self, now_ms: u64, slot: BrainSlot, due: &mut Due) {
        self.last = self.last.saturating_add(1);
        let (number, dying) = (self.last, std::mem::take(&mut self.fail_start));
        let ready_at = now_ms.saturating_add(BRAIN_START_MS);
        self.slots.insert(slot, Instance { number, ready_at, live: None, busy_until: 0, dying });
        let event = if dying {
            let reason = next_of(&START_EXITS, &mut self.failed_starts).unwrap_or_default();
            BrainEvent::Exited { which: slot, instance: number, code: None, reason }
        } else {
            let (route, model) = (Route::CLAUDE, BRAIN_MODEL.to_owned());
            BrainEvent::Ready { which: slot, instance: number, route, model }
        };
        due.schedule(ready_at, Input::Brain(event));
    }

    /// Ends `instance`, which ran in `slot`, as the core ordered: nothing more of it comes, then
    /// its `Exited`.
    fn end(now_ms: u64, slot: BrainSlot, instance: Instance, code: Option<i32>, due: &mut Due) {
        due.drop_where(|input| of_instance(input, instance.number, None));
        let exited = BrainEvent::Exited {
            which: slot,
            instance: instance.number,
            code,
            reason: BrainExit::Ordered,
        };
        due.schedule(now_ms.saturating_add(BRAIN_INTERRUPT_MS), Input::Brain(exited));
    }

    /// Answers a `Turn` sent to `slot`, from the slot's process, or refuses it at once when the
    /// slot has none.
    fn turn(
        &mut self,
        now_ms: u64,
        (slot, turn, authority): (BrainSlot, TurnId, TurnAuthority),
        message: &str,
        pace: BrainTurn,
        due: &mut Due,
    ) {
        // No process takes it: it ends at once, from instance 0, as in the harness.
        let Some(mut instance) = self.slots.get(&slot).copied() else {
            let refused = turn_done(0, turn, true);
            due.schedule(now_ms.saturating_add(BRAIN_INTERRUPT_MS), Input::Brain(refused));
            return;
        };
        if instance.dying {
            // It waits for the process, and the exit already due ends it, as in the harness.
            return;
        }
        let mut reply =
            self.script.pop_front().unwrap_or_else(|| Self::default_reply(message, pace.dispatch));
        if pace.fail {
            reply.deltas.clear();
            reply.dispatch = None;
            reply.control = None;
            reply.fail = true;
        }
        if pace.empty {
            let sent = next_of(&NO_WORDS, &mut self.empty_answers).unwrap_or_default();
            reply.deltas = sent.iter().map(|text| (*text).to_owned()).collect();
        }
        if pace.crash {
            reply.deltas.truncate(1);
            reply.dispatch = None;
            reply.control = None;
        }
        reply.stall_ms = reply.stall_ms.or(pace.stall_ms);
        reply.outage = reply.outage.or(pace.outage);
        let start = now_ms.max(instance.ready_at).max(instance.busy_until);
        let sent = Sent { number: instance.number, turn, authority };
        let end = answer(start, sent, &reply, pace, due);
        if pace.crash {
            // The process dies where its answer would have ended, and keeps its slot until then.
            let number = instance.number;
            due.drop_where(|input| {
                matches!(input, Input::Brain(BrainEvent::TurnDone { instance, .. })
                    if *instance == number)
            });
            instance.dying = true;
            self.slots.insert(slot, instance);
            let exited = BrainEvent::Exited {
                which: slot,
                instance: number,
                code: Some(CRASH_CODE),
                reason: BrainExit::Other,
            };
            due.schedule(end, Input::Brain(exited));
            return;
        }
        instance.live = Some(Answering { turn, asked_at: start, ends_at: end });
        if reply.stall_ms.is_some() {
            instance.busy_until = instance.busy_until.max(end);
        }
        self.slots.insert(slot, instance);
    }

    /// Answers a brain command; `pace` says how a `Turn` is answered.
    pub fn command(&mut self, now_ms: u64, cmd: &BrainCmd, pace: BrainTurn, due: &mut Due) {
        match cmd {
            BrainCmd::Turn { slot, turn, message, authority } => {
                let sent = (*slot, *turn, *authority);
                self.turn(now_ms, sent, message, pace, due);
            }
            BrainCmd::Interrupt { slot } => {
                // A turn already answered has nothing left to end. A process stuck in a stall
                // hears no interrupt: its whole answer still comes, late. And a turn that waits
                // for its process is dropped before it was asked, so nothing comes of it, not even
                // an end, as in the harness.
                if let Some(instance) = self.slots.get_mut(slot)
                    && let Some(Answering { turn, asked_at, ends_at }) = instance.live
                    && now_ms < ends_at
                    && (now_ms < asked_at || now_ms >= instance.busy_until)
                {
                    let number = instance.number;
                    instance.live = None;
                    due.drop_where(|input| of_instance(input, number, Some(turn)));
                    if now_ms < asked_at {
                        instance.busy_until = instance.busy_until.min(asked_at);
                        return;
                    }
                    let done = Input::Brain(turn_done(number, turn, false));
                    due.schedule(now_ms.saturating_add(BRAIN_INTERRUPT_MS), done);
                }
            }
            BrainCmd::Recycle { slot, .. } => {
                if let Some(old) = self.slots.remove(slot) {
                    Self::end(now_ms, *slot, old, Some(0), due);
                    self.start(now_ms, *slot, due);
                }
            }
            BrainCmd::Promote { slot } => {
                if *slot == BrainSlot::Primary {
                    return;
                }
                let Some(promoted) = self.slots.remove(slot) else { return };
                // A spare still loading becomes ready as the primary only. So does one that is
                // dying, unlike in the harness, which is for the day the core promotes any.
                let number = promoted.number;
                due.drop_where(|input| {
                    if let Input::Brain(BrainEvent::Ready { instance, .. }) = input {
                        *instance == number
                    } else {
                        false
                    }
                });
                if let Some(old) = self.slots.insert(BrainSlot::Primary, promoted) {
                    Self::end(now_ms, BrainSlot::Primary, old, None, due);
                }
                let ready = BrainEvent::Ready {
                    which: BrainSlot::Primary,
                    instance: promoted.number,
                    route: Route::CLAUDE,
                    model: BRAIN_MODEL.to_owned(),
                };
                due.schedule(now_ms.max(promoted.ready_at), Input::Brain(ready));
                self.start(now_ms, *slot, due);
            }
            BrainCmd::Start { slot } => {
                if !self.slots.contains_key(slot) {
                    self.start(now_ms, *slot, due);
                }
            }
            BrainCmd::Stop { slot } => {
                if let Some(old) = self.slots.remove(slot) {
                    Self::end(now_ms, *slot, old, Some(0), due);
                }
            }
        }
    }
}

/// The next of `all`, of which `taken` were taken already, and the first again after the last.
fn next_of<T: Copy>(all: &[T], taken: &mut usize) -> Option<T> {
    let next = taken.checked_rem(all.len()).and_then(|at| all.get(at)).copied();
    *taken = taken.saturating_add(1);
    next
}

/// A turn as one brain instance was sent it.
#[derive(Debug, Clone, Copy)]
struct Sent {
    /// The instance that answers it.
    number: u32,
    turn: TurnId,
    authority: TurnAuthority,
}

impl Sent {
    /// What the instance tells of one call to the model.
    fn calls(self) -> impl Fn(Option<FailedCall>) -> Input {
        let Self { number: instance, turn, .. } = self;
        move |failed| Input::Brain(BrainEvent::Service { instance, turn, failed })
    }
}

/// Schedules a reply's deltas, its calls and its end from `start_ms` at `pace`, after its
/// stall and around its outage; returns when it ends, which is after its calls.
fn answer(start_ms: u64, sent: Sent, reply: &BrainReply, pace: BrainTurn, due: &mut Due) -> u64 {
    let Sent { number, turn, authority } = sent;
    let gives_up = |at, due: &mut Due| {
        due.schedule(at, Input::Brain(turn_done(number, turn, true)));
        at
    };
    let write = |mut at: u64, deltas: &[&str], due: &mut Due| {
        for text in deltas {
            let text = Untrusted::new((*text).to_owned());
            let delta = BrainEvent::TextDelta { instance: number, turn, text };
            due.schedule(at, Input::Brain(delta));
            at = at.saturating_add(pace.delta_ms);
        }
        at
    };
    let deltas: Vec<_> = reply.deltas.iter().map(String::as_str).collect();
    let mut start = start_ms.saturating_add(reply.stall_ms.unwrap_or(0));
    // An outage comes before all of the answer, or in the middle of it.
    let mut middle = reply.outage;
    let calls_a_tool = reply.dispatch.is_some() || reply.control.is_some();
    let (before, after) = if let Some(outage) = reply.outage
        && !outage.came.has_first_text(calls_a_tool)
    {
        middle = None;
        let fails_at = match outage.came.lost() {
            "" => start,
            lost => write(start.saturating_add(pace.first_ms), &[lost], due),
        };
        match outage.schedule(fails_at, sent.calls(), due) {
            Ok(through) => start = through,
            Err(end) => return gives_up(end, due),
        }
        (deltas.as_slice(), [].as_slice())
    } else if middle.is_some() {
        deltas.split_at_checked(1).unwrap_or_default()
    } else {
        (deltas.as_slice(), [].as_slice())
    };
    let first = start.saturating_add(pace.first_ms);
    if let Some(paid) = pace.paid {
        due.schedule(first, paid::told(paid));
    }
    let mut at = write(first, before, due);
    let calls = [("jobs_dispatch", &reply.dispatch, 20), ("jobs_control", &reply.control, 40)];
    for (tool, args, after) in calls {
        if let Some(call) =
            args.as_ref().and_then(|args| tool_call(number, turn, authority, tool, args))
        {
            let called = first.saturating_add(after);
            due.schedule(called, Input::ToolCall(call));
            at = at.max(called.saturating_add(20));
        }
    }
    if let Some(outage) = middle {
        let lost = outage.came.lost();
        if !lost.is_empty() {
            at = write(at, &[lost], due);
        }
        match outage.schedule(at, sent.calls(), due) {
            Ok(through) => at = write(through.saturating_add(pace.first_ms), after, due),
            Err(end) => return gives_up(end, due),
        }
    }
    due.schedule(at, Input::Brain(turn_done(number, turn, reply.fail)));
    at
}

fn turn_done(instance: u32, turn: TurnId, is_error: bool) -> BrainEvent {
    BrainEvent::TurnDone { instance, turn, cost: Cost::default(), context_tokens: 1_000, is_error }
}

/// The brain's call of `tool`, over the instance's own shim connection (the tool names it is
/// given always parse).
fn tool_call(
    number: u32,
    turn: TurnId,
    authority: TurnAuthority,
    tool: &str,
    args: &Value,
) -> Option<ToolCallRequest> {
    Some(ToolCallRequest {
        caller: Caller::Shim { connection: u64::from(number), role: ShimRole::Brain },
        origin: CallOrigin::Brain { turn, authority },
        tool: ToolName::new(tool).ok()?,
        args: Untrusted::new(args.clone()),
        paths: Vec::new(),
        urls: Vec::new(),
        traceparent: None,
        tool_use_id: None,
    })
}

/// Whether `input` comes from the brain instance `number`, for `turn` when one is named.
fn of_instance(input: &Input, number: u32, turn: Option<TurnId>) -> bool {
    let ours = |t: TurnId| turn.is_none_or(|turn| turn == t);
    let text = matches!(
        input,
        Input::Brain(
            BrainEvent::TextDelta { instance, turn: t, .. }
                | BrainEvent::Service { instance, turn: t, .. }
                | BrainEvent::TurnDone { instance, turn: t, .. }
        ) if *instance == number && ours(*t)
    );
    let ready = turn.is_none()
        && matches!(input, Input::Brain(BrainEvent::Ready { instance, .. }) if *instance == number);
    let shim = Caller::Shim { connection: u64::from(number), role: ShimRole::Brain };
    let call = matches!(
        input,
        Input::ToolCall(request)
            if request.caller == shim
                && matches!(request.origin, CallOrigin::Brain { turn: t, .. } if ours(t))
    );
    text || ready || call
}

/// How a worker session's job goes wrong (the faults [`crate::faults::WORKER_CRASH`],
/// [`crate::faults::WORKER_SLOW`], [`crate::faults::WORKER_NO_ANSWER`] and
/// [`crate::faults::WORKER_PAID`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WorkerFault {
    /// It does not.
    #[default]
    None,
    /// The session exits after its hook, before it finishes.
    Crash,
    /// Everything after the `Bind` comes [`SLOW_WORKER_MS`] later.
    Slow,
    /// Calls to the model get no answer, from the job's first one on or from the one after its
    /// write.
    NoAnswer(Outage),
    /// Paid usage credits pay for the turn's first answer, which tells of them.
    Paid(PaidCredits),
}

/// The scripted worker sessions.
#[derive(Debug, Default)]
pub struct Workers {
    hooks: u64,
    /// How long a turn's work takes, ms, when a test set it; otherwise `WORKER_DONE_MS`.
    work_ms: Option<u64>,
    /// How the calls to the model of each turn go that no fault takes, when a test set it.
    outage: Option<Outage>,
}

impl Workers {
    /// Makes every turn's work from now on take `ms` before its `TurnDone`.
    pub const fn set_work_ms(&mut self, ms: u64) {
        self.work_ms = Some(ms);
    }

    /// Makes each turn of a job from now on meet `outage`.
    pub const fn set_outage(&mut self, outage: Outage) {
        self.outage = Some(outage);
    }

    /// How long a turn's work takes, ms.
    const fn work(&self) -> u64 {
        match self.work_ms {
            Some(ms) => ms,
            None => WORKER_DONE_MS,
        }
    }

    /// How the calls to the model go of a turn that `fault` takes, when they get no answer.
    const fn outage_of(&self, fault: WorkerFault) -> Option<Outage> {
        match fault {
            WorkerFault::NoAnswer(outage) => Some(outage),
            WorkerFault::None => self.outage,
            WorkerFault::Crash | WorkerFault::Slow | WorkerFault::Paid(_) => None,
        }
    }

    /// The turn that a session bound to a job of `kind` begins with.
    fn first_turn(
        &mut self,
        now_ms: u64,
        session: WorkerSessionId,
        kind: JobKind,
        fault: WorkerFault,
        due: &mut Due,
    ) {
        let deep = kind == JobKind::DeepAnswer;
        let init = WorkerEvent::Init {
            session_id: format!("sim-{session}"),
            model: "sim-model".to_owned(),
            tools: vec!["Write".to_owned()],
            mcp_servers: vec!["eileen:connected".to_owned()],
            plugins: Vec::new(),
            capabilities: Vec::new(),
        };
        let late = if fault == WorkerFault::Slow { SLOW_WORKER_MS } else { 0 };
        let mut from = now_ms.saturating_add(late);
        let first_call = from.saturating_add(WORKER_INIT_MS.min(self.work()));
        due.schedule(first_call, Input::Worker(session, init));
        if let WorkerFault::Paid(paid) = fault {
            due.schedule(first_call, paid::told_in(session, paid));
        }
        let outage = self.outage_of(fault);
        if let Some(outage) = outage.filter(|outage| !outage.came.has_first_text(true)) {
            let Some(lost) = lost_to(outage, first_call, session, due) else { return };
            from = from.saturating_add(lost);
        }
        let write = from.saturating_add(WORKER_HOOK_MS);
        if !deep {
            self.hooks = self.hooks.saturating_add(1);
            due.schedule(write, Input::Hook(session, write_hook(self.hooks)));
        }
        if let Some(outage) = outage.filter(|outage| outage.came.has_first_text(true)) {
            let Some(lost) = lost_to(outage, write, session, due) else { return };
            from = from.saturating_add(lost);
        }
        if fault == WorkerFault::Crash {
            let exited = WorkerEvent::Exited { code: Some(WORKER_CRASH_CODE) };
            let at = from.saturating_add(WORKER_CRASH_MS);
            due.schedule(at, Input::Worker(session, exited));
            return;
        }
        let done = WorkerEvent::TurnDone {
            cost: Cost::default(),
            is_error: false,
            summary: Untrusted::new(if deep { DEEP_ANSWER } else { WRITTEN }.to_owned()),
        };
        let at = from.saturating_add(self.work());
        due.schedule(at, Input::Worker(session, done));
    }

    /// Answers a worker command; `fault` says how a `Bind` goes wrong, or the calls of a `Prompt`'s
    /// turn, if they do.
    pub fn command(
        &mut self,
        now_ms: u64,
        session: WorkerSessionId,
        cmd: &WorkerCmd,
        fault: WorkerFault,
        due: &mut Due,
    ) {
        match cmd {
            WorkerCmd::Start(_) => {
                let ready = WorkerEvent::Ready { pid: 4_000 };
                due.schedule(now_ms.saturating_add(WORKER_START_MS), Input::Worker(session, ready));
            }
            WorkerCmd::Bind(binding) => {
                self.first_turn(now_ms, session, binding.kind, fault, due);
            }
            WorkerCmd::Prompt { .. } => {
                let mut from = now_ms;
                // After the turn that an `Interrupt` ends for it.
                let first_call = from.saturating_add(WORKER_INIT_MS);
                if let WorkerFault::Paid(paid) = fault {
                    due.schedule(first_call, paid::told_in(session, paid));
                }
                if let Some(outage) = self.outage_of(fault) {
                    let Some(lost) = lost_to(outage, first_call, session, due) else { return };
                    from = from.saturating_add(lost);
                }
                let done = WorkerEvent::TurnDone {
                    cost: Cost::default(),
                    is_error: false,
                    summary: Untrusted::new("Done as you asked.".to_owned()),
                };
                due.schedule(from.saturating_add(self.work()), Input::Worker(session, done));
            }
            WorkerCmd::Interrupt => {
                let ends = |input: &Input| matches!(input, Input::Worker(s, WorkerEvent::TurnDone { .. }) if *s == session);
                let tells = |input: &Input| {
                    let of_calls = matches!(
                        input,
                        Input::Worker(_, WorkerEvent::Service { .. } | WorkerEvent::RateLimit(_))
                    );
                    of_calls && of_session(input, session)
                };
                // The turn in progress alone: the words of a steer before it wait for their own.
                if let Some(end) = due.first_at(ends) {
                    due.drop_until(end, |input| ends(input) || tells(input));
                    let stopped = WorkerEvent::TurnDone {
                        cost: Cost::default(),
                        is_error: true,
                        summary: Untrusted::new(String::new()),
                    };
                    let at = now_ms.saturating_add(WORKER_INTERRUPT_MS);
                    due.schedule(at, Input::Worker(session, stopped));
                }
            }
            WorkerCmd::Cancel => {
                due.drop_where(|input| of_session(input, session));
                let exited = WorkerEvent::Exited { code: None };
                due.schedule(now_ms.saturating_add(20), Input::Worker(session, exited));
            }
            WorkerCmd::SetBypass { .. }
            | WorkerCmd::Recycle
            | WorkerCmd::RemoveWorktree
            | WorkerCmd::RestoreSnapshot { .. } => {}
        }
    }
}

/// Schedules the calls of a job's turn that meet `outage` from `at` on: how much later the rest of
/// its work comes, or none when the turn ends there in an error.
fn lost_to(outage: Outage, at: u64, session: WorkerSessionId, due: &mut Due) -> Option<u64> {
    let told = |failed| Input::Worker(session, WorkerEvent::Service { failed });
    match outage.schedule(at, told, due) {
        Ok(through) => Some(through.saturating_sub(at)),
        Err(end) => {
            let failed = WorkerEvent::TurnDone {
                cost: Cost::default(),
                is_error: true,
                summary: Untrusted::new("API Error: no answer".to_owned()),
            };
            due.schedule(end, Input::Worker(session, failed));
            None
        }
    }
}

/// A `PreToolUse` for a write of `hello.txt` in the job's folder.
fn write_hook(request: u64) -> HookRequest {
    HookRequest::PreToolUse {
        request,
        tool_name: "Write".to_owned(),
        tool_input: Untrusted::new(json!({ "file_path": "hello.txt", "content": "hi" })),
        tool_use_id: format!("toolu_sim_{request}"),
        paths: vec![PathFact {
            arg: "file_path".to_owned(),
            class: PathClass::JobFolder,
            access: PathAccess::Write,
            canonical: Personal::new("hello.txt".to_owned()),
            runs_code: false,
            opens_web: false,
            git_component: false,
            program_settings: false,
        }],
        git: Vec::new(),
        urls: Vec::new(),
    }
}

/// Whether `input` comes from the worker session `session`.
fn of_session(input: &Input, session: WorkerSessionId) -> bool {
    matches!(input, Input::Worker(s, _) | Input::Hook(s, _) if *s == session)
}

#[cfg(test)]
mod tests {
    use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
    use eileen_contracts::core_io::{AudioCmd, Input, PlaybackEvent};
    use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainExit, BrainSlot, ServiceProblem};
    use eileen_contracts::ids::{SpeakId, TurnId, Untrusted};
    use eileen_contracts::jobs::{Route, TurnAuthority};
    use eileen_contracts::speech::{SpeechCmd, VoiceEvent};

    use super::{
        BRAIN_MODEL, BRAIN_START_MS, Brain, BrainReply, BrainTurn, CALLBACK_MS, CRASH_CODE, Came,
        Device, Due, HEARTBEAT_MS, LOAD_MS, Outage, Process, SLOW_LOAD_MS, Speech, Then, UNSURE,
        turn_done,
    };

    const fn speak() -> SpeakId {
        SpeakId::from_parts(1, 1)
    }

    fn drain(due: &mut Due, now_ms: u64) -> Vec<Input> {
        std::iter::from_fn(|| due.pop(now_ms)).collect()
    }

    /// Delivers what is due by `now_ms` back to the speech process, as the world does.
    fn deliver(speech: &mut Speech, due: &mut Due, now_ms: u64) -> Vec<Input> {
        let inputs = drain(due, now_ms);
        for input in &inputs {
            speech.delivered(now_ms, input, due);
        }
        inputs
    }

    /// A speech process that loaded and is ready, with nothing scheduled.
    fn ready(due: &mut Due) -> Speech {
        let mut speech = Speech::default();
        speech.sidecar(0, SidecarCmd::Start, due);
        deliver(&mut speech, due, LOAD_MS);
        due.drop_where(|_| true);
        speech
    }

    const fn beat() -> Input {
        Input::Sidecar(SidecarId::Speech, SidecarEvent::Heartbeat)
    }

    #[test]
    fn the_speech_process_loads_beats_hangs_and_is_killed() {
        let mut speech = Speech::default();
        let mut due = Due::default();
        let say = SpeechCmd::Speak {
            speak: speak(),
            voice: String::new(),
            clauses: vec!["One.".to_owned()],
            whole_line: String::new(),
        };
        speech.command(0, &say, &mut due);
        assert_eq!(
            drain(&mut due, 0),
            [Input::Voice(VoiceEvent::SpeakDone { speak: speak() })],
            "before it is started, a `Speak` is done with no clause"
        );
        speech.sidecar(0, SidecarCmd::Start, &mut due);
        assert!(deliver(&mut speech, &mut due, LOAD_MS - 1).is_empty(), "still loading");
        let ready = deliver(&mut speech, &mut due, LOAD_MS);
        assert!(
            matches!(
                ready.as_slice(),
                [Input::Sidecar(SidecarId::Speech, SidecarEvent::Ready { .. })]
            ),
            "{ready:?}"
        );
        assert_eq!(speech.process(), Process::Up);
        let first = LOAD_MS + HEARTBEAT_MS;
        assert_eq!(deliver(&mut speech, &mut due, first), [beat()], "a second later");
        assert_eq!(deliver(&mut speech, &mut due, first + HEARTBEAT_MS), [beat()], "and on");
        speech.hang(&mut due);
        assert!(due.is_empty(), "a hung process sends nothing");
        speech.command(5_000, &say, &mut due);
        assert!(due.is_empty(), "not even `SpeakDone`");
        speech.sidecar(9_000, SidecarCmd::HangDumpThenKill, &mut due);
        assert_eq!(
            drain(&mut due, 9_050),
            [Input::Sidecar(SidecarId::Speech, SidecarEvent::Exited { code: None })],
            "the supervisor reports the kill's exit"
        );
        speech.stick_loads(true);
        speech.sidecar(10_000, SidecarCmd::Restart, &mut due);
        assert!(due.is_empty(), "a stuck load never sends `Ready`");
        speech.crash(11_000, &mut due);
        assert!(
            matches!(
                drain(&mut due, 11_000).as_slice(),
                [Input::Sidecar(SidecarId::Speech, SidecarEvent::Exited { code: Some(_) })]
            ),
            "a crash exits at once"
        );
    }

    #[test]
    fn the_speech_process_reports_each_clause_then_done() {
        let mut due = Due::default();
        let mut speech = ready(&mut due);
        let cmd = SpeechCmd::Speak {
            speak: speak(),
            voice: String::new(),
            clauses: vec!["One.".to_owned(), "Two two.".to_owned()],
            whole_line: String::new(),
        };
        speech.command(0, &cmd, &mut due);
        let inputs = drain(&mut due, 1_000);
        assert!(
            matches!(
                inputs.as_slice(),
                [
                    Input::Voice(VoiceEvent::ClauseReady { clause: 0, chars: 4, .. }),
                    Input::Voice(VoiceEvent::ClauseReady { clause: 1, chars: 8, .. }),
                    Input::Voice(VoiceEvent::SpeakDone { .. }),
                ]
            ),
            "{inputs:?}"
        );
        speech.command(0, &cmd, &mut due);
        assert!(
            matches!(
                drain(&mut due, 1_000).first(),
                Some(Input::Voice(VoiceEvent::ClauseReady { clause: 2, .. }))
            ),
            "clauses of the same utterance are numbered on"
        );
        speech.command(2_000, &cmd, &mut due);
        speech.command(2_000, &SpeechCmd::Cancel { speak: speak() }, &mut due);
        assert!(due.is_empty(), "a cancel drops what was not delivered");
    }

    #[test]
    fn the_device_plays_in_callbacks_reports_and_drains() {
        let mut device = Device::new();
        let mut due = Due::default();
        device.clause_ready(speak(), 0, 1_000);
        let mut now = 0;
        let mut inputs = Vec::new();
        for _ in 0..10 {
            now += CALLBACK_MS;
            device.callback(now, &mut due);
            inputs.extend(drain(&mut due, now));
        }
        assert_eq!(
            inputs,
            [
                Input::Playback(PlaybackEvent::Played {
                    speak: speak(),
                    clause: 0,
                    samples_played: 1_000
                }),
                Input::Playback(PlaybackEvent::Drained { speak: speak() }),
            ],
            "five callbacks play 1,000 samples and report at 50 ms; the sixth drains"
        );
        device.clause_ready(speak(), 1, 24_000);
        device.command(now, &AudioCmd::Pause { speak: speak() }, &mut due);
        assert!(
            matches!(
                drain(&mut due, now).as_slice(),
                [Input::Playback(PlaybackEvent::Paused { .. })]
            ),
            "a pause is reported"
        );
        for _ in 0..10 {
            now += CALLBACK_MS;
            device.callback(now, &mut due);
        }
        assert!(due.is_empty(), "nothing plays while paused");
        device.command(now, &AudioCmd::Resume { speak: speak() }, &mut due);
        for _ in 0..5 {
            now += CALLBACK_MS;
            device.callback(now, &mut due);
        }
        assert_eq!(
            drain(&mut due, now),
            [Input::Playback(PlaybackEvent::Played {
                speak: speak(),
                clause: 1,
                samples_played: 1_200
            })],
            "resumed from the paused sample, reported after 50 ms"
        );
        device.command(now, &AudioCmd::Stop { speak: speak() }, &mut due);
        assert!(
            matches!(
                drain(&mut due, now).as_slice(),
                [Input::Playback(PlaybackEvent::Stopped { samples_played: 1_200, .. })]
            ),
            "a stop is reported where it stopped"
        );
        assert!(device.speaking().is_empty(), "and forgotten");
    }

    #[test]
    fn a_lost_device_takes_nothing_and_says_so_once_for_each_utterance() {
        let (mut device, mut due) = (Device::new(), Due::default());
        let (one, two) = (speak(), SpeakId::from_parts(2, 2));
        device.clause_ready(one, 0, 24_000);
        device.callback(10, &mut due);
        assert!(!device.stalls(one), "it plays");
        device.lose();
        assert_eq!(device.callback(20, &mut due), [], "it takes nothing");
        assert!(!device.stalls(one), "the core knows of this one");
        device.clause_ready(one, 1, 24_000);
        device.command(20, &AudioCmd::Stop { speak: one }, &mut due);
        assert_eq!(drain(&mut due, 20), [], "nothing says yet where it stopped");
        assert!(device.stalls(two), "the next");
        // The world tells the device of each `Stalled` that the core hears.
        device.lose();
        device.clause_ready(two, 0, 24_000);
        assert!(!device.stalls(two), "once");
        device.clause_ready(two, 1, 24_000);
        assert_eq!(device.speaking(), [], "and none of it is kept");
        let stopped = |speak, samples_played| {
            Input::Playback(PlaybackEvent::Stopped { speak, clause: 0, samples_played })
        };
        device.command(30, &AudioCmd::Stop { speak: two }, &mut due);
        assert_eq!(drain(&mut due, 30), [stopped(two, 0)], "it never began");
        device.found(40, &mut due);
        assert_eq!(drain(&mut due, 40), [stopped(one, 240)], "now it is known where this one did");
        assert!(!device.stalls(two), "there is a device again");
        device.clause_ready(two, 2, 24_000);
        assert_eq!(device.callback(50, &mut due).len(), 1, "and what comes now plays");
    }

    fn turn(n: u128) -> (TurnId, BrainCmd) {
        turn_to(BrainSlot::Primary, n)
    }

    fn turn_to(slot: BrainSlot, n: u128) -> (TurnId, BrainCmd) {
        let turn = TurnId::from_parts(0, n);
        let cmd = BrainCmd::Turn {
            slot,
            turn,
            message: "[heard] tell me about rivers".to_owned(),
            authority: TurnAuthority::Addressed,
        };
        (turn, cmd)
    }

    /// Everything scheduled, in time order, with when it comes.
    fn all(due: &mut Due) -> Vec<(u64, Input)> {
        std::iter::from_fn(|| due.next_at().and_then(|at| due.pop(at).map(|input| (at, input))))
            .collect()
    }

    /// When each of `turn`'s text deltas and its end come, and whether it ended in an error.
    fn timeline(items: &[(u64, Input)], turn: TurnId) -> (Vec<u64>, Option<(u64, bool)>) {
        let mut deltas = Vec::new();
        let mut done = None;
        for (at, input) in items {
            if let Input::Brain(BrainEvent::TextDelta { turn: t, .. }) = input
                && *t == turn
            {
                deltas.push(*at);
            }
            if let Input::Brain(BrainEvent::TurnDone { turn: t, is_error, .. }) = input
                && *t == turn
            {
                done = Some((*at, *is_error));
            }
        }
        (deltas, done)
    }

    #[test]
    fn the_brain_answers_at_its_pace_and_an_interrupt_ends_the_turn() {
        let mut due = Due::default();
        let mut brain = Brain::default();
        let pace = BrainTurn { first_ms: 300, delta_ms: 100, ..BrainTurn::default() };
        let (one, cmd) = turn(1);
        brain.script(BrainReply::text(&["One. ", "Two. ", "Three."]));
        brain.command(1_000, &cmd, pace, &mut due);
        let (deltas, done) = timeline(&all(&mut due), one);
        assert_eq!(deltas, [1_300, 1_400, 1_500], "first text after 300 ms, then every 100");
        assert_eq!(done, Some((1_600, false)), "done after the last delta");
        let (two, cmd) = turn(2);
        brain.command(2_000, &cmd, pace, &mut due);
        brain.command(2_100, &BrainCmd::Interrupt { slot: BrainSlot::Primary }, pace, &mut due);
        let (deltas, done) = timeline(&all(&mut due), two);
        assert!(deltas.is_empty(), "an interrupt drops what was not sent: {deltas:?}");
        assert_eq!(done, Some((2_150, false)), "and ends the turn 50 ms later");
    }

    #[test]
    fn a_stalled_brain_sends_its_whole_answer_late_and_hears_no_interrupt() {
        let mut due = Due::default();
        let mut brain = Brain::default();
        let pace = BrainTurn { first_ms: 300, delta_ms: 100, ..BrainTurn::default() };
        let (one, cmd) = turn(1);
        brain.script(BrainReply::text(&["One. ", "Two."]).stalling(20_000));
        brain.command(0, &cmd, pace, &mut due);
        brain.command(5_000, &BrainCmd::Interrupt { slot: BrainSlot::Primary }, pace, &mut due);
        let (two, cmd) = turn(2);
        brain.command(5_000, &cmd, pace, &mut due);
        // Turn 2 is the newest, but the process is still stuck in turn 1's stall.
        brain.command(6_000, &BrainCmd::Interrupt { slot: BrainSlot::Primary }, pace, &mut due);
        let items = all(&mut due);
        let (deltas, done) = timeline(&items, one);
        assert_eq!(deltas, [20_300, 20_400], "the whole answer, after the stall");
        assert_eq!(done, Some((20_500, false)), "and its end, though it was interrupted");
        assert_eq!(timeline(&items, two), (vec![], None), "never asked: it was still waiting");
        let (four, cmd) = turn(4);
        brain.command(30_000, &cmd, pace, &mut due);
        brain.command(30_100, &BrainCmd::Interrupt { slot: BrainSlot::Primary }, pace, &mut due);
        let (deltas, done) = timeline(&all(&mut due), four);
        assert!(deltas.is_empty(), "once the stall is over it hears again: {deltas:?}");
        assert_eq!(done, Some((30_150, false)), "and ends the turn");
        brain.command(40_000, &BrainCmd::Interrupt { slot: BrainSlot::Primary }, pace, &mut due);
        assert!(due.is_empty(), "a turn already ended is not ended twice");
        let failed = BrainTurn { fail: true, ..pace };
        let (three, cmd) = turn(3);
        Brain::default().command(0, &cmd, failed, &mut due);
        assert_eq!(timeline(&all(&mut due), three), (vec![], Some((300, true))), "a failed turn");
    }

    #[test]
    fn an_answer_waits_for_a_call_that_gets_through() {
        let outage = |then, came| Outage { problem: ServiceProblem::Busy, then, came };
        let pace = BrainTurn { first_ms: 300, delta_ms: 100, ..BrainTurn::default() };
        let interrupt = BrainCmd::Interrupt { slot: BrainSlot::Primary };
        let asked = |outage| {
            let (mut brain, mut due) = (Brain::default(), Due::default());
            let (one, cmd) = turn(1);
            brain.script(BrainReply::text(&["One. ", "Two."]).failing(outage));
            brain.command(0, &cmd, pace, &mut due);
            (brain, due, one)
        };
        for (outage, deltas, done) in [
            (outage(Then::Passes(2), Came::Nothing), vec![1_800, 1_900], (2_000, false)),
            (outage(Then::Passes(2), Came::FirstText), vec![300, 2_200], (2_300, false)),
            (outage(Then::Passes(2), Came::Broken), vec![300, 2_200, 2_300], (2_400, false)),
            (outage(Then::GivenUp, Came::Nothing), vec![], (0, true)),
            (outage(Then::GivenUp, Came::FirstText), vec![300], (400, true)),
            (outage(Then::GivenUp, Came::Broken), vec![300], (400, true)),
            // Without a tool call it is all one message.
            (
                outage(Then::Passes(2), Came::BrokenAfterCalls),
                vec![300, 2_200, 2_300],
                (2_400, false),
            ),
        ] {
            let (_, mut due, one) = asked(outage);
            assert_eq!(timeline(&all(&mut due), one), (deltas, Some(done)), "{outage:?}");
        }
        // With one, the first text stands: it is not given again after the call that got through.
        let (mut brain, mut due) = (Brain::default(), Due::default());
        let (one, cmd) = turn(1);
        let reply = BrainReply::text(&["One.\n\n", "Two."]).dispatching("a job", "do it");
        brain.script(reply.failing(outage(Then::Passes(2), Came::BrokenAfterCalls)));
        brain.command(0, &cmd, pace, &mut due);
        let answered = timeline(&all(&mut due), one);
        assert_eq!(answered, (vec![300, 400, 2_300], Some((2_400, false))));
        let (mut brain, mut due, one) = asked(outage(Then::Lasts, Came::Nothing));
        assert_eq!(drain(&mut due, 5_000).len(), 4, "tried for the fourth time after 3.5 s");
        brain.command(5_000, &interrupt, pace, &mut due);
        let rest = all(&mut due);
        assert_eq!((rest.len(), timeline(&rest, one)), (1, (vec![], Some((5_050, false)))));
    }

    #[test]
    fn a_turn_waits_for_a_starting_process_whose_exit_ends_it_if_it_cannot_start() {
        let mut due = Due::default();
        let mut brain = Brain::default();
        let pace = BrainTurn { first_ms: 300, delta_ms: 100, ..BrainTurn::default() };
        let start = BrainCmd::Start { slot: BrainSlot::Fallback };
        let interrupt = BrainCmd::Interrupt { slot: BrainSlot::Fallback };
        let (one, two) = (turn_to(BrainSlot::Fallback, 1), turn_to(BrainSlot::Fallback, 2));
        brain.command(0, &start, pace, &mut due);
        brain.command(0, &one.1, pace, &mut due);
        brain.command(100, &interrupt, pace, &mut due);
        brain.script(BrainReply::text(&["Fresh. "]));
        brain.command(100, &two.1, pace, &mut due);
        let items = all(&mut due);
        assert_eq!(timeline(&items, one.0), (vec![], None), "taken back, it is never asked");
        assert_eq!(timeline(&items, two.0), (vec![2_300], Some((2_400, false))), "the newest is");

        brain.command(3_000, &BrainCmd::Stop { slot: BrainSlot::Fallback }, pace, &mut due);
        all(&mut due);
        brain.fail_next_start();
        brain.command(4_000, &start, pace, &mut due);
        brain.command(4_000, &one.1, pace, &mut due);
        let exited = |instance, reason| BrainEvent::Exited {
            which: BrainSlot::Fallback,
            instance,
            code: None,
            reason,
        };
        let failed = exited(3, BrainExit::Other);
        assert_eq!(all(&mut due), [(6_000, Input::Brain(failed))], "the exit alone ends the turn");
        brain.exited(BrainSlot::Fallback, 3);
        brain.command(7_000, &start, pace, &mut due);
        assert!(
            matches!(all(&mut due)[..], [(9_000, Input::Brain(BrainEvent::Ready { .. }))]),
            "the next one starts"
        );
        brain.command(10_000, &BrainCmd::Stop { slot: BrainSlot::Fallback }, pace, &mut due);
        all(&mut due);
        brain.fail_next_start();
        brain.command(11_000, &start, pace, &mut due);
        let failed = exited(5, BrainExit::CliNotFound);
        assert_eq!(all(&mut due), [(13_000, Input::Brain(failed))], "for the next reason");
    }

    #[test]
    fn an_empty_answer_ends_well_after_its_calls_with_no_words() {
        let mut due = Due::default();
        let mut brain = Brain::default();
        let pace = BrainTurn { first_ms: 300, delta_ms: 100, ..BrainTurn::default() };
        let empty = BrainTurn { empty: true, ..pace };
        let (one, cmd) = turn(1);
        brain.script(BrainReply::text(&["Starting. "]).dispatching("the file", "make a file"));
        brain.command(0, &cmd, empty, &mut due);
        let items = all(&mut due);
        assert!(matches!(items[0], (320, Input::ToolCall(_))), "the call: {items:?}");
        assert_eq!(timeline(&items, one), (vec![], Some((340, false))), "then the end");
        let mut texts = Vec::new();
        for n in 2..=5_u64 {
            brain.command(n * 1_000, &turn(n.into()).1, empty, &mut due);
            for (_, input) in all(&mut due) {
                if let Input::Brain(BrainEvent::TextDelta { text, .. }) = input {
                    texts.push(text);
                } else {
                    let ends_well =
                        matches!(input, Input::Brain(BrainEvent::TurnDone { is_error: false, .. }));
                    assert!(ends_well, "an answer that ends well, not {input:?}");
                }
            }
        }
        let texts: Vec<&str> = texts.iter().map(|text| text.get().as_str()).collect();
        assert_eq!(texts, ["...", "\u{1f44d}", "---hud---\n```\n```\n"], "then nothing again");
    }

    /// The same words are a question when the core is sure that they were for Eileen.
    #[test]
    fn room_talk_is_ignored_only_when_the_core_was_unsure_of_it() {
        let answer = |message: &str| Brain::default_reply(message, false).deltas.concat();
        assert_eq!(answer(&format!("[heard] Want coffee?\n        {UNSURE}")), "---ignore---");
        let sure = answer("[heard] Want coffee?");
        assert!(sure.starts_with("Here is a short answer"), "{sure}");
    }

    /// Which instance sent each of `turn`'s text deltas, in time order.
    fn senders(items: &[(u64, Input)], turn: TurnId) -> Vec<(u64, u32)> {
        items
            .iter()
            .filter_map(|(at, input)| {
                if let Input::Brain(BrainEvent::TextDelta { instance, turn: t, .. }) = input
                    && *t == turn
                {
                    Some((*at, *instance))
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn a_turn_for_an_empty_slot_is_refused_and_a_crash_ends_the_process_after_its_first_text() {
        let mut due = Due::default();
        let mut brain = Brain::default();
        let pace = BrainTurn { first_ms: 300, delta_ms: 100, ..BrainTurn::default() };
        let (one, cmd) = turn_to(BrainSlot::Fallback, 1);
        brain.command(1_000, &cmd, pace, &mut due);
        assert_eq!(brain.instance(BrainSlot::Fallback), None, "nothing started for it");
        assert_eq!(
            all(&mut due),
            [(1_050, Input::Brain(turn_done(0, one, true)))],
            "ended at once, from instance 0"
        );
        brain.script(BrainReply::text(&["First. ", "Second. "]));
        let (two, cmd) = turn(2);
        brain.command(2_000, &cmd, BrainTurn { crash: true, ..pace }, &mut due);
        assert_eq!(brain.instance(BrainSlot::Primary), Some(1), "it runs until it exits");
        brain.command(2_100, &turn(3).1, pace, &mut due);
        let first = BrainEvent::TextDelta {
            instance: 1,
            turn: two,
            text: Untrusted::new("First. ".to_owned()),
        };
        let exited = BrainEvent::Exited {
            which: BrainSlot::Primary,
            instance: 1,
            code: Some(CRASH_CODE),
            reason: BrainExit::Other,
        };
        assert_eq!(
            all(&mut due),
            [(2_300, Input::Brain(first)), (2_400, Input::Brain(exited))],
            "its first text, then its exit, which alone ends both turns"
        );
        brain.exited(BrainSlot::Primary, 1);
        assert_eq!(brain.instance(BrainSlot::Primary), None, "gone once its exit is delivered");
    }

    #[test]
    fn a_stall_in_one_slot_does_not_hold_up_another() {
        let mut due = Due::default();
        let mut brain = Brain::default();
        let pace = BrainTurn { first_ms: 300, delta_ms: 100, ..BrainTurn::default() };
        assert_eq!((brain.instance(BrainSlot::Primary), brain.running()), (Some(1), 1), "primary");
        let (one, cmd) = turn(1);
        brain.script(BrainReply::text(&["Stuck. "]).stalling(20_000));
        brain.command(0, &cmd, pace, &mut due);
        brain.command(5_000, &BrainCmd::Start { slot: BrainSlot::Fallback }, pace, &mut due);
        assert_eq!(brain.instance(BrainSlot::Fallback), Some(2), "the next instance number");
        assert_eq!(brain.running(), 2, "two processes hold memory");
        brain.script(BrainReply::text(&["Fresh. "]));
        let (_, cmd) = turn_to(BrainSlot::Fallback, 1);
        brain.command(5_000, &cmd, pace, &mut due);
        let items = all(&mut due);
        let ready = BrainEvent::Ready {
            which: BrainSlot::Fallback,
            instance: 2,
            route: Route::CLAUDE,
            model: BRAIN_MODEL.to_owned(),
        };
        assert!(items.contains(&(5_000 + BRAIN_START_MS, Input::Brain(ready))), "{items:?}");
        assert_eq!(
            senders(&items, one),
            [(5_000 + BRAIN_START_MS + 300, 2), (20_300, 1)],
            "the fallback answers the same turn first, as another instance"
        );
        brain.command(30_000, &BrainCmd::Stop { slot: BrainSlot::Fallback }, pace, &mut due);
        assert_eq!((brain.instance(BrainSlot::Fallback), brain.running()), (None, 1), "stopped");
        let exited = BrainEvent::Exited {
            which: BrainSlot::Fallback,
            instance: 2,
            code: Some(0),
            reason: BrainExit::Ordered,
        };
        assert_eq!(all(&mut due), [(30_050, Input::Brain(exited))], "and its exit reported");
    }

    #[test]
    fn a_promoted_spare_answers_as_the_primary_and_a_new_spare_starts() {
        let mut due = Due::default();
        let mut brain = Brain::default();
        let pace = BrainTurn::default();
        brain.command(0, &BrainCmd::Start { slot: BrainSlot::Spare }, pace, &mut due);
        brain.command(
            0,
            &BrainCmd::Recycle { slot: BrainSlot::Primary, summary: String::new() },
            pace,
            &mut due,
        );
        assert_eq!(brain.instance(BrainSlot::Primary), Some(3), "a recycled primary is new");
        let (one, cmd) = turn(1);
        brain.command(10_000, &cmd, pace, &mut due);
        brain.command(10_100, &BrainCmd::Promote { slot: BrainSlot::Spare }, pace, &mut due);
        assert_eq!(brain.instance(BrainSlot::Primary), Some(2), "the spare is the primary");
        assert_eq!(brain.instance(BrainSlot::Spare), Some(4), "and a new spare started");
        assert_eq!(brain.running(), 2, "the killed primary holds nothing");
        let items = all(&mut due);
        assert!(senders(&items, one).is_empty(), "the killed primary sends nothing more");
        let killed = BrainEvent::Exited {
            which: BrainSlot::Primary,
            instance: 3,
            code: None,
            reason: BrainExit::Ordered,
        };
        assert!(items.contains(&(10_150, Input::Brain(killed))), "{items:?}");
        // A spare promoted while it still loads is ready once, as the primary, when loaded.
        brain.command(20_000, &BrainCmd::Stop { slot: BrainSlot::Spare }, pace, &mut due);
        brain.command(20_000, &BrainCmd::Start { slot: BrainSlot::Spare }, pace, &mut due);
        brain.command(20_500, &BrainCmd::Promote { slot: BrainSlot::Spare }, pace, &mut due);
        let readies: Vec<(u64, BrainSlot)> = all(&mut due)
            .into_iter()
            .filter_map(|(at, input)| {
                if let Input::Brain(BrainEvent::Ready { which, instance: 5, .. }) = input {
                    Some((at, which))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(readies, [(22_000, BrainSlot::Primary)], "one Ready for the promoted spare");
        assert!(
            items.iter().any(|(_, input)| matches!(
                input,
                Input::Brain(BrainEvent::Ready { which: BrainSlot::Primary, instance: 2, .. })
            )),
            "the core hears which instance is the primary now: {items:?}"
        );
    }

    #[test]
    fn a_slow_load_takes_longer_once() {
        let mut due = Due::default();
        let mut speech = Speech::default();
        speech.slow_next_load();
        speech.sidecar(0, SidecarCmd::Start, &mut due);
        assert_eq!(due.next_at(), Some(LOAD_MS + SLOW_LOAD_MS), "the slow load");
        speech.sidecar(0, SidecarCmd::Restart, &mut due);
        assert_eq!(due.next_at(), Some(LOAD_MS), "the next load is not slow");
    }
}
