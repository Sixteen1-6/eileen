//! Render discovery and progress for Resolve (BUILD.md section 2.5, "App tasks"): while the
//! bridge is up, ask `is_rendering` every 5 s, and at once when a turn mentions a render; while a
//! render runs, ask `render_status` every 2 s; turn the answers into `RenderStarted`,
//! `RenderProgress` and `RenderDone` for the core.
//!
//! The watch is sans-IO: the sidecar asks [`RenderWatch::due`] what to send the bridge, passes
//! the answers back with the time, and forwards the events. A render started through
//! `render_start` is announced by that op's result, so the watch tracks it without a
//! `RenderStarted`; one the user started in Resolve's own window is announced once, when the
//! poll finds it.

use eileen_contracts::connectors::AppEvent;
use eileen_contracts::ids::MonoTime;

/// How often to ask whether a render runs, while none is tracked.
pub const IDLE_POLL_NS: u64 = 5_000_000_000;
/// How often to ask a running render's progress.
pub const RUNNING_POLL_NS: u64 = 2_000_000_000;
/// The longest render job id kept; Resolve's are short.
const MAX_JOB_LEN: usize = 64;

/// What to ask the bridge next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderQuery {
    /// `is_rendering`.
    IsRendering,
    /// `render_status` of the tracked job.
    Status {
        /// The job.
        render_job: String,
    },
}

/// A render job's state, as `render_status` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderState {
    /// Still rendering.
    Running,
    /// Finished and written.
    Complete,
    /// Stopped by an error.
    Failed,
    /// Stopped by the user.
    Cancelled,
}

/// The tracked render.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tracked {
    render_job: String,
    pct: u8,
}

/// The render watch of one Resolve bridge.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RenderWatch {
    bridge_up: bool,
    next_due: MonoTime,
    tracked: Option<Tracked>,
}

impl RenderWatch {
    /// A watch with the bridge down and nothing tracked.
    #[must_use]
    pub const fn new() -> Self {
        Self { bridge_up: false, next_due: MonoTime(0), tracked: None }
    }

    /// The bridge answered `hello`: ask at once. A render tracked before the bridge went down
    /// is asked about again, not announced again.
    pub const fn bridge_up(&mut self, now: MonoTime) {
        self.bridge_up = true;
        self.next_due = now;
    }

    /// The bridge stopped: ask nothing until it is back.
    pub const fn bridge_down(&mut self) {
        self.bridge_up = false;
    }

    /// A turn mentioned a render: ask at once, unless a render is already tracked.
    pub const fn mentioned(&mut self, now: MonoTime) {
        if self.tracked.is_none() {
            self.next_due = now;
        }
    }

    /// `render_start` returned `render_job`: track it without announcing it, since the op's
    /// result opens its job. An id that is empty or too long is ignored.
    pub fn started_by_eileen(&mut self, now: MonoTime, render_job: &str) {
        if job_ok(render_job) {
            self.tracked = Some(Tracked { render_job: render_job.to_owned(), pct: 0 });
            self.next_due = after(now, RUNNING_POLL_NS);
        }
    }

    /// What to ask the bridge now, if anything.
    #[must_use]
    pub fn due(&self, now: MonoTime) -> Option<RenderQuery> {
        (self.bridge_up && now >= self.next_due).then(|| match &self.tracked {
            Some(tracked) => RenderQuery::Status { render_job: tracked.render_job.clone() },
            None => RenderQuery::IsRendering,
        })
    }

    /// `is_rendering` answered, with the running job if there is one. A render found while
    /// none is tracked is announced once.
    pub fn on_is_rendering(&mut self, now: MonoTime, running: Option<&str>) -> Option<AppEvent> {
        let found = running.filter(|job| job_ok(job) && self.tracked.is_none())?;
        self.tracked = Some(Tracked { render_job: found.to_owned(), pct: 0 });
        self.next_due = after(now, RUNNING_POLL_NS);
        Some(AppEvent::RenderStarted { render_job: found.to_owned() })
    }

    /// `is_rendering` answered that nothing runs, or the bridge failed to answer: ask again
    /// after the idle or running interval.
    pub const fn on_no_answer(&mut self, now: MonoTime) {
        let interval = if self.tracked.is_some() { RUNNING_POLL_NS } else { IDLE_POLL_NS };
        self.next_due = after(now, interval);
    }

    /// `render_status` answered for `render_job`. Progress is announced when the percent rises
    /// (never backwards, never past 100); the end is announced once, with `ok` only for a
    /// complete render, after a last `RenderProgress` of 100. An answer for another job is
    /// stale and ignored.
    pub fn on_status(
        &mut self,
        now: MonoTime,
        render_job: &str,
        pct: u8,
        state: RenderState,
    ) -> Vec<AppEvent> {
        let Some(tracked) = self.tracked.as_mut().filter(|t| t.render_job == render_job) else {
            return Vec::new();
        };
        let job = tracked.render_job.clone();
        let mut events = Vec::new();
        let pct = match state {
            RenderState::Complete => 100,
            RenderState::Running | RenderState::Failed | RenderState::Cancelled => pct.min(100),
        };
        if pct > tracked.pct && !matches!(state, RenderState::Failed | RenderState::Cancelled) {
            tracked.pct = pct;
            events.push(AppEvent::RenderProgress { render_job: job.clone(), pct });
        }
        if state == RenderState::Running {
            self.next_due = after(now, RUNNING_POLL_NS);
        } else {
            events
                .push(AppEvent::RenderDone { render_job: job, ok: state == RenderState::Complete });
            self.tracked = None;
            self.next_due = after(now, IDLE_POLL_NS);
        }
        events
    }
}

/// `now` plus an interval, saturating.
const fn after(now: MonoTime, interval_ns: u64) -> MonoTime {
    MonoTime(now.0.saturating_add(interval_ns))
}

