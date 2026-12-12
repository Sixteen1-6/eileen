//! Acceptance 3 of BUILD.md section 6.3, its other half: the reference model drives
//! `Core::step` with many jobs on random command sequences (proptest-state-machine). A command
//! is a `jobs_dispatch` of one job or a fan-out, a worker session's `Init`, `TurnDone` or
//! `Exited`, a `jobs_control` steer, reroute, focus or cancel naming a job by id or as "it", a
//! cancel from the HUD, or a restart of the core from its own `snapshot()`.
//!
//! After every command the core must have sent the `Job*` bus events and the worker commands
//! the model (`model`) expects, in order, and answered the tool call as the model does; its
//! kept jobs must be the model's; and the rows it persisted must be the store's whole truth:
//! the last row of every kept job equals the job the core holds, a job's successive rows follow
//! the graph (invariant 5), no row of a job the core dropped is unfinished (invariant 4), and
//! no job or session id comes twice, across restarts too (invariant 12).

use std::collections::BTreeMap;

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{
    Caller, Effect, Input, Record, ShimRole, ToolCallRequest, UserInput,
};
use eileen_contracts::harness::{BrainCmd, BrainEvent, WorkerCmd, WorkerEvent};
use eileen_contracts::ids::{
    Envelope, JobId, MonoTime, Personal, ToolName, TraceCtx, TurnId, Untrusted, WallTime,
    WorkerSessionId,
};
use eileen_contracts::jobs::{CallOrigin, Cost, Depth, FanoutMode, Job, JobStatus, TurnAuthority};
use eileen_contracts::record::CoreSnapshotV1;
use eileen_contracts::tools::brain::{JobAction, JobRef, JobsControl, JobsDispatch};
use eileen_core::{Core, CoreConfig};
use eileen_stdx::rng::CoreRng;
use proptest::prelude::*;
use proptest::sample::select;
use proptest_state_machine::{ReferenceStateMachine, StateMachineTest, prop_state_machine};
use serde_json::Value;

use self::model::{Ev, FANOUTS, Model, Op, Outcome, Sent, Target, WORDS, subtask_of, task_of};
use super::ports::ports;
use super::{EDGES, START_US, TITLES, open};

mod model;

/// The seed of the core's random numbers, the same again after every restart.
const SEED: u64 = 7;

/// How far the clocks move between steps, ms.
const STEP_MS: u32 = 250;

/// A session no job ever had.
fn stray() -> WorkerSessionId {
    WorkerSessionId::from_parts(1, 1)
}

struct Jobs;

impl ReferenceStateMachine for Jobs {
    type State = Model;
    type Transition = Op;

    fn init_state() -> BoxedStrategy<Model> {
        Just(Model::default()).boxed()
    }

    fn transitions(state: &Model) -> BoxedStrategy<Op> {
        let dispatch = (0..TITLES.len(), select(FANOUTS.to_vec()), any::<bool>())
            .prop_map(|(title, fanout, split)| Op::Dispatch { title, fanout, split });
        if state.ever == 0 {
            return prop_oneof![9 => dispatch, 1 => Just(Op::Restart)].boxed();
        }
        let ever = 0..state.ever;
        let live: Vec<usize> = state.jobs.iter().filter(|j| j.live).map(|j| j.n).collect();
        let unfinished: Vec<usize> =
            state.jobs.iter().filter(|j| open(j.status)).map(|j| j.n).collect();
        // Mostly a job that can still change, so a sequence gets somewhere; sometimes any job
        // ever accepted, finished or dropped, which must change nothing.
        let among = |likely: Vec<usize>| {
            if likely.is_empty() {
                ever.clone().boxed()
            } else {
                prop_oneof![5 => select(likely), 1 => ever.clone()].boxed()
            }
        };
        let worker = among(live);
        let target = prop_oneof![
            3 => among(unfinished.clone()).prop_map(Target::Id),
            1 => Just(Target::It),
        ];
        prop_oneof![
            4 => dispatch,
            6 => worker.clone().prop_map(Op::Ready),
            5 => (worker.clone(), prop::bool::weighted(0.2))
                .prop_map(|(job, is_error)| Op::TurnDone { job, is_error }),
            1 => worker.prop_map(Op::Exited),
            3 => (target.clone(), 0..WORDS.len())
                .prop_map(|(target, words)| Op::Steer { target, words }),
            2 => target.clone().prop_map(Op::Reroute),
            1 => target.clone().prop_map(Op::Follow),
            2 => target.prop_map(Op::Cancel),
            1 => among(unfinished).prop_map(Op::HudCancel),
            1 => Just(Op::Restart),
        ]
        .boxed()
    }

