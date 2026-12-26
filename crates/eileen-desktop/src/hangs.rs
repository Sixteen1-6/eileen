//! What happens after an app did not answer a UI Automation call (BUILD.md section 2.1 rule 2).
//!
//! Such a call waits for a thread of the app, and one that hangs may never come back. When its
//! deadline passes, the backend abandons the worker thread that waits in it and starts another,
//! so that the rest of the desktop stays in reach. Two questions are left:
//!
//! - **When to ask that app again.** The next call would hang as long and could take another
//!   worker with it, so it fails at once ([`NotAnswering`]) until a pause has passed. The pause
//!   doubles with each hang. An abandoned call that comes back with an answer ends it: the app is
//!   there again. An app that the system itself calls hung is not asked at all.
//! - **When Eileen's own process is at fault.** A restart takes 6 to 8 s, and no app answers sooner
//!   for it. So one app that hangs does not cause it, and one that is slow never does. It takes
//!   [`MAX_APPS`] apps whose calls never came back, or [`MAX_LOST`] such calls in all, since each
//!   keeps its worker for good. When that did not help, because a network drive is gone or the
//!   memory is full, the same would follow at once, and after five restarts in ten minutes the
//!   supervisor gives up on the process. So none comes within [`MIN_RUN`] of the start.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use eileen_contracts::ids::MonoTime;

/// How many apps can have calls that never came back before the process needs a restart.
pub const MAX_APPS: usize = 3;

/// How many calls in all may never come back before the process needs a restart.
pub const MAX_LOST: usize = 32;

/// How long the process runs at least before it needs a restart.
pub const MIN_RUN: Duration = Duration::from_mins(3);

/// How long an app is left alone after a first hang.
pub const PAUSE: Duration = Duration::from_secs(5);

/// The longest that an app is left alone.
pub const LONGEST_PAUSE: Duration = Duration::from_mins(5);

/// An app that was left alone for this long starts again with the first pause.
const MEMORY: Duration = Duration::from_mins(10);

/// Who answers for a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct App {
    /// Its process.
    pub process: u32,
    /// On Windows the thread that made the window, which answers for all windows it made:
    /// Explorer has one for each folder window, and one can hang alone. Elsewhere the process.
    pub thread: u32,
}

/// How a call to an app ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The app answered, if only with an error.
    Answered,
    /// UI Automation itself gave up on the app, and the worker is free again.
    GaveUp,
    /// The deadline passed, and the worker that still waits was abandoned.
    Abandoned {
        /// Its number. No other worker of this process has had it.
        worker: u64,
    },
}

/// The app did not answer a moment ago, so it was not asked again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the app is not answering, so nothing was done: try again in {} s, or ask the user to look at it", .wait.as_secs())]
pub struct NotAnswering {
    /// How long until it is asked again, in whole seconds.
    pub wait: Duration,
}

/// The apps that did not answer, and the calls that never came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hangs {
    /// When the process started.
    start: MonoTime,
    apps: BTreeMap<App, Pause>,
    /// By the abandoned worker that waits.
    lost: BTreeMap<u64, App>,
}

/// How long an app is left alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pause {
    from: MonoTime,
    length: Duration,
}

impl Hangs {
    /// No hangs yet, in a process that started at `start`.
    #[must_use]
    pub const fn new(start: MonoTime) -> Self {
        Self { start, apps: BTreeMap::new(), lost: BTreeMap::new() }
    }

    /// Whether an app may be asked now. `is_hung` is what the system says of the window. A call
    /// that waits too short a time to tell whether the app hangs needs no more than this.
    ///
    /// # Errors
    ///
    /// [`NotAnswering`] while the app is left alone.
    pub fn check(&self, app: App, is_hung: bool, now: MonoTime) -> Result<(), NotAnswering> {
        let left = self.apps.get(&app).map_or(Duration::ZERO, |pause| pause.left(now));
        let wait = if is_hung { left.max(PAUSE) } else { left };
        if wait.is_zero() {
            return Ok(());
        }
        let seconds = wait.as_nanos().div_ceil(Duration::from_secs(1).as_nanos());
        Err(NotAnswering { wait: Duration::from_secs(u64::try_from(seconds).unwrap_or(u64::MAX)) })
    }

    /// The same for a call whose end is noted with [`Hangs::ended`]. Call it when the call's turn
    /// has come, since the call before it may just have hung on the same app.
    ///
    /// # Errors
    ///
    /// [`NotAnswering`] while the app is left alone.
    pub fn admit(&mut self, app: App, is_hung: bool, now: MonoTime) -> Result<(), NotAnswering> {
        self.apps.retain(|_, pause| since(pause.from, now) < MEMORY);
        self.check(app, is_hung, now)?;
        // One call tries. The others wait for what comes of it.
        if let Some(pause) = self.apps.get_mut(&app) {
            pause.from = now;
        }
        Ok(())
    }

    /// Notes how a call to an app ended.
    pub fn ended(&mut self, app: App, ended: Ended, now: MonoTime) {
        match ended {
            Ended::Answered => {
                self.apps.remove(&app);
                return;
            }
            Ended::GaveUp => {}
            Ended::Abandoned { worker } => {
                self.lost.insert(worker, app);
            }
        }
        self.apps
            .entry(app)
            .and_modify(|pause| {
                let length = pause.length.saturating_mul(2).min(LONGEST_PAUSE);
                *pause = Pause { from: now, length };
            })
            .or_insert(Pause { from: now, length: PAUSE });
    }

    /// Notes that the call of an abandoned worker came back, and whether with an answer of the app.
    pub fn came_back(&mut self, worker: u64, is_answer: bool) {
        let app = self.lost.remove(&worker);
        if let Some(app) = app.filter(|_| is_answer) {
            self.apps.remove(&app);
        }
    }

    /// Whether this process needs a restart. The server then takes no more calls, finishes the
    /// input that it is sending, and stops its heartbeat.
    #[must_use]
    pub fn needs_restart(&self, now: MonoTime) -> bool {
        let apps: BTreeSet<u32> = self.lost.values().map(|app| app.process).collect();
        let is_ours = apps.len() >= MAX_APPS || self.lost.len() >= MAX_LOST;
        is_ours && since(self.start, now) >= MIN_RUN
    }
}

impl Pause {
    const fn left(&self, now: MonoTime) -> Duration {
        self.length.saturating_sub(since(self.from, now))
    }
}

/// How long ago `time` was.
const fn since(time: MonoTime, now: MonoTime) -> Duration {
    Duration::from_nanos(now.0.saturating_sub(time.0))
}

#[cfg(test)]
mod tests;
