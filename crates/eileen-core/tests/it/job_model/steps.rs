//! Drive the core through its public inputs. Only the driver knows the IDs the core minted.
//! The model numbers jobs in accept order and predicts the writes, events and worker commands
//! of each step, including intermediate writes when a finished job gives up the focus.

use std::collections::BTreeMap;

use eileen_contracts::bus::{BusEvent, CancelSource};
use eileen_contracts::core_io::{
    Caller, Effect, Input, Record, ShimRole, ToolCallRequest, UserInput,
};
use eileen_contracts::harness::{BrainCmd, WorkerCmd, WorkerEvent};
use eileen_contracts::ids::{
    Envelope, JobId, MonoTime, Personal, ToolName, TraceCtx, TurnId, Untrusted, WallTime,
    WorkerSessionId,
};
use eileen_contracts::jobs::{CallOrigin, Cost, Depth, Job, JobStatus, TurnAuthority};
use eileen_core::{Core, CoreConfig};
use eileen_stdx::rng::CoreRng;
use proptest::prelude::*;
use proptest::sample::select;
use proptest_state_machine::{ReferenceStateMachine, StateMachineTest};
use serde_json::{Value, json};

use super::{Expect, KEPT, Model, ModelJob, Move, Naming, TITLES, id_of, job, open};
use crate::scripted::ports;

// Repeat a title so that even unrelated fan-outs contend for slugs.
const TITLE: usize = 3;
const REQUEST: &str = "work on the parser";
const STEER: &str = "check the error case";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    Dispatch(u8),
    Ready(JobId),
    Init(JobId),
    Done(JobId, bool),
    Exit(JobId),
    Steer(JobId),
    Reroute(JobId),
    Cancel(JobId),
    Restart,
}

/// One observable effect for a job. A worker's Start opens its session. Started is the
/// later event when it takes the task, or when a parent's first agent takes one.
#[derive(Debug, Clone)]
enum Change {
    Accepted,
    Started,
    Completed(String),
    Failed,
    Cancelled(CancelSource),
    Interrupted,
    Write(ModelJob, bool),
    Start,
    Bind(String),
    Interrupt,
    Prompt,
    Cancel,
}

#[derive(Debug, Clone, Default)]
struct Details {
    fanout: u8,
    rerouted: bool,
    owed: u8,
    /// The bound session sent its first init, so a steer can interrupt it.
    initialized: bool,
    told: Vec<&'static str>,
    // Keep outcomes even after the model has dropped a finished child to make room.
    outcomes: Vec<JobStatus>,
    updated: i64,
}

#[derive(Debug, Clone, Default)]
pub(super) struct State {
    model: Model,
    details: BTreeMap<JobId, Details>,
    // A restart interrupts the job but leaves its persisted flag until focus next moves.
    focus: Option<JobId>,
    changes: Vec<(JobId, Change)>,
}

impl State {
    fn row(&self, id: JobId) -> &ModelJob {
        self.model.jobs.iter().find(|j| j.id == id).expect("kept")
    }

    fn details_mut(&mut self, id: JobId) -> &mut Details {
        self.details.get_mut(&id).expect("every accepted job has details")
    }

    fn children(&self, id: JobId) -> Vec<JobId> {
        self.model
            .jobs
            .iter()
            .filter(|j| j.parent == Some(id) && open(j.status))
            .map(|j| j.id)
            .collect()
    }

    /// Keep dispatches within the core's 16 sessions and the registry's 32 rows.
    /// Shrinking must also keep a worker's commands after its dispatch.
    fn commands(&self) -> Vec<Command> {
        let mut choices = vec![Command::Restart];
        // An exit can arrive after the job ended, even after its replacement started.
        let ended = |j: &&ModelJob| !open(j.status) && self.details[&j.id].fanout == 1;
        if let Some(last) = self.model.jobs.iter().rev().find(ended) {
            choices.push(Command::Exit(last.id));
        }
        let mut workers = 0_usize;
        let mut active = 0;
        for row in self.model.jobs.iter().filter(|j| open(j.status)) {
            let id = row.id;
            active += 1;
            choices.extend([Command::Cancel(id), Command::Steer(id)]);
            if self.details[&id].fanout > 1 {
                continue;
            }
            workers += 1;
            choices.extend([Command::Exit(id), Command::Reroute(id)]);
            if row.status == JobStatus::Queued {
                choices.extend([Command::Ready(id); 3]);
            } else {
                if !self.details[&id].initialized {
                    choices.push(Command::Init(id));
                }
                choices.extend([Command::Done(id, false), Command::Done(id, true)]);
            }
        }
        if active == KEPT {
            choices.retain(|cmd| !matches!(cmd, Command::Reroute(_)));
        }
        for n in [1, 1, 1, 2, 3, 4, 8] {
            if workers + usize::from(n) <= 16
                && active + usize::from(n) + usize::from(n > 1) <= KEPT
            {
                choices.push(Command::Dispatch(n));
            }
        }
        choices
    }