    fn preconditions(state: &Model, transition: &Op) -> bool {
        let known = |n: &usize| *n < state.ever;
        match transition {
            Op::Dispatch { .. } | Op::Restart => true,
            Op::Ready(n) | Op::Exited(n) | Op::HudCancel(n) | Op::TurnDone { job: n, .. } => {
                known(n)
            }
            Op::Steer { target, .. }
            | Op::Reroute(target)
            | Op::Follow(target)
            | Op::Cancel(target) => match target {
                Target::Id(n) => known(n),
                Target::It => true,
            },
        }
    }

    fn apply(mut state: Model, transition: &Op) -> Model {
        state.take(transition);
        state
    }
}

/// The core under test, with what a store and the worker sessions would hold.
struct Sut {
    core: Core,
    rng: CoreRng,
    seq: u64,
    mono_ms: u64,
    wall_ms: i64,
    /// Every job ever accepted, in accept order: the model's numbers.
    ids: Vec<JobId>,
    /// Every session ever started, with its job's number.
    sessions: BTreeMap<WorkerSessionId, usize>,
    /// Each job's latest session, by its number.
    latest: BTreeMap<usize, WorkerSessionId>,
    /// The last row persisted for each job.
    store: BTreeMap<JobId, Job>,
    /// What the command being applied has caused so far.
    got: Outcome,
}

impl Sut {
    fn number(&self, job: JobId) -> usize {
        self.ids.iter().position(|id| *id == job).expect("an event names a job never accepted")
    }

    /// The latest session of the job `n`, or one no job has when it never had a worker.
    fn session(&self, n: usize) -> WorkerSessionId {
        self.latest.get(&n).copied().unwrap_or_else(stray)
    }

    /// One step, with the clocks moved on; returns the brain turn it sent, if any.
    fn step(&mut self, body: Input) -> Option<TurnId> {
        self.seq += 1;
        self.mono_ms += u64::from(STEP_MS);
        self.wall_ms += i64::from(STEP_MS);
        let mono = MonoTime(self.mono_ms * 1_000_000);
        let at = WallTime(START_US + self.wall_ms * 1_000);
        let input = Envelope { seq: self.seq, at, mono, ctx: TraceCtx::default(), body };
        let mut effects = Vec::new();
        self.core.step(mono, &mut self.rng, input, &mut effects);
        let mut turn = None;
        for effect in effects {
            if let Effect::Emit(event) = &effect.body {
                self.note_event(event);
            } else if let Effect::Worker(session, cmd) = &effect.body {
                self.note_sent(effect.ctx.job, *session, cmd);
            } else if let Effect::Persist(Record::JobUpsert(row)) = &effect.body {
                self.note_row(row);
            } else if let Effect::ToolReply { result, .. } = &effect.body {
                self.got.refused = Some(result.is_error);
            } else if let Effect::Brain(BrainCmd::Turn { turn: sent, .. }) = &effect.body {
                turn = Some(*sent);
            }
        }
        turn
    }

