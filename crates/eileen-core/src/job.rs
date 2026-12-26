//! Jobs (BUILD.md sections 2.2 step 7 and 2.5): the brain's `jobs_dispatch` accepts one job or
//! a fan-out of one to eight workers, the router (`router`) picks each job's route, model and
//! depth, a cold worker session starts for each worker (`WorkerCmd::Start`, then `Bind` once it
//! is ready, in `worker`), every job reaches one terminal state, and completions and failures
//! are announced. A deep answer goes to the HUD with a brief reply only when the conversation
//! allows it (section 2.3). States, names, slugs, ordinals and the focus job come from
//! [`crate::lifecycle`]; a kind v0.1 does not run is refused with a `UserError` before anything
//! else is decided. A job works where [`crate::work_folder`] says, a coding job there too until
//! the harness records an in-place snapshot and creates worktrees. Steering, rerouting and
//! cancelling by name are in `control`, the render a Resolve bridge reports in `app_task`.
//!
//! Only the brain's own shim may dispatch, only for the brain turn in flight, and the job takes
//! the authority the core sent that turn with, never the authority the request claims (section
//! 2.3): a call from an ambient turn, from a turn the user stopped, or naming a turn the core
//! never sent is refused.
//!
//! A fan-out is a parent job with no session and one child per worker, "agent one" to "agent
//! eight" in accept order. The parent runs once a child runs and ends once every child has
//! ended: completed when any child completed, with one announcement for the whole fan-out. A
//! child that fails for a cause outside it says nothing until then, since the others may be about
//! to fail for the same: the parent's announcement names a cause that all of these share.

use std::collections::{BTreeMap, VecDeque};

use eileen_contracts::bus::{BusEvent, CancelSource, SpeakCause};
use eileen_contracts::core_io::{Caller, Effect, Record, ShimRole, ToolCallRequest, ToolResult};
use eileen_contracts::harness::{FailedCall, WorkerCmd};
use eileen_contracts::ids::{
    CallId, JobId, Personal, TraceCtx, TurnId, Untrusted, WallTime, WorkerSessionId,
};
use eileen_contracts::jobs::{
    CallOrigin, Cost, FanoutMode, Job, JobKind, JobSpec, JobStatus, Taint, TurnAuthority,
};
use eileen_contracts::tools::brain::{DispatchedJob, JobsDispatch, JobsDispatchOutput};

use crate::announce::{self, Announcement, Outcome};
use crate::clauses::says_something;
use crate::control::spoken_list;
use crate::lifecycle::{self, Naming, Registry, Step};
use crate::router::{Ask, Routed};
use crate::speech::Owner;
use crate::tool_answer::{Did, Done, refusal, text_result, what_starts};
use crate::unserved::{Cause, by_cause};
use crate::work_folder::WorkFolder;
use crate::worker_policy::{Worker, session_spec};
use crate::{Core, Cx, job_ctx, user_error};

/// Why a `jobs_dispatch` or `jobs_control` call that did not come from the brain's own shim,
/// for a brain turn, was refused.
const NOT_THE_CONVERSATION: &str = "Only the conversation can start or change a job.";

/// Why a dispatch or a reroute was refused when the kept jobs have no room for it.
pub(crate) const FULL: &str = "Too many jobs are open; cancel one and ask again.";

/// Why a dispatch was refused when too many workers run.
const BUSY: &str = "Too many workers are running; I can start more when some finish.";

/// The most worker sessions live at once, a fan-out's included. Memory admission (section
/// 2.5) decides each start once it is built; this bound holds until then and after.
pub(crate) const MAX_LIVE: usize = 16;

/// The most workers in a fan-out (section 3.3.2).
const FANOUT_MAX: u8 = 8;

/// The longest task a worker is given, in characters (section 3.3.2), steers included.
pub(crate) const TASK_CHARS: usize = 8_000;

/// The most characters of what the user added that a worker is given with its task, the
/// newest kept: the task is cut to make room for them, never the other way round.
pub(crate) const STEER_CHARS: usize = TASK_CHARS / 2;

/// The most renders the core remembers tracking, so a render's late events never open a
/// second job for it.
pub(crate) const RENDERS_KEPT: usize = 16;

/// The jobs of this run and the ones with a live worker.
#[derive(Debug, Default)]
pub(crate) struct Jobs {
    pub(crate) registry: Registry,
    pub(crate) live: BTreeMap<JobId, Live>,
    /// The app's render jobs tracked by app tasks, oldest first, at most [`RENDERS_KEPT`].
    pub(crate) renders: VecDeque<(String, JobId)>,
    /// How the children of each unfinished fan-out have ended so far.
    fanouts: BTreeMap<JobId, Tally>,
    /// The latest requested deep answer allows at most one anticipated follow-up.
    follow_up_available: bool,
}

