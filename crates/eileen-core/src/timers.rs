//! The core's timers: at most one of each kind, each with a number that a later one never has.

use std::collections::BTreeMap;

use eileen_contracts::connectors::SidecarId;
use eileen_contracts::core_io::{Effect, TimerId};
use eileen_contracts::ids::{MonoTime, TraceCtx};

use crate::Cx;

/// The kinds of timer the core sets; each has at most one live timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TimerKind {
    /// The barge-in decision.
    BargeIn,
    /// The final playback position after an interruption.
    Stop,
    /// The conversation window closing.
    Window,
    /// An announcement's second of quiet.
    Announce,
    /// The earliest deadline of a hook waiting for its session's first init.
    WorkerHooks,
    /// A process beside the core: its load deadline, its heartbeat check, or its restart.
    Sidecar(SidecarId),
    /// The primary brain's restart after it exited.
    Brain,
    /// The greyed words leaving the HUD.
    Greyed,
    /// The reply's screen lines held back by the panel's limit of ten changes a second.
    Panel,
    /// A question's calls to the model have failed for long enough.
    Patience,
    /// Nobody answered whether paid credits may go on.
    Question,
    /// The seconds left to answer that by voice.
    Answer,
    /// A limit resets for which a job waits.
    Reset,
    /// The judge of unnamed speech is late, or has rested.
    Judge,
}

/// The core's timers.
#[derive(Debug, Default)]
pub(crate) struct Timers {
    next: u64,
    pub(crate) live: BTreeMap<TimerKind, (TimerId, MonoTime)>,
}

impl Timers {
    /// Those of a core that goes on from a snapshot, whose last timer had the number `last`.
    pub(crate) const fn after(last: u64) -> Self {
        Self { next: last, live: BTreeMap::new() }
    }

    /// The number of the last timer set, for the snapshot.
    pub(crate) const fn last(&self) -> u64 {
        self.next
    }

    /// Sets the timer of `kind` for `at`, replacing a live one; nothing when it is set already.
    pub(crate) fn set(&mut self, cx: &mut Cx<'_>, kind: TimerKind, at: MonoTime) {
        if self.live.get(&kind).is_some_and(|(_, when)| *when == at) {
            return;
        }
        self.cancel(cx, kind);
        self.next = self.next.saturating_add(1);
        let id = TimerId(self.next);
        self.live.insert(kind, (id, at));
        cx.push(TraceCtx::default(), Effect::SetTimer { id, at });
    }

    /// Cancels the live timer of this kind, if any. A late firing then does nothing.
    pub(crate) fn cancel(&mut self, cx: &mut Cx<'_>, kind: TimerKind) {
        if let Some((id, _)) = self.live.remove(&kind) {
            cx.push(TraceCtx::default(), Effect::CancelTimer(id));
        }
    }

    /// The kind of the timer `id`, which has fired.
    pub(crate) fn fired(&mut self, id: TimerId) -> Option<TimerKind> {
        let kind = self.live.iter().find(|(_, (live, _))| *live == id).map(|(kind, _)| *kind)?;
        self.live.remove(&kind);
        Some(kind)
    }
}