    fn note_event(&mut self, event: &BusEvent) {
        let ev = if let BusEvent::JobAccepted { job, name, ordinal, kind, .. } = event {
            assert!(!self.ids.contains(job), "the job id {job} was given twice (invariant 12)");
            self.ids.push(*job);
            let job = self.ids.len() - 1;
            Ev::Accepted { job, name: name.clone(), ordinal: *ordinal, kind: *kind }
        } else if let BusEvent::JobStarted { job, .. } = event {
            Ev::Started(self.number(*job))
        } else if let BusEvent::JobCompleted { job, .. } = event {
            Ev::Completed(self.number(*job))
        } else if let BusEvent::JobFailed { job, .. } = event {
            Ev::Failed(self.number(*job))
        } else if let BusEvent::JobCancelled { job, by } = event {
            Ev::Cancelled(self.number(*job), *by)
        } else if let BusEvent::JobInterrupted { job } = event {
            Ev::Interrupted(self.number(*job))
        } else {
            // Every job event's variant is named `Job...`.
            let variant = format!("{event:?}");
            assert!(!variant.starts_with("Job"), "a job event the model does not know: {variant}");
            return;
        };
        self.got.events.push(ev);
    }

    fn note_sent(&mut self, of: Option<JobId>, session: WorkerSessionId, cmd: &WorkerCmd) {
        let of = of.map(|job| self.number(job));
        if let WorkerCmd::Start(spec) = cmd {
            let job = of.expect("a session starts for a job");
            assert_eq!(spec.session, session, "the session its spec names");
            let again = self.sessions.insert(session, job);
            assert_eq!(again, None, "the session id {session} was given twice (invariant 12)");
            self.latest.insert(job, session);
            self.got.sent.push(Sent::Start(job));
            return;
        }
        let job = *self.sessions.get(&session).expect("a command for a session never started");
        assert_eq!(of, Some(job), "a session's command carries its job");
        let sent = if let WorkerCmd::Bind(binding) = cmd {
            assert_eq!(binding.job, self.ids[job], "bound to its own job");
            Sent::Bind { job, task: binding.task.clone(), added: String::new() }
        } else if matches!(cmd, WorkerCmd::Interrupt) {
            Sent::Interrupt(job)
        } else if let WorkerCmd::Prompt { text } = cmd {
            Sent::Prompt(job, text.clone())
        } else if matches!(cmd, WorkerCmd::Cancel) {
            Sent::Cancel(job)
        } else {
            panic!("a worker command the model does not know: {cmd:?}");
        };
        self.got.sent.push(sent);
    }

    /// A row reaches the store: a job's first row is `queued`, and each later one keeps its
    /// state or takes one edge of the model's graph (invariant 5).
    fn note_row(&mut self, row: &Job) {
        match self.store.get(&row.id).map(|before| before.status) {
            None => assert_eq!(row.status, JobStatus::Queued, "{}: its first row", row.id),
            Some(before) => {
                let legal = EDGES.iter().any(|(from, _, to)| *from == before && *to == row.status);
                assert!(
                    before == row.status || legal,
                    "{}: a row goes from {before:?} to {:?}, which is no edge",
                    row.id,
                    row.status
                );
            }
        }
        self.store.insert(row.id, row.clone());
    }

    /// A tool call from the brain's own shim, in a brain turn of its own that then ends.
    fn call(&mut self, tool: &str, args: Value) {
        let text = Personal::new("change my jobs".to_owned());
        let turn = self.step(Input::User(UserInput::Typed { text })).expect("sent to the brain");
        self.step(Input::ToolCall(ToolCallRequest {
            caller: Caller::Shim { connection: 1, role: ShimRole::Brain },
            origin: CallOrigin::Brain { turn, authority: TurnAuthority::Addressed },
            tool: ToolName::new(tool).expect("a tool name"),
            args: Untrusted::new(args),
            paths: Vec::new(),
            urls: Vec::new(),
            traceparent: None,
        }));
        self.step(Input::Brain(BrainEvent::TurnDone {
            instance: 1,
            turn,
            cost: Cost::default(),
            context_tokens: 0,
            is_error: false,
        }));
    }