impl Jobs {
    /// The jobs a snapshot holds. None of them has a live worker in this run, and the core's
    /// first step interrupts the unfinished ones.
    pub(crate) fn resumed(all: Vec<Job>) -> Self {
        Self { registry: Registry::resumed(all), ..Self::default() }
    }

    /// Every job kept.
    pub(crate) fn all(&self) -> &[Job] {
        self.registry.jobs()
    }

    /// The job whose live worker is `session`.
    pub(crate) fn by_session(&self, session: WorkerSessionId) -> Option<(JobId, Live)> {
        let found = self.live.iter().find(|(_, live)| live.session == session);
        found.map(|(id, live)| (*id, live.clone()))
    }
}

/// A job's live worker session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Live {
    pub(crate) kind: JobKind,
    pub(crate) session: WorkerSessionId,
    /// The folder the job works in: one of its own, or that of the job it was rerouted from, so
    /// a reroute keeps the working folder (section 2.5).
    pub(crate) folder: WorkFolder,
    pub(crate) bound: bool,
    /// The first turn's init passed the harness checks, so the guard can answer hooks.
    pub(crate) initialized: bool,
    /// The worker turns still to end: the bound task's and one per steer since. The job ends
    /// with the last; the turn a steer interrupted ends first.
    pub(crate) owed: u8,
    /// What the user added before the session was ready, given with the task at the bind.
    pub(crate) steer: Option<String>,
    /// The last call to the model of the turn in progress, if it got no answer.
    pub(crate) failed_call: Option<FailedCall>,
    /// Everything the user has told this worker, at most [`STEER_CHARS`] with the newest
    /// kept, which a job that replaces it (a reroute) is given with the task.
    pub(crate) told: String,
}

/// How a fan-out's children have ended so far, kept beside the registry, so a finished child
/// dropped to make room still counts when the last one ends.
#[derive(Debug, Clone, Default, PartialEq)]
struct Tally {
    /// The children accepted, a rerouted agent's successor included.
    accepted: usize,
    completed: usize,
    cancelled: usize,
    /// The children that ended any other way.
    failed: usize,
    /// The source that cancelled the last child cancelled.
    last_cancel: Option<CancelSource>,
    /// Those of them that failed for a cause outside them, at most [`FANOUT_MAX`], and are not
    /// told of yet.
    unserved: Vec<(Job, Cause)>,
}

impl Tally {
    /// How many children have ended.
    const fn ended(&self) -> usize {
        self.completed.saturating_add(self.cancelled).saturating_add(self.failed)
    }
}

/// Only announcements can wait for a pause. A reply belongs to the current conversation.
/// During a call every outcome the user would hear about waits as a count for one summary.
enum Delivery {
    Announce(Outcome, Announcement),
    Reply(String),
    /// Nothing to say beyond the panel, which already shows it; a call still counts it.
    Count(Outcome),
    Silent,
}

/// How a job ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum End {
    /// Its worker, or its app, finished.
    Completed {
        summary: Untrusted<String>,
    },
    /// Every child of a fan-out ended, and `finished` of its `total` workers completed, or none
    /// did and not all of those that failed did so for one cause. The one that some share comes
    /// with how many they are.
    Gathered {
        finished: usize,
        total: usize,
        unserved: Option<(usize, Cause)>,
    },
    Failed {
        why: String,
    },
    /// It failed for a cause outside it, for which others fail too.
    Unserved {
        cause: Cause,
    },
    /// Eileen can no longer follow it: an app task whose app's bridge stopped.
    Lost {
        why: String,
    },
    Cancelled {
        by: CancelSource,
    },
}

/// Whether the brain may dispatch a job of `kind`: the core's own kinds (act, app task,
/// librarian, replay) and the reserved one are not dispatched.
const fn dispatchable(kind: JobKind) -> bool {
    matches!(
        kind,
        JobKind::Coding
            | JobKind::ComputerUse
            | JobKind::General
            | JobKind::Research
            | JobKind::DeepAnswer
            | JobKind::ContinueSession
    )
}

/// The line about `job`, or about it and others with their `names`, which failed for `cause`.
fn unserved(job: JobId, names: String, cause: Cause) -> Announcement {
    Announcement { cause: Some(cause), ..Announcement::new(job, names) }
}

