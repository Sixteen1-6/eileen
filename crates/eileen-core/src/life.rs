//! The lives of the processes beside the core (BUILD.md sections 6.3, 6.4 and 6.6; decisions D81
//! and D83): `eileen-speech`, and `eileen-hud` in a run that has one (`CoreConfig::hud`). The core
//! starts them on its first step and gives each its time to send `Ready`: 120 s for the speech
//! process and 30 s for the HUD's. From that `Ready` on it expects a `Heartbeat`, which each
//! process's client asks it for every second, and counts it hung after 5 s with none, or 10 s for
//! the HUD: nothing is heard without the one, while the other only shows, and one that was slow for
//! a moment should not blink. A process that hangs, by either measure, gets `HangDumpThenKill`; one
//! that exits needs no dump, and the speech process's exit code says when a model or ONNX Runtime
//! was missing, which `SidecarRestarted` then gives as its reason. Either way `Restart` follows one
//! backoff step, 1 s doubling to 60 s and never more (the audio ring of section 6.6 holds 180 s,
//! which covers the 120 s load and the longest step), and the steps start again from 1 s once the
//! process has stayed up for a minute after its `Ready`, so a load that hangs and is killed at 120
//! s never resets them.
//!
//! The core looks at a process when half of its time is over and has it killed at a second look, at
//! the end and half of the time later at least. One look would not do: the core may not have run
//! before it either, because the computer slept on a clock that counts that, or because something
//! held the core up. The heartbeats of that time then still wait to be read, and by the second look
//! they have been.
//!
//! An `Exited` carries no generation, so the core never sends `Restart` while the process it had
//! killed may still report its exit: after `HangDumpThenKill` the restart waits for that
//! `Exited` as well as the backoff step, and for no more than `EXIT_WAIT_NS` from the kill. An
//! `Exited` while the process is down and its exit was not awaited changes nothing.
//!
//! While speech is down nothing is heard or synthesized: replies go to the HUD, as does the part
//! of an utterance the speech process had not synthesized, and a turn left open is dropped: it
//! is marked handled, so its own late `EndOfTurn` is never routed, since its audio is replayed
//! under a new turn once the process is back. While the HUD is down nothing waits for it: she
//! listens, speaks and works, and the next one gets the newest state from its client.
//!
//! Not here: the core orders no reload that stops recognition yet, so the suspension of the 5 s
//! count from such a reload to its first `Heartbeat` arrives with the machine profile's core
//! part, which orders the first one (section 6.3 as #146 amends it).

use eileen_contracts::bus::BusEvent;
use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
use eileen_contracts::core_io::Effect;
use eileen_contracts::hud::MicState;
use eileen_contracts::ids::{MonoTime, TraceCtx};
use eileen_contracts::speech::{EXIT_LIBRARY_MISSING, EXIT_MODELS_MISSING};

use crate::{Core, Cx, TimerKind};

/// How long a `Start` or `Restart` of the speech process may go without `Ready`, ns: 120 s, six
/// times section 2.8's slowest model load.
const SPEECH_READY_NS: u64 = 120_000_000_000;

/// How long the speech process may go without a `Heartbeat` once it is ready, ns: five of the audio
/// component's one-second pings.
const SPEECH_HEARTBEAT_NS: u64 = 5_000_000_000;

/// How long a `Start` or `Restart` of the HUD's process may go without `Ready`, ns.
const HUD_READY_NS: u64 = 30_000_000_000;

/// How long the HUD's process may go without a `Heartbeat` once it is ready, ns.
const HUD_HEARTBEAT_NS: u64 = 10_000_000_000;

/// The first backoff step before a `Restart`, ns.
pub(crate) const BACKOFF_FIRST_NS: u64 = 1_000_000_000;

/// The longest backoff step, ns.
pub(crate) const BACKOFF_MAX_NS: u64 = 60_000_000_000;

/// How long the process must stay up after its `Ready` for the backoff to start again from its
/// first step, ns.
pub(crate) const STABLE_NS: u64 = 60_000_000_000;

