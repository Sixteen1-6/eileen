//! Render discovery and progress for Resolve (BUILD.md section 2.5, "App tasks"): while the
//! bridge is up, ask `is_rendering` every 5 s, and at once when a turn mentions a render; while a
//! render runs, ask `render_status` every 2 s; turn the answers into `RenderStarted`,
//! `RenderProgress` and `RenderDone` for the core.
//!
//! The watch is sans-IO: the sidecar sends the bridge what [`RenderWatch::ask`] gives, passes the
//! outcome back with the time, and forwards the events. One question is on its way at a time, so
//! each needs an outcome, if only [`Failure::NotSent`]. A render started through `render_start`
//! is announced by that op's result, so the watch tracks it without a `RenderStarted`; one the
//! user started in Resolve's own window is announced once, when an answer shows it.
//!
//! Every render that is tracked ends. It ends as done only when Resolve shows that. An error
//! ends it at once. That it was stopped, or that its job is gone, has to show at two looks in a
//! row: between two jobs, or while a project opens, a moment can look the same. One that shows no
//! sign of life for 10 minutes ends too, and is announced again if Resolve is at it after all.
//! None outlives its Resolve, whose end only the sidecar sees ([`RenderWatch::resolve_closed`]).

use std::collections::VecDeque;

use eileen_contracts::connectors::AppEvent;
use eileen_contracts::ids::MonoTime;

use crate::resolve::bridge::methods::render::{Render, RenderState, Rendering, is_job};
use crate::resolve::bridge::{Code, Failure};

/// How often to ask whether a render runs, while none is tracked.
pub const IDLE_POLL_NS: u64 = 5_000_000_000;
/// How often to ask a running render's progress.
pub const RUNNING_POLL_NS: u64 = 2_000_000_000;
/// How long a render is tracked without a sign of life: Resolve shows that it is at it, or
/// another percent.
pub const QUIET_NS: u64 = 600_000_000_000;
/// The most that the time between two looks at a render counts as quiet. The clock can run on
/// while the computer sleeps, and that is no sign of an end.
const MAX_GAP_NS: u64 = 60_000_000_000;
/// The most renders tracked. Resolve renders one at a time; the others are those whose end was
/// not seen yet when the next one began.
pub const MAX_TRACKED: usize = 4;

/// What to ask the bridge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderQuery {
    /// `is_rendering`.
    IsRendering,
    /// `render_status` of a tracked job.
    Status {
        /// The job.
        render_job: String,
    },
}

/// An end that has to show at two looks in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doubt {
    /// It is not done, and Resolve is not at it.
    Stopped,
    /// Its job is not in the list, or no project is open.
    Gone,
}

/// A render that is tracked.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tracked {
    render_job: String,
    /// The percent announced last.
    pct: u8,
    /// When it was looked at last, and for how long no look has shown a sign of life.
    looked: MonoTime,
    quiet_ns: u64,
    /// The end that the last look showed.
    doubt: Option<Doubt>,
}

impl Tracked {
    fn new(now: MonoTime, render_job: &str) -> Self {
        Self { render_job: render_job.to_owned(), pct: 0, looked: now, quiet_ns: 0, doubt: None }
    }

    /// Takes in a look at it. Gives the event of its progress, and once it has ended, whether it
    /// was done.
    fn look(
        &mut self,
        now: MonoTime,
        outcome: Result<&Render, &Failure>,
        shows_times: bool,
    ) -> (Option<AppEvent>, Option<bool>) {
        let gap = now.0.saturating_sub(self.looked.0).min(MAX_GAP_NS);
        self.quiet_ns = self.quiet_ns.saturating_add(gap);
        self.looked = now;
        let (progress, over) = match outcome {
            Ok(render) => {
                let progress = self.progress(render);
                let state = render.state(shows_times);
                if progress.is_some() || state == RenderState::Running {
                    self.quiet_ns = 0;
                }
                let over = match state {
                    RenderState::Running | RenderState::Unclear => {
                        self.doubt = None;
                        None
                    }
                    RenderState::Complete => Some(true),
                    RenderState::Failed => Some(false),
                    RenderState::Idle => self.shows_again(Doubt::Stopped),
                };
                (progress, over)
            }
            // The user can clear the list, and it goes when its project is closed.
            Err(Failure::Refused { code: Code::NoJob | Code::NoProject, .. }) => {
                (None, self.shows_again(Doubt::Gone))
            }
            Err(_) => (None, None),
        };
        (progress, over.or_else(|| (self.quiet_ns >= QUIET_NS).then_some(false)))
    }

    /// The event of its progress, when Resolve shows another percent. One that is rendered again
    /// starts over.
    fn progress(&mut self, render: &Render) -> Option<AppEvent> {
        let pct = render.percent();
        (std::mem::replace(&mut self.pct, pct) != pct)
            .then(|| AppEvent::RenderProgress { render_job: self.render_job.clone(), pct })
    }

    /// The end, once the look before this one showed the same.
    fn shows_again(&mut self, end: Doubt) -> Option<bool> {
        (self.doubt.replace(end) == Some(end)).then_some(false)
    }

    /// FIXME(#8): this cannot tell a render that failed from one that was stopped, or from one
    /// whose end nobody saw and which may be done. The core will say of each that it failed.
    fn done(self, ok: bool) -> AppEvent {
        AppEvent::RenderDone { render_job: self.render_job, ok }
    }
}

/// The render watch of one Resolve bridge.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RenderWatch {
    bridge_up: bool,
    /// Whether this Resolve has shown the time of a render.
    shows_times: bool,
    /// The question on its way.
    asked: Option<RenderQuery>,
    next_due: MonoTime,
    /// The one to look at next comes first.
    tracked: VecDeque<Tracked>,
}

