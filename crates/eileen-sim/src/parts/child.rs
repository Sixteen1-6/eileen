//! A simulated process beside the core, as the core and the supervisor see it: it loads after a
//! `Start` or `Restart` and says `Ready`, its client's pings come back as a `Heartbeat` every
//! second while it is ready, and `HangDumpThenKill` ends it with `Exited`. A test or a fault can
//! hang it (it sends nothing more), crash it (`Exited` at once), slow its next load or make its
//! loads never finish. The speech process is one, with a voice beside its life, and the HUD's
//! process another.

use eileen_contracts::connectors::{
    ConnectorManifest, Platform, RunsIn, SidecarCmd, SidecarEvent, SidecarId,
};
use eileen_contracts::core_io::Input;
use eileen_contracts::ids::ConnectorId;
use eileen_contracts::speech::VoiceEvent;

use super::Due;

/// How often its client pings the process, ms.
pub const HEARTBEAT_MS: u64 = 1_000;
/// How long the supervisor takes to report the exit of a process the guard killed, ms,
/// unless a test makes the hang dump slower.
const EXIT_MS: u64 = 50;
/// The exit code of a crashed process.
pub(super) const CRASH_CODE: i32 = 1;
/// How much longer a slow load takes, ms (the faults [`crate::faults::SPEECH_SLOW_LOAD`] and
/// [`crate::faults::HUD_SLOW_LOAD`]): well inside the core's 120 s for the speech process and its
/// 30 s for the HUD.
pub const SLOW_LOAD_MS: u64 = 10_000;

/// Where a simulated process stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Process {
    /// Not started.
    #[default]
    Off,
    /// Loading after a `Start` or `Restart`.
    Loading,
    /// Ready: it does its work, and its client's pings come back as heartbeats.
    Up,
    /// Hung: it answers nothing until it is killed.
    Hung,
    /// Ended, by a crash or a kill.
    Dead,
}

/// The life of one simulated process.
#[derive(Debug)]
pub struct Child {
    which: SidecarId,
    /// How long it takes from `Start` or `Restart` to `Ready`, ms.
    load_ms: u64,
    process: Process,
    /// Its loads never finish: no `Ready` comes (a fault a test injects).
    stuck_loads: bool,
    /// How long a kill's `Exited` takes instead of [`EXIT_MS`] (a slow hang dump a test
    /// injects).
    exit_ms: Option<u64>,
    /// The next load takes [`SLOW_LOAD_MS`] longer (a fault).
    slow_load: bool,
}

impl Child {
    /// A process that has not started, and takes `load_ms` to be ready once it does.
    #[must_use]
    pub const fn new(which: SidecarId, load_ms: u64) -> Self {
        let process = Process::Off;
        Self { which, load_ms, process, stuck_loads: false, exit_ms: None, slow_load: false }
    }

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

    /// Makes the next load take [`SLOW_LOAD_MS`] longer.
    pub const fn slow_next_load(&mut self) {
        self.slow_load = true;
    }

    /// Answers the core's command for the process: `Start` and `Restart` load it, and
    /// `HangDumpThenKill` ends it.
    pub fn sidecar(&mut self, now_ms: u64, cmd: SidecarCmd, due: &mut Due) {
        match cmd {
            SidecarCmd::Start | SidecarCmd::Restart => {
                self.silence(due);
                self.process = Process::Loading;
                let slower = if self.slow_load { SLOW_LOAD_MS } else { 0 };
                self.slow_load = false;
                if !self.stuck_loads
                    && let Some(ready) = ready(self.which)
                {
                    let at = now_ms.saturating_add(self.load_ms).saturating_add(slower);
                    due.schedule(at, ready);
                }
            }
            SidecarCmd::HangDumpThenKill => {
                if matches!(self.process, Process::Off | Process::Dead) {
                    return;
                }
                self.end(due);
                let exited = Input::Sidecar(self.which, SidecarEvent::Exited { code: None });
                due.schedule(now_ms.saturating_add(self.exit_ms.unwrap_or(EXIT_MS)), exited);
            }
        }
    }

    /// The world delivered `event` from it: a `Ready` makes a loading process ready, and while it
    /// is, each heartbeat brings the next a second later.
    pub fn delivered(&mut self, now_ms: u64, event: &SidecarEvent, due: &mut Due) {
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
            let beat = Input::Sidecar(self.which, SidecarEvent::Heartbeat);
            due.schedule(now_ms.saturating_add(HEARTBEAT_MS), beat);
        }
    }

    /// The process hangs: nothing comes from it until it is killed.
    pub fn hang(&mut self, due: &mut Due) {
        if matches!(self.process, Process::Loading | Process::Up) {
            self.silence(due);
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
        due.schedule(now_ms, Input::Sidecar(self.which, exited));
    }

    /// The core that started the process is gone, and the process with it: nothing it had
    /// not sent comes now, and the next core starts it afresh. A test's stuck loads and slow
    /// exits stay.
    pub fn core_gone(&mut self, due: &mut Due) {
        self.silence(due);
        self.process = Process::Off;
    }

    /// The process is gone, with everything it had not sent.
    fn end(&mut self, due: &mut Due) {
        self.silence(due);
        self.process = Process::Dead;
    }

    /// Nothing that it had not sent comes any more.
    fn silence(&self, due: &mut Due) {
        due.drop_where(|input| sends(self.which, input));
    }
}

/// Whether `input` is something that only the process `which` sends, while it runs.
fn sends(which: SidecarId, input: &Input) -> bool {
    if let Input::Sidecar(from, SidecarEvent::Ready { .. } | SidecarEvent::Heartbeat) = input {
        return *from == which;
    }
    let voice = matches!(
        input,
        Input::Voice(
            VoiceEvent::ClauseReady { .. }
                | VoiceEvent::SpeakDone { .. }
                | VoiceEvent::Judge(_)
                | VoiceEvent::Judged { .. }
        )
    );
    voice && which == SidecarId::Speech
}

/// The `Ready` of `which`. Neither process serves MCP, so its client fills the manifest, with no
/// tools.
fn ready(which: SidecarId) -> Option<Input> {
    let (id, binary) = match which {
        SidecarId::Speech => ("pc.speech", "eileen-speech"),
        SidecarId::Desktop => ("pc.desktop", "eileen-desktop"),
        SidecarId::Apps => ("pc.apps", "eileen-apps"),
        SidecarId::Hud => ("pc.hud", "eileen-hud"),
    };
    let manifest = ConnectorManifest {
        id: ConnectorId::new(id).ok()?,
        version: "0.1.0".to_owned(),
        runs: RunsIn::Sidecar { binary: binary.to_owned() },
        platforms: vec![Platform::Windows, Platform::Linux],
        tools: Vec::new(),
        events: Vec::new(),
        checks: Vec::new(),
        senses_room: false,
        requires_opt_in: false,
    };
    Some(Input::Sidecar(which, SidecarEvent::Ready { manifest: Box::new(manifest) }))
}