/// How long after `HangDumpThenKill` the core waits for the killed process's `Exited` before it
/// restarts anyway, ns (rule 7): the guard writes a hang dump of a process holding its models
/// before the kill, which can take longer than the first backoff step.
pub(crate) const EXIT_WAIT_NS: u64 = 10_000_000_000;

/// Why the process went down, as `SidecarRestarted` says it.
const HUNG: &str = "missed heartbeat";
const SPEECH_NOT_READY: &str = "not ready within 120 s";
const HUD_NOT_READY: &str = "not ready within 30 s";
const EXITED: &str = "exited";
const NO_MODELS: &str = "speech models missing";
const NO_LIBRARY: &str = "ONNX Runtime missing";

/// Why a process that ended by itself with `code` did, as far as its code says: the two causes the
/// person can put right have codes of their own, which the speech process gives.
fn why_exited(which: SidecarId, code: Option<i32>) -> &'static str {
    match code.and_then(|code| u8::try_from(code).ok()).filter(|_| which == SidecarId::Speech) {
        Some(EXIT_MODELS_MISSING) => NO_MODELS,
        Some(EXIT_LIBRARY_MISSING) => NO_LIBRARY,
        _ => EXITED,
    }
}

/// Where a process stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Life {
    /// The core has not taken its first step.
    #[default]
    Off,
    /// A `Start`, or a `Restart` when `restarted`, went out at `since`; no `Ready` yet.
    Loading { since: MonoTime, restarted: bool },
    /// Ready since `since`; the last `Heartbeat` (or the `Ready`) came at `beat`.
    Up { since: MonoTime, beat: MonoTime },
    /// Down for `why` since `since`; the process's timer brings the `Restart`. `exit` says what the
    /// restart still waits for after a kill.
    Down { why: &'static str, since: MonoTime, exit: Exit },
}

/// After `HangDumpThenKill`, the killed process's `Exited` and the backoff step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exit {
    /// Nothing: the process exited of itself, or the kill's `Exited` came.
    Seen,
    /// The kill's `Exited` has not come, and the backoff step has not passed.
    Awaited,
    /// The backoff step passed: the `Restart` goes out with the `Exited`.
    AwaitedPastStep,
}

/// A process beside the core, as the core sees it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ProcessLife {
    life: Life,
    /// The core has looked at it after half of its time, and has heard nothing from it since.
    doubted: bool,
    /// Times it went down since it last stayed up for a minute, for the backoff.
    failures: u32,
}

impl ProcessLife {
    /// Whether the core has started the process.
    pub(crate) const fn started(&self) -> bool {
        !matches!(self.life, Life::Off)
    }

    /// Whether the process is ready.
    pub(crate) const fn up(&self) -> bool {
        matches!(self.life, Life::Up { .. })
    }
}

/// What the core allows a process.
struct Allowed {
    /// From its `Start` or `Restart` to its `Ready`, ns.
    ready_ns: u64,
    /// What `SidecarRestarted` says when it took longer.
    not_ready: &'static str,
    /// From one `Heartbeat` to the next, ns.
    heartbeat_ns: u64,
}

const fn allowed(which: SidecarId) -> Allowed {
    match which {
        SidecarId::Hud => Allowed {
            ready_ns: HUD_READY_NS,
            not_ready: HUD_NOT_READY,
            heartbeat_ns: HUD_HEARTBEAT_NS,
        },
        // The core runs neither of the other two yet.
        SidecarId::Speech | SidecarId::Desktop | SidecarId::Apps => Allowed {
            ready_ns: SPEECH_READY_NS,
            not_ready: SPEECH_NOT_READY,
            heartbeat_ns: SPEECH_HEARTBEAT_NS,
        },
    }
}

/// The backoff step before the restart that follows the `failures`-th failure in a row:
/// 1 s, doubling, to 60 s and never more.
pub(crate) const fn backoff_ns(failures: u32) -> u64 {
    // 2^6 s is past the cap already, so larger shifts are never needed.
    let doublings = if failures > 7 { 6 } else { failures.saturating_sub(1) };
    let step = BACKOFF_FIRST_NS.saturating_mul(1_u64 << doublings);
    if step > BACKOFF_MAX_NS { BACKOFF_MAX_NS } else { step }
}

