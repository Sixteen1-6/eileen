//! A job's worker session (BUILD.md sections 2.5 and 3.3.9): its events, which bind the job once
//! the session is ready and end it with its last turn, and its gating hooks, held until the
//! session's first checked init (section 3.3.8). What the session gets, which of its calls pass
//! and what it is told of the rest is [`crate::worker_policy`]'s.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{Effect, Record};
use eileen_contracts::harness::{
    FailedCall, HookRequest, JobBinding, WorkerCmd, WorkerEvent, WorkerRefusal,
};
use eileen_contracts::ids::{JobId, MonoTime, TraceCtx, WorkerSessionId};
use eileen_contracts::jobs::Route;

use crate::job::{End, Live, Stage, TASK_CHARS, cut};
use crate::lifecycle::Step;
use crate::unserved::{Cause, Trouble};
use crate::worker_policy::{passes, permission_answer, refusal, tool_answer};
use crate::{Core, Cx, TimerKind, job_ctx};

/// Only the file check's result has to wait for init. Never queue tool input or paths.
pub(crate) struct HeldHook {
    job: JobId,
    session: WorkerSessionId,
    request: u64,
    local_file: bool,
    until: MonoTime,
}

/// Bound the whole core's queue even if a worker floods the guard before init.
pub(crate) const MAX_HELD_HOOKS: usize = 64;
const HOOK_WAIT_NS: u64 = 10_000_000_000;

fn answer_hook(cx: &mut Cx<'_>, ctx: TraceCtx, session: WorkerSessionId, request: u64, pass: bool) {
    cx.push(ctx, Effect::Hook(session, tool_answer(request, pass)));
}

/// What comes between what a worker is told to do and the words the user added.
pub(crate) const ADDED: &str = "\n\nThe user added: ";

/// `task` with the words the user added after it, within `TASK_CHARS`: the task is cut to make
/// room, never the words, which `STEER_CHARS` bounds.
fn with_words(task: &str, words: &str) -> String {
    let room = TASK_CHARS.saturating_sub(ADDED.chars().count());
    let room = room.saturating_sub(words.chars().count());
    format!("{}{ADDED}{words}", cut(task, room))
}

/// The end of a job that failed for `trouble` with the vendor of `route`.
const fn unserved(route: Route, trouble: Trouble) -> End {
    End::Unserved { cause: Cause { route, trouble } }
}

/// The end of a job on `route` whose session the harness killed for `reason`.
fn refused(reason: WorkerRefusal, route: Route) -> End {
    match reason {
        WorkerRefusal::CliNotFound | WorkerRefusal::CliTooOld | WorkerRefusal::Account(_) => {
            unserved(route, Trouble::Refused(reason))
        }
        WorkerRefusal::EileenNotConnected
        | WorkerRefusal::MemoryPathReported
        | WorkerRefusal::TimedOut
        | WorkerRefusal::PermissionMode => End::Failed { why: refusal(reason, route) },
    }
}

/// The end of a job on `route` whose worker's turn failed, after `last`, its last call to the model
/// if that got no answer. Only one that was given up explains the end: one that would be tried
/// again may have got through since.
fn turn_failed(last: Option<FailedCall>, route: Route) -> End {
    match last {
        Some(FailedCall { problem, retry_in_ms: None, .. }) => {
            unserved(route, Trouble::Service(problem))
        }
        _ => End::Failed { why: "the worker reported an error".to_owned() },
    }
}

/// Whether the turn that ended is not the job's last one: a steer interrupted it, whose own turn is
/// still to come, or it was interrupted since the job waits. One that ended by itself is the last
/// unless the user added something since, and so is one whose call was given up.
fn goes_on_after(live: &Live, is_error: bool) -> bool {
    let given_up = live.failed_call.is_some_and(|call| call.retry_in_ms.is_none());
    let more = if is_error { !given_up } else { live.steer.is_some() };
    live.stage >= Stage::Bound && (live.owed > 1 || (live.held && (live.owed == 0 || more)))
}

