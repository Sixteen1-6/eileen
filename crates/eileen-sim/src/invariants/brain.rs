//! Invariant 8 for the primary brain (BUILD.md section 2.3, "Lifecycle": the core recycles the
//! brain after a crash), over the brain commands the core sends and the brain events the world
//! delivers to it. A primary is down from the delivery of its `Exited` until the core's next
//! `Start` for it, which must come within [`BACKOFF_MAX_MS`]; a turn sent to the primary while
//! it is down must come after such a start, since no process takes it otherwise; and the core
//! never starts a primary while one still runs. The world starts a fresh primary with every
//! core, and the watch starts over with it. The backoff steps themselves are the core's unit
//! tests' (`tests::brain_life`): a turn may start the primary at once, so the wait has no lower
//! bound here.

use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainSlot};

use super::{BACKOFF_MAX_MS, Violation};

const N: u8 = 8;

/// The primary brain's life as invariant 8 follows it.
#[derive(Debug, Default)]
pub(crate) struct BrainWatch {
    /// When its `Exited` was delivered, while it is down.
    down: Option<u64>,
    /// The first break, kept until the step's check.
    broken: Option<Violation>,
}

impl BrainWatch {
    /// Its name in [`super::CHECKED`].
    pub(crate) const NAME: &'static str = "the_primary_brain_restarts";

    /// A brain event the world delivers at `at_ms`.
    pub(crate) const fn event(&mut self, at_ms: u64, event: &BrainEvent) {
        if let BrainEvent::Exited { which: BrainSlot::Primary, .. } = event
            && self.down.is_none()
        {
            self.down = Some(at_ms);
        }
    }

    /// A brain command the core sent at `at_ms`, with the instance the world's primary slot
    /// ran just before it.
    pub(crate) fn command(&mut self, at_ms: u64, cmd: &BrainCmd, running: Option<u32>) {
        match cmd {
            BrainCmd::Start { slot: BrainSlot::Primary } => {
                if let Some(instance) = running {
                    self.break_with(format!(
                        "the core started a primary at {at_ms} ms while instance {instance} ran"
                    ));
                }
                self.down = None;
            }
            BrainCmd::Turn { slot: BrainSlot::Primary, turn, .. } => {
                if let Some(since) = self.down {
                    self.break_with(format!(
                        "turn {turn} went to the primary at {at_ms} ms, down since {since} ms \
                         and not started again"
                    ));
                }
            }
            BrainCmd::Turn { .. }
            | BrainCmd::Start { .. }
            | BrainCmd::Interrupt { .. }
            | BrainCmd::Recycle { .. }
            | BrainCmd::Promote { .. }
            | BrainCmd::Stop { .. } => {}
        }
    }

    /// The core restarted, and the world with it started a fresh primary.
    pub(crate) const fn core_restarted(&mut self) {
        self.down = None;
    }

    /// The first break so far, or a primary down past [`BACKOFF_MAX_MS`] at `now_ms`.
    pub(crate) fn check(&self, now_ms: u64) -> Result<(), Violation> {
        if let Some(broken) = &self.broken {
            return Err(broken.clone());
        }
        match self.down {
            Some(since) if now_ms.saturating_sub(since) > BACKOFF_MAX_MS => Err(Violation::new(
                N,
                Self::NAME,
                format!(
                    "the primary brain went down at {since} ms and was not started by {now_ms} ms"
                ),
            )),
            Some(_) | None => Ok(()),
        }
    }

    fn break_with(&mut self, detail: String) {
        if self.broken.is_none() {
            self.broken = Some(Violation::new(N, Self::NAME, detail));
        }
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainExit, BrainSlot};
    use eileen_contracts::ids::TurnId;
    use eileen_contracts::jobs::TurnAuthority;

    use super::BrainWatch;
    use crate::invariants::BACKOFF_MAX_MS;

    fn exited() -> BrainEvent {
        BrainEvent::Exited {
            which: BrainSlot::Primary,
            instance: 1,
            code: Some(3),
            reason: BrainExit::Other,
        }
    }

    fn turn() -> BrainCmd {
        BrainCmd::Turn {
            slot: BrainSlot::Primary,
            turn: TurnId::from_parts(1, 1),
            message: String::new(),
            authority: TurnAuthority::Addressed,
        }
    }

    const START: BrainCmd = BrainCmd::Start { slot: BrainSlot::Primary };

    #[test]
    fn a_primary_started_again_in_time_keeps_it() {
        let mut watch = BrainWatch::default();
        watch.event(1_000, &exited());
        watch.command(2_000, &START, None);
        watch.command(2_000, &turn(), Some(2));
        assert!(watch.check(BACKOFF_MAX_MS * 2).is_ok());
        watch.event(3_000, &exited());
        assert!(watch.check(3_000 + BACKOFF_MAX_MS).is_ok(), "the whole last step is allowed");
    }

    #[test]
    fn a_primary_left_down_a_turn_to_a_down_primary_and_a_second_start_break_it() {
        let mut watch = BrainWatch::default();
        watch.event(1_000, &exited());
        let late = watch.check(1_001 + BACKOFF_MAX_MS).map_err(|v| v.number);
        assert_eq!(late, Err(8), "left down");
        let mut watch = BrainWatch::default();
        watch.event(1_000, &exited());
        watch.command(1_500, &turn(), None);
        assert!(watch.check(1_500).is_err(), "a turn nobody can take");
        let mut watch = BrainWatch::default();
        watch.command(0, &START, Some(1));
        assert!(watch.check(0).is_err(), "two primaries at once");
        let mut watch = BrainWatch::default();
        watch.event(1_000, &exited());
        watch.core_restarted();
        assert!(watch.check(1_001 + BACKOFF_MAX_MS).is_ok(), "a new core has a fresh primary");
    }
}