/// `ns` after `at`.
const fn after(at: MonoTime, ns: u64) -> MonoTime {
    MonoTime(at.0.saturating_add(ns))
}

impl Core {
    /// The core's first step: the processes of this run start.
    pub(crate) fn boot(&mut self, cx: &mut Cx<'_>) {
        self.load(cx, SidecarId::Speech, None);
        if self.config.hud {
            self.load(cx, SidecarId::Hud, None);
        }
    }

    /// The life of `which`, when that is a process whose life the core decides.
    const fn process(&mut self, which: SidecarId) -> Option<&mut ProcessLife> {
        match which {
            SidecarId::Speech => Some(&mut self.life),
            SidecarId::Hud => Some(&mut self.hud_life),
            SidecarId::Desktop | SidecarId::Apps => None,
        }
    }

    /// The process stands there from now on, and the core looks at it again at `look`.
    fn stands(&mut self, cx: &mut Cx<'_>, which: SidecarId, life: Life, look: MonoTime) {
        if let Some(process) = self.process(which) {
            (process.life, process.doubted) = (life, false);
            self.timers.set(cx, TimerKind::Sidecar(which), look);
        }
    }

    /// `Start`, or `Restart` with `SidecarRestarted` on the bus after it went down for `why`. The
    /// process has its whole time to be ready.
    fn load(&mut self, cx: &mut Cx<'_>, which: SidecarId, why: Option<&'static str>) {
        let cmd = if why.is_some() { SidecarCmd::Restart } else { SidecarCmd::Start };
        cx.push(TraceCtx::default(), Effect::Sidecar(which, cmd));
        if let Some(why) = why {
            let restarted = BusEvent::SidecarRestarted { which, reason: why.to_owned() };
            cx.emit(TraceCtx::default(), restarted);
        }
        let life = Life::Loading { since: cx.now, restarted: why.is_some() };
        self.stands(cx, which, life, after(cx.now, allowed(which).ready_ns / 2));
    }

    /// From a sidecar's client. A heartbeat only moves the time from which the core counts, and
    /// what it is not waiting for changes nothing: a second `Ready`, a heartbeat before the first,
    /// or the end of a process that is down already.
    pub(crate) fn sidecar(&mut self, cx: &mut Cx<'_>, which: SidecarId, event: &SidecarEvent) {
        let Some(process) = self.process(which) else { return };
        match (event, process.life) {
            (SidecarEvent::Ready { .. }, Life::Loading { .. }) => {
                let up = Life::Up { since: cx.now, beat: cx.now };
                self.stands(cx, which, up, after(cx.now, allowed(which).heartbeat_ns / 2));
            }
            (SidecarEvent::Heartbeat, Life::Up { since, .. }) => {
                (process.life, process.doubted) = (Life::Up { since, beat: cx.now }, false);
            }
            (SidecarEvent::Exited { code }, Life::Loading { .. } | Life::Up { .. }) => {
                self.down(cx, which, why_exited(which, *code), false);
            }
            // The end of the process the core killed: the restart may go out now.
            (SidecarEvent::Exited { .. }, Life::Down { why, since, exit: Exit::Awaited }) => {
                process.life = Life::Down { why, since, exit: Exit::Seen };
            }
            (SidecarEvent::Exited { .. }, Life::Down { why, exit: Exit::AwaitedPastStep, .. }) => {
                self.load(cx, which, Some(why));
            }
            (
                SidecarEvent::Ready { .. }
                | SidecarEvent::Heartbeat
                | SidecarEvent::Exited { .. }
                | SidecarEvent::Event(_),
                _,
            ) => {}
        }
    }