impl Core {
    /// The session of the job can take it, and does unless the job waits.
    fn session_ready(&mut self, cx: &mut Cx<'_>, id: JobId) {
        let live = self.jobs.live.get_mut(&id).filter(|live| live.stage < Stage::Bound);
        let Some(live) = live else { return };
        live.stage = Stage::Ready;
        if !live.held {
            self.bind(cx, id);
        }
    }

    /// From a worker session. Only a live job's session counts.
    pub(crate) fn worker_event(
        &mut self,
        cx: &mut Cx<'_>,
        session: WorkerSessionId,
        event: WorkerEvent,
    ) {
        let Some((id, live)) = self.jobs.by_session(session) else { return };
        let route = self.jobs.registry.get(id).map_or(Route::CLAUDE, |job| job.route);
        let end = match event {
            WorkerEvent::Ready { .. } => return self.session_ready(cx, id),
            WorkerEvent::Init { .. } => {
                let Some(live) =
                    self.jobs.live.get_mut(&id).filter(|live| live.stage >= Stage::Bound)
                else {
                    return;
                };
                // The driver offers interrupts only from the first init on, the one that the core
                // hears of. So a steer told to the session before it sent its words alone and
                // interrupts now, and a job that waits is stopped now.
                if live.held || (live.stage == Stage::Bound && live.owed > 1) {
                    cx.push(job_ctx(id), Effect::Worker(session, WorkerCmd::Interrupt));
                }
                live.stage = Stage::Checked;
                return;
            }
            WorkerEvent::Refused { reason } => refused(reason, route),
            WorkerEvent::TurnDone { is_error, .. } if goes_on_after(&live, is_error) => {
                if let Some(live) = self.jobs.live.get_mut(&id) {
                    live.owed = live.owed.saturating_sub(1);
                    live.failed_call = None;
                    live.rests = live.held && live.owed == 0 && !is_error;
                    // The turn of a steer begins now.
                    if live.held && live.owed > 0 {
                        cx.push(job_ctx(id), Effect::Worker(session, WorkerCmd::Interrupt));
                    }
                }
                return;
            }
            WorkerEvent::TurnDone { is_error: false, summary, .. }
                if live.stage >= Stage::Bound =>
            {
                // It was done before the interrupt came, so there is nothing left to pay for.
                if live.held {
                    self.steps(cx, id, Step::Resume);
                }
                End::Completed { summary }
            }
            WorkerEvent::TurnDone { is_error: false, .. } => {
                End::Failed { why: "the worker ended before it was given the job".to_owned() }
            }
            WorkerEvent::TurnDone { is_error: true, .. } => turn_failed(live.failed_call, route),
            WorkerEvent::Exited { .. } => {
                End::Failed { why: "the worker stopped before it finished".to_owned() }
            }
            WorkerEvent::AuthFailed { .. } => unserved(route, Trouble::SignedOut),
            WorkerEvent::MemoryLimit { limit_mb } => {
                End::Failed { why: format!("it hit its memory limit of {limit_mb} MB") }
            }
            WorkerEvent::RateLimit(usage) => {
                let model = self.jobs.registry.get(id).map(|job| job.model.clone());
                self.plan_used(cx, usage, &model.unwrap_or_default());
                return;
            }
            WorkerEvent::Service { failed } => {
                if let Some(live) = self.jobs.live.get_mut(&id) {
                    live.failed_call = failed;
                }
                return;
            }
            // The model answered, and is asked again once the tool has. The CLI passes over an
            // interrupt that comes before the turn it is for has begun.
            WorkerEvent::ToolUse { .. } => {
                if live.held {
                    cx.push(job_ctx(id), Effect::Worker(session, WorkerCmd::Interrupt));
                }
                return;
            }
            WorkerEvent::Narration { .. }
            | WorkerEvent::Text { .. }
            | WorkerEvent::ToolResult { .. }
            | WorkerEvent::SkillInvoked { .. }
            | WorkerEvent::Bypass { .. }
            | WorkerEvent::Malformed { .. } => return,
        };
        self.end_job(cx, id, end);
    }

