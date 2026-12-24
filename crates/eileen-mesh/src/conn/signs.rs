//! When to give a sign of life, and when the other computer has given too few. It reads no clock.

use std::collections::VecDeque;
use std::time::Duration;

use super::{End, HELD_AFTER, SIGN_EVERY, SILENT_AFTER};
use crate::link::Line;

/// The time of a line's signs, which the line itself only counts.
#[derive(Debug)]
pub(super) struct Signs {
    /// When each of this end's signs that is not confirmed was given, the oldest first.
    open: VecDeque<Duration>,
    confirmed: u64,
    /// How many records of the other end's had opened when it was last heard.
    opened: u64,
    heard_at: Duration,
    due: Duration,
}

impl Signs {
    /// For a line that is up since `now`.
    pub(super) fn new(line: &Line, now: Duration) -> Self {
        let (opened, confirmed) = (line.opened(), line.confirmed());
        // Not at once: the greeting goes first, and whoever has it need not read on yet.
        let due = now.saturating_add(SIGN_EVERY);
        Self { open: VecDeque::new(), confirmed, opened, heard_at: now, due }
    }

    /// When the other end was last heard.
    pub(super) const fn heard_at(&self) -> Duration {
        self.heard_at
    }

    /// Whether a sign is due.
    pub(super) fn due(&self, now: Duration) -> bool {
        now >= self.due
    }

    /// A sign was given.
    pub(super) fn given(&mut self, now: Duration) {
        self.open.push_back(now);
        self.due = now.saturating_add(SIGN_EVERY);
    }

    /// When the next sign is due or the connection is over, whichever is first.
    pub(super) fn next(&self) -> Duration {
        self.due.min(self.silent_at()).min(self.held_at())
    }

    /// Why the connection is over by `now`, if it is.
    pub(super) fn over(&self, now: Duration) -> Option<End> {
        if now >= self.silent_at() {
            Some(End::Silent)
        } else if now >= self.held_at() {
            Some(End::Held)
        } else {
            None
        }
    }

    /// Counts what `line` took in by `now`. Only once [`Signs::over`] was asked: what comes too
    /// late must not speak for itself.
    pub(super) fn count(&mut self, line: &Line, now: Duration) {
        if line.opened() > self.opened {
            (self.opened, self.heard_at) = (line.opened(), now);
        }
        while self.confirmed < line.confirmed() {
            self.open.pop_front();
            self.confirmed = self.confirmed.saturating_add(1);
        }
    }

    const fn silent_at(&self) -> Duration {
        self.heard_at.saturating_add(SILENT_AFTER)
    }

    fn held_at(&self) -> Duration {
        self.open.front().map_or(Duration::MAX, |given| given.saturating_add(HELD_AFTER))
    }
}