/// The event of the fan-out `job`, of which `finished` of `total` agents finished, and its line,
/// with the cause for which some others failed and how many they are.
fn gathered(
    job: &Job,
    finished: usize,
    total: usize,
    unserved: Option<(usize, Cause)>,
) -> (BusEvent, Delivery) {
    let (event, outcome, text) = if finished == 0 {
        let error = "no agent finished".to_owned();
        let text = announce::failed(&job.name, &error);
        (BusEvent::JobFailed { job: job.id, error }, Outcome::Failed(None), text)
    } else {
        let summary = Untrusted::new(format!("{finished} of {total} agents finished."));
        let text = announce::gathered(&job.name, finished, total);
        let event = BusEvent::JobCompleted { job: job.id, summary, artifacts: Vec::new() };
        (event, Outcome::Completed, text)
    };
    let mut line = Announcement::new(job.id, text);
    if let Some((n, cause)) = unserved {
        line.text = format!("{} {}", line.text, announce::failed_agents(n, finished, total));
        line.cause = Some(cause);
    }
    (event, Delivery::Announce(outcome, line))
}

/// At most `max` characters of `text`.
pub(crate) fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// A job a worker is to run: what it asks for, its name, the folder it works in when not one of
/// its own (a reroute's), and whether it takes the focus.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NewWorker {
    pub(crate) spec: JobSpec,
    pub(crate) naming: Naming,
    pub(crate) folder: Option<WorkFolder>,
    pub(crate) focus: bool,
    /// What the user told the job it replaces, given with the task at the bind.
    pub(crate) told: Option<String>,
    /// What the job it replaces had read (section 2.12): its folder holds what that job
    /// fetched and wrote, so the job that works there starts as tainted.
    pub(crate) taint: Taint,
}

impl NewWorker {
    /// A job that replaces none, in its own folder.
    fn fresh(spec: JobSpec, naming: Naming, focus: bool) -> Self {
        Self { spec, naming, folder: None, focus, told: None, taint: Taint::default() }
    }
}

/// The result of a dispatch that accepted `jobs`, the first being the one job or the fan-out's
/// parent: a sentence, and the structured output with the ack the brain says.
fn started(jobs: &[Job]) -> Option<Done> {
    let first = jobs.first()?;
    let output = JobsDispatchOutput {
        jobs: jobs
            .iter()
            .map(|job| DispatchedJob {
                job: job.id,
                name: job.name.clone(),
                ordinal: job.ordinal,
                queued: false,
            })
            .collect(),
        ack: format!("Starting {}.", what_starts(first)),
    };
    let text = format!("Started {} ({}).", first.name, first.id);
    let result = text_result(text, false, serde_json::to_value(output).ok());
    Some(Done { result, did: (!first.spec.anticipated).then_some(Did::Started(first.id)) })
}

/// A new job's row, `queued` and not yet the focus.
pub(crate) fn new_job(
    id: JobId,
    naming: Naming,
    spec: JobSpec,
    routed: &Routed,
    session: Option<WorkerSessionId>,
    at: WallTime,
) -> Job {
    Job {
        id,
        name: naming.name,
        slug: naming.slug,
        ordinal: naming.ordinal,
        spec,
        status: JobStatus::Queued,
        route: routed.route,
        model: routed.model.clone(),
        session,
        created: at,
        updated: at,
        last_progress: None,
        progress_pct: None,
        salience_pct: 50,
        worktree: None,
        branch: None,
        snapshot_ref: None,
        cost: Cost::default(),
        grants: Vec::new(),
        taint: Taint::default(),
        focus: false,
        override_words: routed.words.clone(),
        approval_deadline: None,
    }
}

impl Core {
    /// A tool call through the dispatcher. The core serves `jobs_dispatch` and `jobs_control`
    /// from an addressed brain turn and refuses everything else with a sentence.
    pub(crate) fn tool_call(&mut self, cx: &mut Cx<'_>, ctx: TraceCtx, request: ToolCallRequest) {
        let call = ctx.call.unwrap_or_else(|| CallId::from_parts(cx.mint(), cx.random()));
        let turn = match &request.origin {
            CallOrigin::Brain { turn, .. } | CallOrigin::FastPath { turn } => Some(*turn),
            CallOrigin::Worker { .. }
            | CallOrigin::Replay { .. }
            | CallOrigin::Session
            | CallOrigin::Core => None,
        };
        if let CallOrigin::Brain { turn, .. } = &request.origin {
            self.brain_called(cx, *turn);
        }
        let outcome = match request.tool.as_str() {
            "jobs_dispatch" => self.dispatch(cx, &request, call),
            "jobs_control" => self.control(cx, &request),
            tool => Err(text_result(format!("{tool} is not available yet."), true, None)),
        };
        let result = match outcome {
            Ok(Done { result, did }) => {
                self.brain.did(did);
                result
            }
            Err(result) => result,
        };
        let reply_ctx = TraceCtx { turn, job: None, call: Some(call) };
        let caller: Caller = request.caller;
        cx.push(reply_ctx, Effect::ToolReply { caller, call, result });
    }