    /// The session is ready: it gets its job, with anything the user added meanwhile, and a
    /// fan-out's parent runs once its first child does.
    pub(crate) fn bind(&mut self, cx: &mut Cx<'_>, id: JobId) {
        let Some(live) = self.jobs.live.get(&id).cloned() else { return };
        let Ok(job) = self.jobs.registry.step(id, Step::Start, cx.at) else { return };
        let task = match &live.steer {
            Some(words) => with_words(&job.spec.task, words),
            None => job.spec.task.clone(),
        };
        let binding = JobBinding {
            job: id,
            kind: job.spec.kind,
            task,
            skill: None,
            inline_skill: None,
            facts: Vec::new(),
            trace: job_ctx(id),
        };
        let row = Record::JobUpsert(Box::new(job.clone()));
        let parent = job.spec.parent;
        let ctx = job_ctx(id);
        cx.push(ctx, Effect::Worker(live.session, WorkerCmd::Bind(binding)));
        cx.emit(ctx, BusEvent::JobStarted { job: id, warm: false });
        cx.push(ctx, Effect::Persist(row));
        if let Some(live) = self.jobs.live.get_mut(&id) {
            live.stage = Stage::Bound;
            live.owed = 1;
            live.steer = None;
        }
        if let Some(parent) = parent
            && let Ok(started) = self.jobs.registry.step(parent, Step::Start, cx.at)
        {
            let row = Record::JobUpsert(Box::new(started.clone()));
            cx.emit(job_ctx(parent), BusEvent::JobStarted { job: parent, warm: false });
            cx.push(job_ctx(parent), Effect::Persist(row));
        }
    }

    /// A worker's gating hook. Never an allow.
    pub(crate) fn hook(&mut self, cx: &mut Cx<'_>, session: WorkerSessionId, request: HookRequest) {
        let live = self.jobs.by_session(session);
        let ctx = live.as_ref().map_or_else(TraceCtx::default, |(id, _)| job_ctx(*id));
        match request {
            HookRequest::PreToolUse { request, tool_name, paths, .. } => {
                // None of Eileen's own tools answers a worker yet.
                let free: &[&str] = &[];
                let ours = live
                    .as_ref()
                    .is_some_and(|(_, live)| passes(live.kind, &tool_name, &paths, free));
                if let Some((job, live)) = live
                    && live.stage < Stage::Checked
                {
                    if self.held_hooks.len() >= MAX_HELD_HOOKS {
                        answer_hook(cx, ctx, session, request, false);
                        return;
                    }
                    let until = MonoTime(cx.now.0.saturating_add(HOOK_WAIT_NS));
                    self.held_hooks.push_back(HeldHook {
                        job,
                        session,
                        request,
                        local_file: ours,
                        until,
                    });
                    return;
                }
                answer_hook(cx, ctx, session, request, ours);
            }
            HookRequest::PermissionRequest { request, .. } => {
                cx.push(ctx, Effect::Hook(session, permission_answer(request)));
            }
            HookRequest::Notification { .. }
            | HookRequest::PermissionDenied { .. }
            | HookRequest::PostToolUseFailure { .. }
            | HookRequest::SubagentStart
            | HookRequest::SubagentStop
            | HookRequest::Stop { .. }
            | HookRequest::StopFailure { .. } => {}
        }
    }

    /// Run after each step so every way a job ends, including cancel and reroute, denies
    /// its outstanding calls. An init racing a late timer cannot extend a hook's deadline.
    pub(crate) fn answer_held_hooks(&mut self, cx: &mut Cx<'_>) {
        if self.held_hooks.is_empty() {
            return;
        }
        self.held_hooks.retain(|hook| {
            let live = self.jobs.live.get(&hook.job);
            let current = live.filter(|live| live.session == hook.session && cx.now < hook.until);
            if current.is_some_and(|live| live.stage < Stage::Checked) {
                return true;
            }
            let pass = current.is_some() && hook.local_file;
            answer_hook(cx, job_ctx(hook.job), hook.session, hook.request, pass);
            false
        });
        // Deadlines are in arrival order. Later calls cannot postpone the first one's timer.
        if let Some(first) = self.held_hooks.front() {
            self.timers.set(cx, TimerKind::WorkerHooks, first.until);
        } else {
            self.timers.cancel(cx, TimerKind::WorkerHooks);
        }
    }
}