    fn dispatch(&mut self, title: usize, fanout: u8, split: bool) {
        let (hint, kind, name, _) = TITLES[title];
        let split = split && fanout > 1;
        let subtasks =
            if split { (1..=fanout).map(|k| subtask_of(name, k)).collect() } else { Vec::new() };
        let args = JobsDispatch {
            kind,
            task: task_of(name),
            title_hint: hint.map(str::to_owned),
            depth: None,
            fanout: Some(fanout),
            mode: Some(if split { FanoutMode::Split } else { FanoutMode::Compete }),
            subtasks,
            subquestions: Vec::new(),
            repo: None,
            route: None,
            model: None,
            skill: None,
            slots: None,
            topic: None,
            anticipated: false,
        };
        self.call("jobs_dispatch", serde_json::to_value(args).expect("arguments"));
    }

    fn control(&mut self, target: Target, action: JobAction) {
        let job = match target {
            Target::Id(n) => JobRef::Id(self.ids[n]),
            Target::It => JobRef::Name("it".to_owned()),
        };
        let args = JobsControl { job, action };
        self.call("jobs_control", serde_json::to_value(args).expect("arguments"));
    }

    /// The core stops and a new one starts from its snapshot, as the store would hand it back,
    /// with its monotonic clock and its random numbers starting again, and the wall clock set
    /// back to where the first core started: the step after the new core's first has the
    /// first core's first time and random numbers, so only what the snapshot keeps of the IDs
    /// already minted stops it minting them again (invariant 12).
    fn restart(&mut self) {
        let saved = serde_json::to_value(self.core.snapshot()).expect("a snapshot is JSON");
        let snapshot: CoreSnapshotV1 = serde_json::from_value(saved).expect("and reads back");
        self.core = Core::new(CoreConfig::default(), ports(), Some(snapshot));
        self.rng = CoreRng::from_seed(SEED);
        self.mono_ms = 0;
        self.wall_ms = -i64::from(STEP_MS);
        self.step(Input::User(UserInput::SetMute(false)));
    }

    fn take(&mut self, op: &Op) {
        self.got = Outcome::default();
        let done = |is_error| WorkerEvent::TurnDone {
            cost: Cost::default(),
            is_error,
            summary: Untrusted::new("Done.".to_owned()),
        };
        match *op {
            Op::Dispatch { title, fanout, split } => self.dispatch(title, fanout, split),
            Op::Ready(n) => {
                self.step(Input::Worker(self.session(n), init()));
            }
            Op::TurnDone { job, is_error } => {
                self.step(Input::Worker(self.session(job), done(is_error)));
            }
            Op::Exited(n) => {
                let exited = WorkerEvent::Exited { code: Some(1) };
                self.step(Input::Worker(self.session(n), exited));
            }
            Op::Steer { target, words } => {
                self.control(target, JobAction::Steer { text: WORDS[words].to_owned() });
            }
            Op::Reroute(target) => {
                let deep =
                    JobAction::Reroute { route: None, model: None, depth: Some(Depth::Deep) };
                self.control(target, deep);
            }
            Op::Follow(target) => self.control(target, JobAction::Focus),
            Op::Cancel(target) => self.control(target, JobAction::Cancel),
            Op::HudCancel(n) => {
                self.step(Input::User(UserInput::CancelJob(self.ids[n])));
            }
            Op::Restart => self.restart(),
        }
    }
}

/// A worker session's `system/init`.
fn init() -> WorkerEvent {
    WorkerEvent::Init {
        session_id: "s1".to_owned(),
        pid: 42,
        model: "mid-model".to_owned(),
        tools: Vec::new(),
        mcp_servers: Vec::new(),
        plugins: Vec::new(),
        capabilities: Vec::new(),
    }
}