    /// The brain turn in flight that `request` comes from, when the brain's own shim sent it
    /// for that turn and the turn is addressed; otherwise an error result, with `ambient` the
    /// sentence for an ambient turn. The turn is the core's own record, never what the
    /// request claims.
    pub(crate) fn acting_turn(
        &self,
        request: &ToolCallRequest,
        ambient: &str,
    ) -> Result<TurnId, ToolResult> {
        let from_brain = matches!(request.caller, Caller::Shim { role: ShimRole::Brain, .. });
        let CallOrigin::Brain { turn, .. } = &request.origin else {
            return Err(refusal(NOT_THE_CONVERSATION));
        };
        if !from_brain {
            return Err(refusal(NOT_THE_CONVERSATION));
        }
        let in_flight = self.brain.live_turn().filter(|(live, _)| live == turn);
        let Some((turn, authority)) = in_flight else {
            return Err(refusal("That request was cancelled or has ended."));
        };
        if authority == TurnAuthority::Ambient {
            return Err(refusal(ambient));
        }
        Ok(turn)
    }

    /// Only an opted-in follow-up with known room in the current plan window may run, and none that
    /// would cost extra.
    fn can_anticipate(&self, at: WallTime) -> bool {
        let policy = self.config.config.anticipation;
        policy.enabled
            && !self.credits.pay()
            && self.jobs.follow_up_available
            && self.plan_usage.five_hour_pct.is_some_and(|pct| pct < policy.max_plan_pct)
            && self.plan_usage.resets_at.is_none_or(|reset| reset > at)
    }

    /// `jobs_dispatch`: one job or a fan-out, or an error result saying why not. A kind v0.1
    /// does not run is refused before routing and admission: its `UserError` goes on the bus
    /// for the HUD, and its sentence is the error result's text. The result carries no
    /// structured output, since `output` must match the op's output schema,
    /// `JobsDispatchOutput`.
    fn dispatch(
        &mut self,
        cx: &mut Cx<'_>,
        request: &ToolCallRequest,
        call: CallId,
    ) -> Result<Done, ToolResult> {
        let turn =
            self.acting_turn(request, "A job can only start from something the user asked.")?;
        let args: JobsDispatch = serde_json::from_value(request.args.get().clone())
            .map_err(|_| refusal("That job request was not valid."))?;
        if !args.kind.built_in_v0_1() {
            let error = user_error::job_kind_unavailable();
            let sentence = error.sentence.clone();
            let ctx = TraceCtx { turn: Some(turn), job: None, call: Some(call) };
            cx.emit(ctx, BusEvent::UserError(error));
            return Err(text_result(sentence, true, None));
        }
        if !dispatchable(args.kind) {
            return Err(refusal("I can't start a job of that kind."));
        }
        let fanout = args.fanout.unwrap_or(1);
        if fanout == 0 || fanout > FANOUT_MAX {
            return Err(refusal("A fan-out takes one to eight agents."));
        }
        if args.kind == JobKind::DeepAnswer && fanout > 1 {
            return Err(refusal("Use one worker for a deep answer. I can't combine answers yet."));
        }
        if args.anticipated && (args.kind != JobKind::DeepAnswer || !self.can_anticipate(cx.at)) {
            return Err(refusal("I can't start an anticipated lookup now."));
        }
        let mode = args.mode.unwrap_or(FanoutMode::Compete);
        if fanout > 1 && mode == FanoutMode::Split && args.subtasks.len() != usize::from(fanout) {
            return Err(refusal("Give one sub-task for each agent."));
        }
        if self.jobs.live.len().saturating_add(usize::from(fanout)) > MAX_LIVE {
            return Err(refusal(BUSY));
        }
        let open = self.jobs.all().iter().filter(|job| !job.status.is_terminal()).count();
        let room = if fanout > 1 { usize::from(fanout).saturating_add(1) } else { 1 };
        if open.saturating_add(room) > lifecycle::KEPT {
            return Err(refusal(FULL));
        }
        // A depth the brain passes is its own choice unless the user said it (section 2.3).
        let ask = Ask {
            route: args.route,
            model: args.model.clone(),
            depth: args.depth,
            depth_said: false,
        };
        let routed = self.route_for(args.kind, &ask).map_err(refusal)?;
        let spec = JobSpec {
            kind: args.kind,
            task: cut(&args.task, TASK_CHARS),
            title_hint: args.title_hint,
            depth: routed.depth,
            route: args.route,
            model: args.model,
            fanout,
            mode,
            subtasks: args.subtasks,
            subquestions: args.subquestions,
            repo: args.repo.map(Personal::new),
            resume_session: None,
            skill: None,
            slots: BTreeMap::new(),
            topic: args.topic,
            anticipated: args.anticipated,
            authorized_by: turn,
            parent: None,
            chrome: false,
        };
        self.brain_acts(cx);
        let jobs = if fanout > 1 {
            self.fan_out(cx, &spec, &routed)
        } else {
            let hint = spec.title_hint.clone();
            let naming = self.jobs.registry.naming(hint.as_deref(), spec.kind, None, cx.at).ok();
            naming
                .and_then(|naming| {
                    self.start_worker(cx, NewWorker::fresh(spec, naming, true), &routed)
                })
                .map(|job| vec![job])
        };
        let done = jobs.as_deref().and_then(started).ok_or_else(|| refusal(FULL))?;
        self.jobs.follow_up_available &= !args.anticipated;
        Ok(done)
    }