    /// The core looks at a process that has to be ready, or to send its next heartbeat, or whose
    /// restart is due.
    pub(crate) fn sidecar_timer(&mut self, cx: &mut Cx<'_>, which: SidecarId) {
        let Some(&mut ProcessLife { life, .. }) = self.process(which) else { return };
        let allowed = allowed(which);
        match life {
            Life::Off => {}
            Life::Loading { since, .. } => {
                if self.silent_for(cx, which, since, allowed.ready_ns) {
                    self.down(cx, which, allowed.not_ready, true);
                }
            }
            Life::Up { beat, .. } => {
                if self.silent_for(cx, which, beat, allowed.heartbeat_ns) {
                    self.down(cx, which, HUNG, true);
                }
            }
            Life::Down { why, since, exit } => {
                let by = after(since, EXIT_WAIT_NS);
                if exit == Exit::Seen || cx.now >= by {
                    self.load(cx, which, Some(why));
                } else {
                    // The step passed before the killed process's exit was reported.
                    let exit = Exit::AwaitedPastStep;
                    self.stands(cx, which, Life::Down { why, since, exit }, by);
                }
            }
        }
    }

    /// Whether a process from which nothing came since `since` has had `ns` for it, by two looks. If
    /// not, the core looks again. That is set from the latest heartbeat, so a heartbeat sets no
    /// timer of its own.
    fn silent_for(&mut self, cx: &mut Cx<'_>, which: SidecarId, since: MonoTime, ns: u64) -> bool {
        let Some(process) = self.process(which) else { return false };
        let half = after(since, ns / 2);
        let look = if cx.now < half {
            half
        } else if process.doubted {
            return true;
        } else {
            process.doubted = true;
            after(cx.now, ns / 2)
        };
        self.timers.set(cx, TimerKind::Sidecar(which), look);
        false
    }

    /// The process hung (`hung`: it is hang-dumped and killed) or exited. `Restart` waits one
    /// backoff step, and after a kill the killed process's `Exited` too.
    fn down(&mut self, cx: &mut Cx<'_>, which: SidecarId, why: &'static str, hung: bool) {
        let Some(process) = self.process(which) else { return };
        if let Life::Up { since, beat } = process.life {
            // A hung process was last known alive at its last heartbeat, an exited one now.
            let alive_until = if hung { beat } else { cx.now };
            if alive_until.0.saturating_sub(since.0) >= STABLE_NS {
                process.failures = 0;
            }
        }
        process.failures = process.failures.saturating_add(1);
        let step = backoff_ns(process.failures);
        if hung {
            let kill = Effect::Sidecar(which, SidecarCmd::HangDumpThenKill);
            cx.push(TraceCtx::default(), kill);
        }
        let exit = if hung { Exit::Awaited } else { Exit::Seen };
        self.stands(cx, which, Life::Down { why, since: cx.now, exit }, after(cx.now, step));
        if which == SidecarId::Speech {
            self.speech_lost(cx);
        }
    }

    /// With the speech process the open turn is dropped, and what Eileen had not synthesized goes
    /// to the HUD.
    fn speech_lost(&mut self, cx: &mut Cx<'_>) {
        self.retire_hearing();
        self.judge_lost(cx);
        if let Some(speak) = self.turns.speaking() {
            // The utterance can take no more clauses, so the rest of a reply goes to the HUD.
            self.brain_reply_on_hud(speak);
        }
        let mut out = Vec::new();
        self.turns.speech_lost(&mut out);
        self.apply(cx, out);
    }

    /// Speech also needs the speech process to be ready.
    pub(crate) const fn can_speak(&self) -> bool {
        self.turns.audio_allowed() && self.life.up()
    }

    /// Whether a speaker works too, as far as the core knows. News of a job waits for that and is
    /// on the HUD meanwhile, but a reply is tried aloud all the same: a device can be back
    /// unreported, and the first sound it takes is what tells the core.
    pub(crate) const fn can_be_heard(&self) -> bool {
        self.can_speak() && !self.no_speaker
    }

    /// The microphone as the HUD shows it.
    pub(crate) const fn mic_state(&self) -> MicState {
        if self.turns.muted() {
            return MicState::Muted;
        }
        match self.life.life {
            Life::Up { .. } => MicState::Listening,
            Life::Off | Life::Loading { restarted: false, .. } => MicState::LoadingSpeech,
            Life::Loading { restarted: true, .. } | Life::Down { .. } => MicState::SpeechRestarting,
        }
    }
}

#[cfg(test)]
mod tests;
