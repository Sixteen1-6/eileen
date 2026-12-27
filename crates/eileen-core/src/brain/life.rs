//! The primary brain process's life (BUILD.md section 2.3, "Lifecycle": the core recycles the
//! brain "after a crash"). The harness starts the primary as the run starts, unasked, so it
//! begins as starting. Its `Ready` makes it up; its `Exited`, while starting or up, makes it
//! down, and the core sends `BrainCmd::Start` for it after one backoff step: the speech
//! process's, 1 s doubling to 60 s, starting again from 1 s once a process stayed up for a
//! minute after its `Ready`. So a CLI that exits at once, missing or broken, is retried a few
//! times a minute, never in a tight loop.
//!
//! The exit says why (`BrainExit`). The bus gets the reason as a `UserError`, unless it is the
//! last one the bus had since the primary was ready, so a brain that never gets ready is reported
//! once and not at each retry, and a new cause is reported again. A question the exit ends gets the
//! reason every time, unless something was said or done for it by then (`Core::left_to_say`). An
//! exit the core ordered is no error; the primary is started again after it as after any other, so
//! nothing leaves Eileen without a brain.
//!
//! A turn sent while the primary is down starts it at once instead of waiting for the step,
//! since someone is waiting for the answer; the harness holds the turn until the process is
//! ready. The harness's own readiness deadline ends a start that never gets ready with an
//! `Exited`, so the core needs no deadline of its own.
//!
//! Not here: the hot spare the machine profile may keep, which a crash would promote instead of
//! starting cold, and the stall swap to the spare or the fallback, both of section 2.3. The core
//! starts no spare yet. A turn that the crash ended unanswered is not sent again, to the spare or
//! the fresh process: the user hears why, or what was done for it before. And the fresh process
//! starts with a plain `Start`, not section 2.3's `Recycle` with a summary of the conversation,
//! since the core keeps no summary yet: it knows nothing said before the crash.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::Effect;
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainExit, BrainSlot};
use eileen_contracts::ids::{MonoTime, TraceCtx};

use crate::life::{STABLE_NS, backoff_ns};
use crate::{Core, Cx, TimerKind, user_error};

/// The primary process as the core sees it.
#[derive(Debug, Default)]
pub(crate) struct Life {
    state: State,
    /// Times it went down since it last stayed up for a minute, for the backoff.
    failures: u32,
    /// The last reason the bus had since the primary was last ready.
    told: Option<BrainExit>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Sent a start, or started by the runtime, and not ready yet.
    #[default]
    Starting,
    /// Ready since `since`.
    Up { since: MonoTime },
    /// Exited; a restart waits for the backoff timer or the next turn.
    Down,
}

impl Life {
    /// Whether the primary process is down, so an `Exited` from it was already counted.
    pub(crate) fn down(&self) -> bool {
        self.state == State::Down
    }

    /// Whether the primary process is ready.
    const fn up(&self) -> bool {
        matches!(self.state, State::Up { .. })
    }
}

impl Core {
    /// `BrainReady` on the bus when `event` is the `Ready` of a primary that was not up. Called
    /// before the event is taken, since only the event names the model.
    pub(crate) fn tell_ready(&self, cx: &mut Cx<'_>, event: &BrainEvent) {
        if let BrainEvent::Ready { which: BrainSlot::Primary, model, .. } = event
            && !self.brain.life.up()
        {
            cx.emit(TraceCtx::default(), BusEvent::BrainReady { model: model.clone() });
        }
    }

    /// The primary is ready.
    pub(crate) fn primary_ready(&mut self, cx: &mut Cx<'_>) {
        self.brain.life.state = State::Up { since: cx.now };
        self.brain.life.told = None;
        self.timers.cancel(cx, TimerKind::Brain);
    }

    /// The primary exited for `reason`: a restart after one backoff step. The bus says so when the
    /// reason is a new one since it was last ready, not at each retry of one that never gets there.
    pub(crate) fn primary_exited(&mut self, cx: &mut Cx<'_>, reason: BrainExit) {
        let life = &mut self.brain.life;
        if let State::Up { since } = life.state
            && cx.now.0.saturating_sub(since.0) >= STABLE_NS
        {
            life.failures = 0;
        }
        life.failures = life.failures.saturating_add(1);
        life.state = State::Down;
        if life.told != Some(reason)
            && let Some(error) = user_error::brain_stopped(reason)
        {
            life.told = Some(reason);
            cx.emit(TraceCtx::default(), BusEvent::UserError(error));
        }
        let at = MonoTime(cx.now.0.saturating_add(backoff_ns(life.failures)));
        self.timers.set(cx, TimerKind::Brain, at);
    }

    /// The backoff step is over.
    pub(crate) fn brain_timer(&mut self, cx: &mut Cx<'_>) {
        if self.brain.life.down() {
            self.start_primary(cx);
        }
    }

    /// Before a turn goes to the primary: a primary that is down starts now.
    pub(crate) fn primary_for_turn(&mut self, cx: &mut Cx<'_>) {
        if self.brain.life.down() {
            self.timers.cancel(cx, TimerKind::Brain);
            self.start_primary(cx);
        }
    }

    fn start_primary(&mut self, cx: &mut Cx<'_>) {
        self.brain.life.state = State::Starting;
        let start = BrainCmd::Start { slot: BrainSlot::Primary };
        cx.push(TraceCtx::default(), Effect::Brain(start));
    }
}