    fn write(&mut self, id: JobId) {
        let row = self.row(id).clone();
        self.details_mut(id).updated = self.model.now;
        self.changes.push((id, Change::Write(row, self.focus == Some(id))));
    }

    fn focus(&mut self, next: Option<JobId>) {
        if self.focus != next {
            let mut changed = [self.focus, next];
            self.focus = next;
            changed.sort_unstable();
            for id in changed.into_iter().flatten() {
                self.write(id);
            }
        }
    }

    fn admit(&mut self, details: Details, focus: bool) {
        let id = id_of(self.model.minted);
        let worker = details.fanout == 1;
        self.details.insert(id, details);
        let previous = if focus { self.focus.replace(id) } else { None };
        self.changes.push((id, Change::Accepted));
        self.write(id);
        if let Some(old) = previous.filter(|old| self.model.jobs.iter().any(|j| j.id == *old)) {
            self.write(old);
        }
        if worker {
            self.changes.push((id, Change::Start));
        }
    }

    fn accept(&mut self, parent: Option<JobId>, fanout: u8) {
        let accepted = self.model.accept(TITLE, 0, parent, false);
        assert!(matches!(accepted, Expect::Accept { kept: true, .. }), "{accepted:?}");
        self.admit(Details { fanout, ..Details::default() }, parent.is_none());
    }

    fn change(&mut self, id: JobId, mv: Move, event: Change) {
        assert_eq!(self.model.take(id, mv), Expect::Moved, "legal {mv:?} for {id}");
        self.changes.push((id, event));
        self.write(id);
    }

    fn ready(&mut self, id: JobId) {
        let worker = self.details_mut(id);
        worker.owed = 1;
        let mut task = "a task".to_owned();
        if !worker.told.is_empty() {
            task.push_str("\n\nThe user added: ");
            task.push_str(&worker.told.join("\n"));
        }
        self.changes.push((id, Change::Bind(task)));
        self.change(id, Move::Start, Change::Started);
        if let Some(parent) = self.row(id).parent
            && self.row(parent).status == JobStatus::Queued
        {
            self.change(parent, Move::Start, Change::Started);
        }
    }

    fn steer(&mut self, id: JobId) {
        let workers = if self.details[&id].fanout == 1 { vec![id] } else { self.children(id) };
        let mut told = false;
        for worker in workers {
            let details = self.details_mut(worker);
            if details.owed == 8 {
                continue;
            }
            told = true;
            details.told.push(STEER);
            if details.owed > 0 {
                details.owed += 1;
                if details.initialized {
                    self.changes.push((worker, Change::Interrupt));
                }
                self.changes.push((worker, Change::Prompt));
            }
        }
        if told {
            self.focus(Some(id));
        }
    }

    fn reroute(&mut self, id: JobId) {
        self.changes.push((id, Change::Cancel));
        let old = self.row(id).clone();
        self.model.minted += 1;
        let next = ModelJob {
            id: id_of(self.model.minted),
            slug: self.model.free_slug(old.slug),
            status: JobStatus::Queued,
            created: self.model.now,
            ..old
        };
        assert!(self.model.keep(next), "room for a successor");
        let told = self.details[&id].told.clone();
        self.admit(Details { fanout: 1, rerouted: true, told, ..Details::default() }, true);
        // The reroute's brain turn was typed (`request`), so the old job's cancel is too.
        self.change(id, Move::Cancel, Change::Cancelled(CancelSource::Typed));
    }

