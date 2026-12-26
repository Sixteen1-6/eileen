//! Jobs whose calls to the model would cost extra (BUILD.md section 2.3, "When answers begin to cost
//! extra"). They wait for the same yes as the user's questions. Each further step of one that runs is
//! another call to pay for, so its turn is interrupted and its session kept, and it is told to go on.
//! One that has not begun gets no session, or no task when it has one.
//!
//! What a job waits for is worked out anew after every step, so the news of a limit, a yes and a
//! reset all come to the same. A lookup that nobody asked for does not wait: it ends.

use eileen_contracts::bus::{BusEvent, QueueReason};
use eileen_contracts::core_io::{Effect, Record};
use eileen_contracts::harness::{ServiceProblem, WorkerCmd};
use eileen_contracts::ids::{JobId, Untrusted, WallTime};
use eileen_contracts::jobs::{Job, Route};

use super::when;
use crate::job::{End, Live, Stage};
use crate::lifecycle::Step;
use crate::unserved::{Cause, Trouble};
use crate::worker::ADDED;
use crate::{Core, Cx, TimerKind, job_ctx};

/// What a job is told that goes on.
const GO_ON: &str = "You were stopped because the user's plan had reached its limit, not for \
                     anything you did. Go on with the task from where you stopped.";
/// What the bus has of a job that waits, and of one that goes on.
const WAITS: &str = "going on would cost usage credits";
const GOES_ON: &str = "Goes on";
const STARTS: &str = "Can start";

impl Core {
    /// Whether calls to `model` wait for the user's yes to paid credits.
    pub(crate) fn model_waits(&self, model: &str) -> bool {
        self.credits.holds(self.model_id(model)).is_some()
    }

    /// The user asked for work that the job `id` waits with, so she asks after it, also after a no.
    /// When a yes to her open question would do, she asks that one again, which names the job now.
    pub(crate) fn ask_again(&mut self, cx: &mut Cx<'_>, id: JobId) {
        let Some(job) = self.jobs.registry.get(id) else { return };
        let model = self.model_id(&job.model).to_owned();
        let open = self.credits.open.as_ref();
        if open.is_some_and(|open| self.credits.goes_on_with(&model, &open.model)) {
            self.renew_question(cx);
            self.announcements.ask(true);
        } else {
            self.credits.asked(&model, false);
        }
    }

    /// Whether the job waits, or an agent of a fan-out does.
    pub(crate) fn job_waits(&self, id: JobId) -> bool {
        self.held().any(|job| job.id == id || job.spec.parent == Some(id))
    }

    /// The jobs with a worker that wait.
    fn held(&self) -> impl Iterator<Item = &Job> {
        let held = self.jobs.live.iter().filter(|(_, live)| live.held);
        held.filter_map(|(id, _)| self.jobs.registry.get(*id))
    }

    /// The job that asks when only jobs wait for calls to `model`.
    pub(super) fn asking_job(&self, model: &str) -> Option<JobId> {
        if model == self.brain_model() {
            return None;
        }
        self.held().find(|job| self.model_id(&job.model) == model).map(|job| job.id)
    }

    /// The models that jobs wait for.
    pub(super) fn held_models(&self) -> impl Iterator<Item = &str> {
        self.held().map(|job| self.model_id(&job.model))
    }