/// Whether the core sent a session what the model expects: a bind's text starts with the job's
/// task and, when the user added words before it, ends with them.
fn same_command(wanted: &Sent, got: &Sent) -> bool {
    match (wanted, got) {
        (Sent::Bind { job, task, added }, Sent::Bind { job: bound, task: text, .. }) => {
            let whole =
                if added.is_empty() { text == task } else { text.ends_with(added.as_str()) };
            job == bound && whole && text.starts_with(task.as_str())
        }
        _ => wanted == got,
    }
}

impl StateMachineTest for Jobs {
    type SystemUnderTest = Sut;
    type Reference = Self;

    fn init_test(_: &Model) -> Sut {
        Sut {
            core: Core::new(CoreConfig::default(), ports(), None),
            rng: CoreRng::from_seed(SEED),
            seq: 0,
            mono_ms: 0,
            wall_ms: 0,
            ids: Vec::new(),
            sessions: BTreeMap::new(),
            latest: BTreeMap::new(),
            store: BTreeMap::new(),
            got: Outcome::default(),
        }
    }

    fn apply(mut state: Sut, ref_state: &Model, transition: Op) -> Sut {
        let op = format!("{transition:?}");
        state.take(&transition);
        let (wanted, got) = (&ref_state.expect, &state.got);
        assert_eq!(got.refused, wanted.refused, "{op}: whether the call was refused");
        assert_eq!(got.events, wanted.events, "{op}: the job events, in order");
        let same = got.sent.len() == wanted.sent.len()
            && wanted.sent.iter().zip(&got.sent).all(|(wanted, got)| same_command(wanted, got));
        assert!(same, "{op}: the worker commands: wanted {:?}, got {:?}", wanted.sent, got.sent);
        state
    }

    fn check_invariants(state: &Sut, ref_state: &Model) {
        let kept = state.core.snapshot().jobs;
        let numbers: Vec<usize> = kept.iter().map(|job| state.number(job.id)).collect();
        let wanted: Vec<usize> = ref_state.jobs.iter().map(|job| job.n).collect();
        assert_eq!(numbers, wanted, "the same jobs kept, in accept order");
        for (job, theirs) in kept.iter().zip(&ref_state.jobs) {
            assert_eq!(job.status, theirs.status, "{}: its state", job.name);
            let naming = (job.name.as_str(), job.ordinal, job.spec.kind);
            assert_eq!(naming, (theirs.name.as_str(), theirs.ordinal, theirs.kind), "its name");
            let parent = job.spec.parent.map(|parent| state.number(parent));
            assert_eq!(parent, theirs.parent, "{}: its fan-out", job.name);
            assert_eq!(job.session.is_some(), theirs.worker, "{}: its session", job.name);
            assert_eq!(state.store.get(&job.id), Some(job), "{}: its last row", job.name);
        }
        let focused = |job: &&Job| job.focus && open(job.status);
        let focus: Vec<usize> =
            kept.iter().filter(focused).map(|job| state.number(job.id)).collect();
        let wanted: Vec<usize> = ref_state.focus.into_iter().collect();
        assert_eq!(focus, wanted, "the one unfinished job in focus");
        for (n, job) in kept.iter().enumerate() {
            let twice = kept.iter().skip(n + 1).any(|later| later.slug == job.slug);
            assert!(!twice, "two kept jobs share the slug {}", job.slug);
        }
        for row in state.store.values() {
            let dropped = kept.iter().all(|job| job.id != row.id);
            assert!(
                !dropped || !open(row.status),
                "{}: dropped by the core with an unfinished row in the store",
                row.id
            );
        }
    }
}

prop_state_machine! {
    // Up to 120 commands, so a sequence often fills the 16 sessions and the 32 kept jobs.
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn the_core_agrees_with_the_reference_model(sequential 1..=120 => Jobs);
}