impl RenderWatch {
    /// A watch with the bridge down and nothing tracked.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bridge_up: false,
            shows_times: false,
            asked: None,
            next_due: MonoTime(0),
            tracked: VecDeque::new(),
        }
    }

    /// The bridge answered `hello`: ask at once. A render tracked before the bridge went down
    /// is asked about again, not announced again.
    pub const fn bridge_up(&mut self, now: MonoTime) {
        self.bridge_up = true;
        self.next_due = now;
    }

    /// The bridge stopped. Until it is back only a tracked render is asked about, which starts
    /// the bridge again; to look for others is no reason to.
    pub const fn bridge_down(&mut self) {
        self.bridge_up = false;
    }

    /// Resolve has closed, or another Resolve runs in its place: no render goes on, and an answer
    /// still to come says nothing any more.
    pub fn resolve_closed(&mut self) -> Vec<AppEvent> {
        std::mem::take(self).tracked.into_iter().map(|tracked| tracked.done(false)).collect()
    }

    /// A turn mentioned a render: ask at once, unless a render is already tracked.
    pub fn mentioned(&mut self, now: MonoTime) {
        if self.tracked.is_empty() {
            self.next_due = now;
        }
    }

    /// `render_start` returned `render_job`: track it without announcing it, since the op's
    /// result opens its job. What was tracked before stays, until its end is seen. Only when that
    /// would be too many does the one not looked at for longest end here.
    pub fn started_by_eileen(&mut self, now: MonoTime, render_job: &str) -> Option<AppEvent> {
        if !self.is_new(render_job) {
            return None;
        }
        let full = self.tracked.len() >= MAX_TRACKED;
        let oldest = if full { self.tracked.pop_front() } else { None };
        self.tracked.push_back(Tracked::new(now, render_job));
        self.wait(now);
        oldest.map(|tracked| tracked.done(false))
    }

    /// When to ask next. `None` while a question is on its way, and while there is none.
    #[must_use]
    pub fn due(&self) -> Option<MonoTime> {
        let any = self.bridge_up || !self.tracked.is_empty();
        (any && self.asked.is_none()).then_some(self.next_due)
    }

    /// What to ask the bridge now, if anything. No other question comes before the outcome of
    /// this one is in.
    pub fn ask(&mut self, now: MonoTime) -> Option<RenderQuery> {
        self.due().filter(|due| *due <= now)?;
        let query = self.tracked.front().map_or(RenderQuery::IsRendering, |tracked| {
            RenderQuery::Status { render_job: tracked.render_job.clone() }
        });
        self.asked = Some(query.clone());
        Some(query)
    }

    /// `is_rendering` ended, with what Resolve is at or with why nobody knows. A render that is
    /// not tracked yet is announced. An answer that was not asked for is ignored.
    pub fn on_is_rendering(
        &mut self,
        now: MonoTime,
        outcome: Result<&Rendering, &Failure>,
    ) -> Option<AppEvent> {
        if !self.take_asked(&RenderQuery::IsRendering) {
            return None;
        }
        self.shows_times |= outcome.is_ok_and(|at| at.render_job.is_some());
        let found = outcome.ok().and_then(|at| self.found(now, at));
        self.wait(now);
        found
    }

    /// `render_status` of `render_job` ended, with how far the render is or with why nobody
    /// knows. A new percent is announced, and the end once, with `ok` only for a render that
    /// Resolve shows as done. When Resolve is at another render by now, that one is announced too.
    /// An answer that was not asked for is ignored.
    pub fn on_status(
        &mut self,
        now: MonoTime,
        render_job: &str,
        outcome: Result<&Render, &Failure>,
    ) -> Vec<AppEvent> {
        if !self.take_asked(&RenderQuery::Status { render_job: render_job.to_owned() }) {
            return Vec::new();
        }
        self.shows_times |= outcome.is_ok_and(Render::shows_times);
        let mut events = Vec::new();
        let place = self.tracked.iter().position(|tracked| tracked.render_job == render_job);
        if let Some(mut tracked) = place.and_then(|place| self.tracked.remove(place)) {
            let (progress, end) = tracked.look(now, outcome, self.shows_times);
            events.extend(progress);
            match end {
                Some(ok) => events.push(tracked.done(ok)),
                None => self.tracked.push_back(tracked),
            }
        }
        events.extend(outcome.ok().and_then(|render| self.found(now, &render.at)));
        self.wait(now);
        events
    }

    /// Whether this was the question on its way, which has its answer now.
    fn take_asked(&mut self, query: &RenderQuery) -> bool {
        self.asked.take_if(|asked| asked == query).is_some()
    }

    /// Tracks the render that Resolve is at, if that is a new one.
    fn found(&mut self, now: MonoTime, at: &Rendering) -> Option<AppEvent> {
        let job = at.job().filter(|job| self.is_new(job))?;
        if self.tracked.len() >= MAX_TRACKED {
            return None;
        }
        self.tracked.push_back(Tracked::new(now, job));
        Some(AppEvent::RenderStarted { render_job: job.to_owned() })
    }

    /// Whether this is the id of a render that is not tracked.
    fn is_new(&self, job: &str) -> bool {
        is_job(job) && self.tracked.iter().all(|tracked| tracked.render_job != job)
    }

    /// Leaves the bridge alone until the next look.
    fn wait(&mut self, now: MonoTime) {
        let interval = if self.tracked.is_empty() { IDLE_POLL_NS } else { RUNNING_POLL_NS };
        self.next_due = MonoTime(now.0.saturating_add(interval));
    }
}

#[cfg(test)]
mod tests;