    /// The names of the jobs that go on with a yes to calls to `model`, a fan-out's agents under the
    /// name of the whole.
    pub(super) fn jobs_that_wait(&self, model: &str) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for job in self.held() {
            let whole = job.spec.parent.and_then(|parent| self.jobs.registry.get(parent));
            let name = &whole.unwrap_or(job).name;
            if self.credits.goes_on_with(self.model_id(&job.model), model) && !names.contains(name)
            {
                names.push(name.clone());
            }
        }
        names
    }

    /// After every step: a job waits when its next call would cost extra, and else goes on.
    pub(crate) fn settle_jobs(&mut self, cx: &mut Cx<'_>) {
        let turned = |(id, live): (&JobId, &Live)| {
            let waits = self.model_waits(&self.jobs.registry.get(*id)?.model);
            (waits != live.held).then_some((*id, waits))
        };
        let turned: Vec<_> = self.jobs.live.iter().filter_map(turned).collect();
        for (id, waits) in turned {
            if waits {
                self.hold_job(cx, id);
            } else {
                self.let_go(cx, id);
            }
        }
        let resets = self.held_models().filter_map(|model| self.credits.holds(model));
        self.wake_at(cx, resets.map(|limit| limit.until).min());
    }

    /// A job goes on by itself at the reset it waits for, whether or not anything else happens then.
    fn wake_at(&mut self, cx: &mut Cx<'_>, reset: Option<WallTime>) {
        if self.credits.wakes == reset {
            return;
        }
        self.credits.wakes = reset;
        if let Some(reset) = reset {
            let at = when(cx, reset);
            self.timers.set(cx, TimerKind::Reset, at);
        } else {
            self.timers.cancel(cx, TimerKind::Reset);
        }
    }

    /// The timer of the reset fired. The step sets it again if a job still waits: the wall clock,
    /// which counts, may have been set back.
    pub(crate) const fn reset_timer(&mut self) {
        self.credits.wakes = None;
    }

    /// The job makes no further call to its model.
    pub(crate) fn hold_job(&mut self, cx: &mut Cx<'_>, id: JobId) {
        let Some(job) = self.jobs.registry.get(id) else { return };
        if job.spec.anticipated {
            let limit = self.credits.holds(self.model_id(&job.model));
            let problem = ServiceProblem::LimitReached {
                model_only: limit.is_some_and(|limit| limit.model.is_some()),
                resets_at: limit.and_then(|limit| limit.resets_at),
            };
            // Paid credits are those of the user's Claude plan.
            let cause = Cause { route: Route::CLAUDE, trouble: Trouble::Service(problem) };
            self.end_job(cx, id, End::Unserved { cause });
            return;
        }
        let Some(live) = self.jobs.live.get_mut(&id) else { return };
        live.held = true;
        let Live { session, stage, .. } = *live;
        let ctx = job_ctx(id);
        if stage < Stage::Bound {
            cx.emit(ctx, BusEvent::JobQueued { job: id, reason: QueueReason::Plan });
            return;
        }
        // The driver takes an interrupt from the first init on (`worker_event`).
        if stage == Stage::Checked {
            cx.push(ctx, Effect::Worker(session, WorkerCmd::Interrupt));
        }
        cx.emit(ctx, BusEvent::JobBlocked { job: id, reason: WAITS.to_owned() });
        self.steps(cx, id, Step::Block);
    }

    /// The job goes on, with what the user added while it waited.
    fn let_go(&mut self, cx: &mut Cx<'_>, id: JobId) {
        let Some(live) = self.jobs.live.get_mut(&id) else { return };
        live.held = false;
        let rests = std::mem::take(&mut live.rests);
        let ctx = job_ctx(id);
        let does = if live.stage < Stage::Bound { STARTS } else { GOES_ON };
        let progress = Untrusted::new(does.to_owned());
        cx.emit(ctx, BusEvent::JobProgressed { job: id, line: progress, pct: None });
        match live.stage {
            Stage::Unstarted => self.start_session(cx, id),
            // It gets its job once it is ready.
            Stage::Started => {}
            Stage::Ready => self.bind(cx, id),
            Stage::Bound | Stage::Checked => {
                // A turn that waits for its init was not interrupted.
                let text = match (live.stage, live.steer.take()) {
                    (Stage::Bound, words) => words,
                    (_, Some(words)) if rests => Some(words),
                    (_, Some(words)) => Some(format!("{GO_ON}{ADDED}{words}")),
                    (_, None) => Some(GO_ON.to_owned()),
                };
                if let Some(text) = text {
                    live.owed = live.owed.saturating_add(1);
                    cx.push(ctx, Effect::Worker(live.session, WorkerCmd::Prompt { text }));
                }
                self.steps(cx, id, Step::Resume);
            }
        }
    }

    /// Moves the job on, with its row.
    pub(crate) fn steps(&mut self, cx: &mut Cx<'_>, id: JobId, step: Step) {
        if let Ok(job) = self.jobs.registry.step(id, step, cx.at) {
            let row = Record::JobUpsert(Box::new(job.clone()));
            cx.push(job_ctx(id), Effect::Persist(row));
        }
    }
}