/// A render job id worth tracking: 1 to 64 printable ASCII characters.
fn job_ok(job: &str) -> bool {
    !job.is_empty() && job.len() <= MAX_JOB_LEN && job.bytes().all(|b| b.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use eileen_contracts::connectors::AppEvent;
    use eileen_contracts::ids::MonoTime;

    use super::{IDLE_POLL_NS, RUNNING_POLL_NS, RenderQuery, RenderState, RenderWatch};

    const S: u64 = 1_000_000_000;

    fn at(seconds: u64) -> MonoTime {
        MonoTime(seconds * S)
    }

    fn progress(pct: u8) -> AppEvent {
        AppEvent::RenderProgress { render_job: "job-1".to_owned(), pct }
    }

    #[test]
    fn nothing_is_asked_while_the_bridge_is_down() {
        let mut watch = RenderWatch::new();
        assert_eq!(watch.due(at(100)), None);
        watch.bridge_up(at(10));
        assert_eq!(watch.due(at(10)), Some(RenderQuery::IsRendering), "at once");
        watch.bridge_down();
        assert_eq!(watch.due(at(11)), None);
    }

    #[test]
    fn idle_polls_every_five_seconds_and_at_once_on_a_mention() {
        let mut watch = RenderWatch::new();
        watch.bridge_up(at(0));
        watch.on_no_answer(at(0));
        assert_eq!(watch.due(at(4)), None);
        assert_eq!(watch.due(MonoTime(IDLE_POLL_NS)), Some(RenderQuery::IsRendering));
        watch.on_no_answer(at(5));
        watch.mentioned(at(6));
        assert_eq!(watch.due(at(6)), Some(RenderQuery::IsRendering), "a turn said render");
    }

    #[test]
    fn a_render_started_in_resolve_is_announced_once_and_followed_to_the_end() {
        let mut watch = RenderWatch::new();
        watch.bridge_up(at(0));
        assert_eq!(
            watch.on_is_rendering(at(0), Some("job-1")),
            Some(AppEvent::RenderStarted { render_job: "job-1".to_owned() })
        );
        assert_eq!(watch.on_is_rendering(at(1), Some("job-1")), None, "never twice");
        assert_eq!(watch.due(at(1)), None);
        let status = Some(RenderQuery::Status { render_job: "job-1".to_owned() });
        assert_eq!(watch.due(MonoTime(RUNNING_POLL_NS)), status);
        assert_eq!(watch.on_status(at(2), "job-1", 30, RenderState::Running), [progress(30)]);
        assert_eq!(watch.on_status(at(4), "job-1", 30, RenderState::Running), [], "no change");
        assert_eq!(
            watch.on_status(at(6), "job-1", 20, RenderState::Running),
            [],
            "never backwards"
        );
        assert_eq!(
            watch.on_status(at(8), "job-1", 97, RenderState::Complete),
            [progress(100), AppEvent::RenderDone { render_job: "job-1".to_owned(), ok: true }]
        );
        assert_eq!(watch.due(at(9)), None);
        assert_eq!(watch.due(at(13)), Some(RenderQuery::IsRendering), "back to idle polling");
    }

    #[test]
    fn a_render_started_by_eileen_is_tracked_without_an_announcement() {
        let mut watch = RenderWatch::new();
        watch.bridge_up(at(0));
        watch.started_by_eileen(at(0), "job-1");
        assert_eq!(
            watch.on_is_rendering(at(0), Some("job-1")),
            None,
            "the op's result announced it"
        );
        watch.mentioned(at(1));
        assert_eq!(watch.due(at(1)), None, "a mention does not hurry a tracked render");
        assert_eq!(watch.due(at(2)), Some(RenderQuery::Status { render_job: "job-1".to_owned() }));
        assert_eq!(
            watch.on_status(at(2), "job-1", 140, RenderState::Running),
            [progress(100)],
            "capped"
        );
    }

    #[test]
    fn failures_and_cancels_end_without_ok_or_progress() {
        for state in [RenderState::Failed, RenderState::Cancelled] {
            let mut watch = RenderWatch::new();
            watch.bridge_up(at(0));
            watch.started_by_eileen(at(0), "job-1");
            assert_eq!(
                watch.on_status(at(2), "job-1", 80, state),
                [AppEvent::RenderDone { render_job: "job-1".to_owned(), ok: false }]
            );
            assert_eq!(
                watch.on_status(at(4), "job-1", 90, RenderState::Running),
                [],
                "{state:?}: ended once"
            );
        }
    }

    #[test]
    fn stale_answers_and_bad_ids_are_ignored() {
        let mut watch = RenderWatch::new();
        watch.bridge_up(at(0));
        assert_eq!(watch.on_is_rendering(at(0), Some("")), None);
        assert_eq!(watch.on_is_rendering(at(0), Some(&"x".repeat(65))), None);
        assert_eq!(watch.on_is_rendering(at(0), Some("job 1")), None, "no spaces");
        watch.started_by_eileen(at(0), "job-1");
        assert_eq!(
            watch.on_status(at(2), "job-0", 50, RenderState::Complete),
            [],
            "another job's answer"
        );
        watch.bridge_down();
        watch.bridge_up(at(30));
        assert_eq!(
            watch.due(at(30)),
            Some(RenderQuery::Status { render_job: "job-1".to_owned() }),
            "still tracked"
        );
        assert_eq!(
            watch.due(MonoTime(u64::MAX)),
            Some(RenderQuery::Status { render_job: "job-1".to_owned() })
        );
        watch.on_no_answer(MonoTime(u64::MAX));
        assert_eq!(watch.due(MonoTime(u64::MAX - S)), None, "saturating, never wrapping");
    }
}