    fn end(&mut self, id: JobId, mv: Move, event: Change) {
        for child in self.children(id) {
            self.change(child, Move::Cancel, Change::Cancelled(CancelSource::Parent));
            self.changes.push((child, Change::Cancel));
        }
        self.change(id, mv, event);
        if self.details[&id].fanout == 1 {
            self.changes.push((id, Change::Cancel));
        }
        if let Some(parent) = self.row(id).parent {
            let status = self.row(id).status;
            self.details_mut(parent).outcomes.push(status);
            if self.children(parent).is_empty() {
                let fan = &self.details[&parent];
                let done = fan.outcomes.iter().filter(|s| **s == JobStatus::Completed).count();
                if done > 0 {
                    let summary = format!("{done} of {} agents finished.", fan.fanout);
                    self.change(parent, Move::Complete, Change::Completed(summary));
                } else if fan.outcomes.contains(&JobStatus::Failed) {
                    self.change(parent, Move::Fail, Change::Failed);
                } else {
                    self.change(parent, Move::Cancel, Change::Cancelled(CancelSource::Hud));
                }
            }
        }
        if self.focus.is_some_and(|job| !open(self.row(job).status)) {
            let next = self.model.jobs.iter().rev().find(|j| j.parent.is_none() && open(j.status));
            self.focus(next.map(|j| j.id));
        }
    }
}

pub(super) struct Steps;

impl ReferenceStateMachine for Steps {
    type State = State;
    type Transition = Command;

    fn init_state() -> BoxedStrategy<State> {
        Just(State::default()).boxed()
    }

    fn transitions(state: &State) -> BoxedStrategy<Command> {
        select(state.commands()).boxed()
    }

    fn preconditions(state: &State, transition: &Command) -> bool {
        state.commands().contains(transition)
    }

    fn apply(mut state: State, transition: &Command) -> State {
        state.changes.clear();
        state.model.now += 1;
        match *transition {
            Command::Dispatch(n) => {
                state.accept(None, n);
                if n > 1 {
                    let parent = id_of(state.model.minted);
                    for _ in 0..n {
                        state.accept(Some(parent), 1);
                    }
                }
            }
            Command::Ready(id) => state.ready(id),
            Command::Init(id) => {
                // A steer told before the first init interrupts at it.
                if state.details[&id].owed > 1 {
                    state.changes.push((id, Change::Interrupt));
                }
                state.details_mut(id).initialized = true;
            }
            Command::Done(id, _) if state.details[&id].owed > 1 => {
                state.details_mut(id).owed -= 1;
            }
            Command::Done(id, false) => {
                state.end(id, Move::Complete, Change::Completed("done".to_owned()));
            }
            Command::Exit(id) if !open(state.row(id).status) => {}
            Command::Done(id, true) | Command::Exit(id) => {
                state.end(id, Move::Fail, Change::Failed);
            }
            Command::Steer(id) => state.steer(id),
            Command::Reroute(id) => state.reroute(id),
            Command::Cancel(id) => {
                state.end(id, Move::Cancel, Change::Cancelled(CancelSource::Hud));
            }
            Command::Restart => {
                let Expect::Ids(ids) = state.model.restart() else { panic!("interrupted jobs") };
                for id in ids {
                    state.changes.push((id, Change::Interrupted));
                    state.write(id);
                }
            }
        }
        state
    }
}

/// One addressed turn per run. Across a restart the clock and random stream can repeat,
/// but the driver's record of the IDs already used survives.
pub(super) struct Driver {
    core: Core,
    rng: CoreRng,
    seq: u64,
    turn: Option<TurnId>,
    ids: BTreeMap<JobId, JobId>,
    turns: BTreeMap<JobId, TurnId>,
    sessions: BTreeMap<JobId, WorkerSessionId>,
}

fn request() -> Input {
    Input::User(UserInput::Typed { text: Personal::new(REQUEST.to_owned()) })
}

impl Driver {
    fn call(&self, tool: &str, args: Value) -> Input {
        let turn = self.turn.expect("an addressed turn");
        Input::ToolCall(ToolCallRequest {
            caller: Caller::Shim { connection: 1, role: ShimRole::Brain },
            origin: CallOrigin::Brain { turn, authority: TurnAuthority::Addressed },
            tool: ToolName::new(tool).unwrap(),
            args: Untrusted::new(args),
            paths: Vec::new(),
            urls: Vec::new(),
            traceparent: None,
            tool_use_id: None,
        })
    }