    /// A fan-out: its parent, which takes the focus, then one child per worker, each with its
    /// own session, the whole task in `compete` mode and its own sub-task in `split` mode.
    /// `dispatch` has already made sure the registry has room for the parent and every child,
    /// and the parent stays unfinished while they are accepted, so once the parent is kept
    /// no child is refused.
    fn fan_out(&mut self, cx: &mut Cx<'_>, spec: &JobSpec, routed: &Routed) -> Option<Vec<Job>> {
        let id = JobId::from_parts(cx.mint(), cx.random());
        let hint = spec.title_hint.as_deref();
        let naming = self.jobs.registry.naming(hint, spec.kind, None, cx.at).ok()?;
        let parent = new_job(id, naming, spec.clone(), routed, None, cx.at);
        let mut jobs =
            vec![self.admit(cx, parent, Some(spec.authorized_by), &routed.reason, true)?];
        for n in 0..usize::from(spec.fanout) {
            let task = match spec.mode {
                FanoutMode::Split => {
                    spec.subtasks.get(n).map_or_else(String::new, |t| cut(t, TASK_CHARS))
                }
                FanoutMode::Compete => spec.task.clone(),
            };
            let child =
                JobSpec { task, fanout: 1, subtasks: Vec::new(), parent: Some(id), ..spec.clone() };
            let naming = self.jobs.registry.naming(None, spec.kind, Some(id), cx.at).ok()?;
            jobs.push(self.start_worker(cx, NewWorker::fresh(child, naming, false), routed)?);
        }
        Some(jobs)
    }

    /// Accepts a job a worker runs and starts its cold session, in its own folder or in the
    /// folder `worker` names. Nothing when [`MAX_LIVE`] workers run already, the one place
    /// that bound is kept, or when the registry refuses the job.
    pub(crate) fn start_worker(
        &mut self,
        cx: &mut Cx<'_>,
        worker: NewWorker,
        routed: &Routed,
    ) -> Option<Job> {
        if self.jobs.live.len() >= MAX_LIVE {
            return None;
        }
        let NewWorker { spec, naming, folder, focus, told, taint } = worker;
        let id = JobId::from_parts(cx.mint(), cx.random());
        let session = WorkerSessionId::from_parts(cx.mint(), cx.random());
        let turn = spec.authorized_by;
        let mut job = new_job(id, naming, spec, routed, Some(session), cx.at);
        job.taint = taint;
        let job = self.admit(cx, job, Some(turn), &routed.reason, focus)?;
        let own = || WorkFolder::of(&job, session, &self.config.local_time);
        let folder = folder.unwrap_or_else(own);
        self.spans.open_session(id, job.route);
        let spec = session_spec(Worker {
            session,
            folder: &folder,
            kind: job.spec.kind,
            route: job.route,
            model: &job.model,
            trace: job_ctx(id),
        });
        cx.push(job_ctx(id), Effect::Worker(session, WorkerCmd::Start(Box::new(spec))));
        let kind = job.spec.kind;
        let said = told.clone().unwrap_or_default();
        let live = Live {
            kind,
            session,
            folder,
            bound: false,
            initialized: false,
            owed: 0,
            steer: told,
            failed_call: None,
            told: said,
        };
        self.jobs.live.insert(id, live);
        Some(job)
    }