    fn input(&mut self, cmd: Command) -> Input {
        match cmd {
            Command::Dispatch(n) => {
                let (hint, kind, ..) = TITLES[TITLE];
                self.call(
                    "jobs_dispatch",
                    json!({
                        "kind": kind, "task": "a task", "title_hint": hint, "fanout": n
                    }),
                )
            }
            Command::Steer(id) | Command::Reroute(id) => {
                let action = if matches!(cmd, Command::Steer(_)) {
                    json!({ "steer": { "text": STEER } })
                } else {
                    json!({ "reroute": { "depth": "deep" } })
                };
                self.call(
                    "jobs_control",
                    json!({ "job": { "id": self.ids[&id] }, "action": action }),
                )
            }
            Command::Cancel(id) => Input::User(UserInput::CancelJob(self.ids[&id])),
            Command::Ready(id) => {
                Input::Worker(self.sessions[&self.ids[&id]], WorkerEvent::Ready { pid: 42 })
            }
            Command::Init(id) => Input::Worker(
                self.sessions[&self.ids[&id]],
                WorkerEvent::Init {
                    session_id: id.to_string(),
                    model: "mid".to_owned(),
                    tools: vec![],
                    mcp_servers: vec![],
                    plugins: vec![],
                    capabilities: vec![],
                },
            ),
            Command::Done(id, is_error) => Input::Worker(
                self.sessions[&self.ids[&id]],
                WorkerEvent::TurnDone {
                    cost: Cost::default(),
                    is_error,
                    summary: Untrusted::new("done".to_owned()),
                },
            ),
            Command::Exit(id) => {
                Input::Worker(self.sessions[&self.ids[&id]], WorkerEvent::Exited { code: Some(1) })
            }
            Command::Restart => {
                let saved = self.core.snapshot();
                self.core = Core::new(CoreConfig::default(), ports(vec![]), Some(saved));
                self.rng = CoreRng::from_seed(3);
                self.seq = 0;
                self.turn = None;
                request()
            }
        }
    }

    fn step(&mut self, state: &State, body: Input) {
        self.seq += 1;
        let mono = MonoTime(self.seq * 1_000);
        let input = Envelope {
            seq: self.seq,
            at: WallTime(state.model.now),
            mono,
            ctx: TraceCtx::default(),
            body,
        };
        let mut effects = Vec::new();
        self.core.step(mono, &mut self.rng, input, &mut effects);
        for e in &effects {
            if let Effect::Brain(BrainCmd::Turn { turn, .. }) = &e.body {
                self.turn = Some(*turn);
            }
            if let Effect::Emit(BusEvent::JobAccepted { job, .. }) = &e.body {
                let id = id_of(u64::try_from(self.ids.len()).unwrap() + 1);
                assert!(!self.ids.values().any(|seen| seen == job), "reused job {job}");
                self.ids.insert(id, *job);
                self.turns.insert(id, self.turn.expect("an addressed turn"));
            }
            if let Effect::Worker(session, WorkerCmd::Start(spec)) = &e.body {
                assert_eq!(*session, spec.session, "session on Start");
                assert!(!self.sessions.values().any(|s| s == session), "reused session {session}");
                self.sessions.insert(e.ctx.job.expect("a worker's job"), *session);
            }
        }
        assert!(self.turn.is_some(), "the request reached the brain");
        let jobs: Vec<_> = effects.iter().filter(|e| e.ctx.job.is_some()).collect();
        assert_eq!(jobs.len(), state.changes.len(), "wanted {:?}, got {jobs:?}", state.changes);
        for ((id, want), got) in state.changes.iter().zip(jobs) {
            self.check(state, *id, want, got);
        }
    }

    fn expected(&self, state: &State, row: &ModelJob, focus: bool) -> Job {
        let details = &state.details[&row.id];
        let id = self.ids[&row.id];
        let parent = row.parent.map(|p| self.ids[&p]);
        let naming =
            Naming { name: row.name.clone(), slug: row.slug.clone(), ordinal: row.ordinal };
        let mut expected = job(id, naming, TITLE, 0, parent, row.created);
        expected.spec.authorized_by = self.turns[&row.id];
        expected.spec.fanout = details.fanout;
        expected.status = row.status;
        expected.updated = WallTime(details.updated);
        expected.focus = focus;
        if details.fanout == 1 {
            expected.session = Some(self.sessions[&id]);
        }
        if details.rerouted {
            expected.model = "strong".to_owned();
            expected.spec.depth = Depth::Deep;
            expected.override_words = Some(Personal::new(REQUEST.to_owned()));
        }
        expected
    }