    /// Keeps a new job, gives it the focus when `focus` says so, and announces it on the bus
    /// with its row and the rows whose focus moved. Nothing when the registry refuses it.
    pub(crate) fn admit(
        &mut self,
        cx: &mut Cx<'_>,
        job: Job,
        turn: Option<TurnId>,
        reason: &str,
        focus: bool,
    ) -> Option<Job> {
        let id = job.id;
        self.jobs.registry.accept(job).ok()?;
        let moved = if focus { self.jobs.registry.focus_on(id, cx.at) } else { Vec::new() };
        let job = self.jobs.registry.get(id)?.clone();
        if let Some(parent) = job.spec.parent {
            let tally = self.jobs.fanouts.entry(parent).or_default();
            tally.accepted = tally.accepted.saturating_add(1);
        }
        let ctx = TraceCtx { turn, job: Some(id), call: None };
        cx.emit(
            ctx,
            BusEvent::JobAccepted {
                job: id,
                name: job.name.clone(),
                ordinal: job.ordinal,
                kind: job.spec.kind,
                route: job.route,
                model: job.model.clone(),
                reason: reason.to_owned(),
            },
        );
        cx.push(ctx, Effect::Persist(Record::JobUpsert(Box::new(job.clone()))));
        self.persist_rows(cx, moved.into_iter().filter(|moved| *moved != id));
        self.spans.open_job(id, job.spec.authorized_by, job.spec.kind, job.route);
        Some(job)
    }

    /// Persists the rows of `jobs` as they now are.
    pub(crate) fn persist_rows(&self, cx: &mut Cx<'_>, jobs: impl IntoIterator<Item = JobId>) {
        for id in jobs {
            if let Some(job) = self.jobs.registry.get(id) {
                cx.push(job_ctx(id), Effect::Persist(Record::JobUpsert(Box::new(job.clone()))));
            }
        }
    }

    /// Moves the focus to `id`, with the rows whose focus changed.
    pub(crate) fn focus(&mut self, cx: &mut Cx<'_>, id: JobId) {
        self.hud.follow(id);
        let moved = self.jobs.registry.focus_on(id, cx.at);
        self.persist_rows(cx, moved);
    }

    /// Once the focus job finished, the focus moves on, with the rows whose focus changed.
    pub(crate) fn refocus(&mut self, cx: &mut Cx<'_>) {
        let moved = self.jobs.registry.refocus(cx.at);
        self.persist_rows(cx, moved);
    }
}

impl Core {
    /// The job reaches its terminal state, once (`finish`), then its fan-out's parent ends when
    /// it was the last child running, and the focus moves on.
    pub(crate) fn end_job(&mut self, cx: &mut Cx<'_>, id: JobId, end: End) {
        let Some(job) = self.finish(cx, id, end) else { return };
        if let Some(parent) = job.spec.parent {
            self.settle_parent(cx, parent);
        }
        self.refocus(cx);
    }

    /// A fan-out speaks through its parent. A deep answer belongs to the conversation at
    /// arrival. Only a brief notice about its panel may wait for a pause.
    fn completion(&mut self, cx: &mut Cx<'_>, job: &Job, summary: &str) -> Delivery {
        if job.spec.parent.is_some() {
            return Delivery::Silent;
        }
        if job.spec.kind != JobKind::DeepAnswer {
            let text = announce::completed(&job.name, job.route.display_name(), summary);
            return Delivery::Announce(Outcome::Completed, Announcement::new(job.id, text));
        }
        let found = says_something(summary);
        if job.spec.anticipated || !found {
            self.hud.lookup_hint(&job.name, found);
            return Delivery::Silent;
        }
        self.jobs.follow_up_available = true;
        self.hud.show_answer(&job.name, summary);
        // Retire the stale promise to check before testing quiet. A user who started
        // talking while the brain was thinking still holds the floor.
        if self.brain.pending_reply(job.spec.authorized_by) {
            // It started this job, so it is not unsure.
            drop(self.interrupt_brain(cx));
        }
        if self.turns.mic_in_use_elsewhere() {
            // Nothing is said during a call, not even the notice. The panel holds the answer,
            // and the summary after release counts it (sections 2.5 and 2.8).
            self.announcements.panel_notice(None);
            return Delivery::Count(Outcome::Completed);
        }
        let relevant = self.hud.relevant(job, cx.now);
        let brief = if relevant && self.turns.quiet() && self.can_be_heard() {
            announce::better_answer(summary)
        } else {
            None
        };
        // An answer shown but not spoken gets a short line at the next pause. A user already
        // talking while the request is current keeps the floor, and the answer stays on the HUD
        // alone (acceptance 7).
        let talking = relevant && self.turns.hearing().is_some();
        let notice = brief.is_none() && !talking && self.can_be_heard();
        self.announcements.panel_notice(notice.then_some(job.id));
        if brief.is_some() {
            self.hud.told_of_answer();
        }
        brief.map_or(Delivery::Silent, Delivery::Reply)
    }

    /// The job reaches its terminal state once, with its event, row, session's end, message
    /// and fan-out tally. Returns nothing when it cannot take that step from where it is.
    fn finish(&mut self, cx: &mut Cx<'_>, id: JobId, end: End) -> Option<Job> {
        let step = match &end {
            End::Gathered { finished: 0, .. }
            | End::Failed { .. }
            | End::Unserved { .. }
            | End::Lost { .. } => Step::Fail,
            End::Completed { .. } | End::Gathered { .. } => Step::Complete,
            End::Cancelled { .. } => Step::Cancel,
        };
        let taken = self.jobs.registry.step(id, step, cx.at).ok().cloned();
        // A job that cannot take this step from where it is stays live, so a later event of its
        // session still ends it; one already finished is live no longer.
        let finished = self.jobs.registry.get(id).is_none_or(|job| job.status.is_terminal());
        let live = if finished { self.jobs.live.remove(&id) } else { None };
        let job = taken?;
        if let Some(parent) = job.spec.parent {
            let tally = self.jobs.fanouts.entry(parent).or_default();
            match &end {
                End::Completed { .. } | End::Gathered { .. } => {
                    tally.completed = tally.completed.saturating_add(1);
                }
                End::Cancelled { by } => {
                    tally.cancelled = tally.cancelled.saturating_add(1);
                    tally.last_cancel = Some(*by);
                }
                End::Failed { .. } | End::Lost { .. } => {
                    tally.failed = tally.failed.saturating_add(1);
                }
                End::Unserved { cause } => {
                    tally.failed = tally.failed.saturating_add(1);
                    if tally.unserved.len() < usize::from(FANOUT_MAX) {
                        tally.unserved.push((job.clone(), *cause));
                    }
                }
            }
        }
        self.jobs.fanouts.remove(&id);
        let (event, delivery) = match end {
            End::Completed { summary } => {
                let delivery = self.completion(cx, &job, summary.get());
                (BusEvent::JobCompleted { job: id, summary, artifacts: Vec::new() }, delivery)
            }
            End::Gathered { finished, total, unserved } => {
                gathered(&job, finished, total, unserved)
            }
            End::Failed { why } => {
                let delivery = if job.spec.anticipated {
                    self.hud.lookup_hint(&job.name, false);
                    Delivery::Silent
                } else {
                    let line = Announcement::new(id, announce::failed(&job.name, &why));
                    Delivery::Announce(Outcome::Failed(None), line)
                };
                (BusEvent::JobFailed { job: id, error: why }, delivery)
            }
            End::Unserved { cause } => {
                let why = cause.why(cx.at, &self.config.local_time);
                let delivery = if job.spec.anticipated {
                    self.hud.lookup_failed(&job.name, cause);
                    Delivery::Silent
                } else if job.spec.parent.is_some() {
                    // The tally has it until the fan-out ends (`settle_parent`).
                    Delivery::Silent
                } else {
                    let line = unserved(job.id, job.name.clone(), cause);
                    Delivery::Announce(Outcome::Failed(Some(cause)), line)
                };
                (BusEvent::JobFailed { job: id, error: why }, delivery)
            }
            End::Lost { why } => {
                let line = Announcement::new(id, announce::lost(&job.name, &why));
                (
                    BusEvent::JobFailed { job: id, error: why },
                    Delivery::Announce(Outcome::Lost, line),
                )
            }
            End::Cancelled { by } => (BusEvent::JobCancelled { job: id, by }, Delivery::Silent),
        };
        let ctx = job_ctx(id);
        cx.emit(ctx, event);
        cx.push(ctx, Effect::Persist(Record::JobUpsert(Box::new(job.clone()))));
        if let Some(live) = live {
            cx.push(ctx, Effect::Worker(live.session, WorkerCmd::Cancel));
        }
        self.spans.close_job(id);
        match delivery {
            Delivery::Announce(outcome, line) => self.tell(cx, &job, outcome, line),
            Delivery::Count(outcome) => self.announcements.hold(outcome),
            Delivery::Reply(text) => {
                self.say(cx, Owner::job(id), SpeakCause::Reply, &text);
            }
            Delivery::Silent => {}
        }
        Some(job)
    }