    fn check(&self, state: &State, key: JobId, want: &Change, got: &Envelope<Effect>) {
        let id = self.ids[&key];
        assert_eq!(got.ctx.job, Some(id), "job of {want:?}");
        if let Effect::Worker(session, _) = &got.body {
            assert_eq!(*session, self.sessions[&id], "session of {want:?}");
        }
        let matches = match (want, &got.body) {
            (Change::Write(row, focus), Effect::Persist(Record::JobUpsert(actual))) => {
                assert_eq!(**actual, self.expected(state, row, *focus), "persisted row");
                true
            }
            (
                Change::Accepted,
                Effect::Emit(BusEvent::JobAccepted {
                    job, name, ordinal, kind, model, route, ..
                }),
            ) => {
                let row = self.expected(state, state.row(key), state.focus == Some(key));
                (*job, name, *ordinal, *kind, model, *route)
                    == (id, &row.name, row.ordinal, row.spec.kind, &row.model, row.route)
            }
            (Change::Started, Effect::Emit(BusEvent::JobStarted { job, warm: false }))
            | (Change::Failed, Effect::Emit(BusEvent::JobFailed { job, .. }))
            | (Change::Interrupted, Effect::Emit(BusEvent::JobInterrupted { job })) => *job == id,
            (
                Change::Completed(text),
                Effect::Emit(BusEvent::JobCompleted { job, summary, .. }),
            ) => *job == id && summary.get() == text,
            (Change::Cancelled(source), Effect::Emit(BusEvent::JobCancelled { job, by })) => {
                *job == id && by == source
            }
            (Change::Start, Effect::Worker(_, WorkerCmd::Start(_)))
            | (Change::Interrupt, Effect::Worker(_, WorkerCmd::Interrupt))
            | (Change::Cancel, Effect::Worker(_, WorkerCmd::Cancel)) => true,
            (Change::Prompt, Effect::Worker(_, WorkerCmd::Prompt { text })) => text == STEER,
            (Change::Bind(task), Effect::Worker(_, WorkerCmd::Bind(binding))) => {
                binding.job == id && &binding.task == task
            }
            _ => false,
        };
        assert!(matches, "wanted {want:?} for {id}, got {got:?}");
    }
}

impl StateMachineTest for Steps {
    type SystemUnderTest = Driver;
    type Reference = Self;

    fn init_test(ref_state: &State) -> Driver {
        let mut driver = Driver {
            core: Core::new(CoreConfig::default(), ports(vec![]), None),
            rng: CoreRng::from_seed(3),
            seq: 0,
            turn: None,
            ids: BTreeMap::new(),
            turns: BTreeMap::new(),
            sessions: BTreeMap::new(),
        };
        driver.step(ref_state, request());
        driver
    }

    fn apply(mut state: Driver, ref_state: &State, transition: Command) -> Driver {
        let input = state.input(transition);
        state.step(ref_state, input);
        state
    }

    fn check_invariants(state: &Driver, ref_state: &State) {
        let rows = state.core.snapshot().jobs;
        assert_eq!(rows.len(), ref_state.model.jobs.len(), "kept jobs");
        for (got, row) in rows.iter().zip(&ref_state.model.jobs) {
            let expected = state.expected(ref_state, row, ref_state.focus == Some(row.id));
            assert_eq!(*got, expected, "snapshot in accept order");
        }
    }
}

#[test]
fn a_restored_job_keeps_its_slug_after_eviction() {
    use Command::{Cancel, Dispatch, Restart};

    let mut commands = vec![Dispatch(1), Restart];
    // Each fan-out takes nine rows. The fourth displaces the interrupted parser job.
    for group in 0..4 {
        commands.extend([Dispatch(8), Cancel(id_of(2 + group * 9))]);
    }
    commands.push(Dispatch(1));
    let mut state = State::default();
    let mut driver = Steps::init_test(&state);
    for cmd in commands {
        state = <Steps as ReferenceStateMachine>::apply(state, &cmd);
        driver = <Steps as StateMachineTest>::apply(driver, &state, cmd);
        Steps::check_invariants(&driver, &state);
    }
    assert!(!state.model.jobs.iter().any(|job| job.id == id_of(1)), "first row evicted");
    assert_eq!(state.row(id_of(state.model.minted)).slug, "parser-fix-6", "five slugs taken");
}