    /// Tells the user how `job` ended, at the next pause or after the call that is on.
    fn tell(&mut self, cx: &Cx<'_>, job: &Job, outcome: Outcome, line: Announcement) {
        if self.turns.mic_in_use_elsewhere() {
            self.hud.job_notice(job, &line.words(cx.at, &self.config.local_time));
            self.announcements.hold(outcome);
        } else {
            self.announcements.push(line);
        }
    }

    /// A fan-out ends once every child it accepted has, counted from its tally rather than
    /// from the children still kept: completed when any child completed, cancelled when the
    /// user cancelled every child (by the source that cancelled the last), and failed
    /// otherwise. What failed several of them from outside is said once, with the whole; when
    /// that was not the same for each, there is a line for each cause first. Those lines are few, so
    /// they leave room for other news. After a call a fan-out that failed counts as one job, and of
    /// one that is done each agent that failed counts too, or nobody would hear of it.
    fn settle_parent(&mut self, cx: &mut Cx<'_>, parent: JobId) {
        let Some(of) = self.jobs.registry.get(parent).filter(|job| !job.status.is_terminal())
        else {
            return;
        };
        let total = usize::from(of.spec.fanout);
        let Some(tally) = self.jobs.fanouts.get(&parent) else { return };
        if tally.ended() < tally.accepted {
            return;
        }
        let tally = tally.clone();
        let by_cause = by_cause(&tally.unserved);
        let shared = match by_cause.as_slice() {
            [(cause, agents)] => Some((agents.len(), *cause)),
            _ => None,
        };
        if self.turns.mic_in_use_elsewhere() {
            for (_, cause) in tally.unserved.iter().filter(|_| tally.completed > 0) {
                self.announcements.hold(Outcome::Failed(Some(*cause)));
            }
        } else if shared.is_none() {
            for (cause, agents) in &by_cause {
                let Some(last) = agents.last() else { continue };
                let names: Vec<_> = agents.iter().map(|agent| agent.name.clone()).collect();
                self.announcements.push(unserved(last.id, spoken_list(&names), *cause));
            }
        }
        let end = match shared {
            _ if tally.completed == 0 && tally.cancelled == tally.ended() => {
                End::Cancelled { by: tally.last_cancel.unwrap_or(CancelSource::Voice) }
            }
            Some((n, cause)) if tally.completed == 0 && n == tally.failed => {
                End::Unserved { cause }
            }
            _ => End::Gathered { finished: tally.completed.min(total), total, unserved: shared },
        };
        self.end_job(cx, parent, end);
    }

    /// Cancels the job `id` by `by`. A fan-out's unfinished children are cancelled first, by
    /// their parent, and the parent then ends once, after its last child.
    pub(crate) fn cancel(&mut self, cx: &mut Cx<'_>, id: JobId, by: CancelSource) {
        let children: Vec<JobId> = self
            .jobs
            .all()
            .iter()
            .filter(|job| job.spec.parent == Some(id) && !job.status.is_terminal())
            .map(|job| job.id)
            .collect();
        for child in children {
            self.finish(cx, child, End::Cancelled { by: CancelSource::Parent });
        }
        self.end_job(cx, id, End::Cancelled { by });
    }

    /// The first step after a restart: every job the snapshot held unfinished is interrupted,
    /// with its event and its row (invariant 12).
    pub(crate) fn interrupt_unfinished(&mut self, cx: &mut Cx<'_>) {
        for id in self.jobs.registry.restart(cx.at) {
            let Some(job) = self.jobs.registry.get(id) else { continue };
            let row = Record::JobUpsert(Box::new(job.clone()));
            cx.emit(job_ctx(id), BusEvent::JobInterrupted { job: id });
            cx.push(job_ctx(id), Effect::Persist(row));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::cut;

    #[test]
    fn a_task_is_cut_at_a_character_not_a_byte() {
        assert_eq!(cut("héllo", 2), "hé", "two characters");
        assert_eq!(cut("hi", 10), "hi", "shorter stays");
    }
}
