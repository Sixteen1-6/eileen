//! The reference model of jobs through `Core::step`: what each command must cause, written
//! from BUILD.md section 2.5 and the decisions in `docs/wp/WP1-core.md`, apart from the core's
//! code. It holds what the user could tell from outside: each job's state, name, ordinal and
//! parent, which job has the focus, which sessions run and how many turns each owes, what the
//! user told each worker, and how each fan-out's children ended.

use std::collections::BTreeMap;

use eileen_contracts::bus::CancelSource;
use eileen_contracts::jobs::{JobKind, JobStatus};
use eileen_core::lifecycle::KEPT;

use super::super::{AGENTS, Move, TITLES, edge, open};

/// The most worker sessions the core runs at once (the crate doc's invariant).
const LIVE_MAX: usize = 16;

/// The most turns a worker may owe, its task's included, before a steer is refused.
const OWED_MAX: u8 = 8;

/// How many workers a dispatch asks for: mostly one, sometimes a fan-out, now and then eight,
/// so sequences reach the bounds on live sessions and kept jobs.
pub(super) const FANOUTS: [u8; 6] = [1, 1, 1, 2, 3, 8];

/// What the user tells a worker.
pub(super) const WORDS: [&str; 3] =
    ["only look at the parser", "skip the slow tests", "use the staging data"];

/// The task of a job with this name.
pub(super) fn task_of(name: &str) -> String {
    format!("do {name}")
}

/// The sub-task of a split fan-out's agent `k`.
pub(super) fn subtask_of(name: &str, k: u8) -> String {
    format!("part {k} of {name}")
}

/// `old` and then `new`, on a line of its own.
fn joined(old: &str, new: &str) -> String {
    if old.is_empty() { new.to_owned() } else { format!("{old}\n{new}") }
}

/// The job a `jobs_control` call names: one by the number it was accepted as, or "it".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Id(usize),
    It,
}

/// One command of a random sequence. Jobs are numbered in the order they were accepted.
#[derive(Debug, Clone)]
pub(super) enum Op {
    Dispatch { title: usize, fanout: u8, split: bool },
    Ready(usize),
    TurnDone { job: usize, is_error: bool },
    Exited(usize),
    Steer { target: Target, words: usize },
    Reroute(Target),
    Follow(Target),
    Cancel(Target),
    HudCancel(usize),
    Restart,
}

/// A `Job*` bus event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ev {
    Accepted { job: usize, name: String, ordinal: Option<u8>, kind: JobKind },
    Started(usize),
    Completed(usize),
    Failed(usize),
    Cancelled(usize, CancelSource),
    Interrupted(usize),
}

/// A command to a job's worker session. The model gives a bind its task and what the user
/// added before it apart; the core's has them in one text, with `added` empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Sent {
    Start(usize),
    Bind { job: usize, task: String, added: String },
    Interrupt(usize),
    Prompt(usize, String),
    Cancel(usize),
}

/// What a command causes: whether its tool call, if it made one, was refused, the bus events
/// and the worker commands, each in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Outcome {
    pub(super) refused: Option<bool>,
    pub(super) events: Vec<Ev>,
    pub(super) sent: Vec<Sent>,
}

/// How a job ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    Completed,
    Failed,
    Cancelled(CancelSource),
}

/// A job as the model sees it.
#[derive(Debug, Clone)]
pub(super) struct MJob {
    pub(super) n: usize,
    pub(super) name: String,
    pub(super) ordinal: Option<u8>,
    pub(super) parent: Option<usize>,
    pub(super) kind: JobKind,
    task: String,
    pub(super) status: JobStatus,
    /// Whether a worker session runs it; a fan-out's parent has none.
    pub(super) worker: bool,
    /// Whether that session runs now: started by this core and not ended.
    pub(super) live: bool,
    bound: bool,
    /// The worker turns still to end: the bound task's and one per steer since.
    owed: u8,
    /// What the user added before the session was ready, which goes with the task.
    waiting: String,
    /// Everything the user told this worker, which a job that replaces it is given.
    told: String,
}

/// What a new job is called and does.
#[derive(Debug, Clone)]
struct Naming {
    name: String,
    ordinal: Option<u8>,
    parent: Option<usize>,
    kind: JobKind,
    task: String,
}

/// How a fan-out's children have ended so far.
#[derive(Debug, Clone, Copy, Default)]
struct Tally {
    accepted: usize,
    completed: usize,
    cancelled: usize,
    failed: usize,
    last_cancel: Option<CancelSource>,
}

impl Tally {
    const fn ended(&self) -> usize {
        self.completed + self.cancelled + self.failed
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Model {
    /// The jobs kept, in accept order.
    pub(super) jobs: Vec<MJob>,
    /// How many jobs were ever accepted.
    pub(super) ever: usize,
    pub(super) focus: Option<usize>,
    tallies: BTreeMap<usize, Tally>,
    pub(super) expect: Outcome,
}

impl Model {
    fn get(&self, n: usize) -> Option<&MJob> {
        self.jobs.iter().find(|job| job.n == n)
    }

    fn get_mut(&mut self, n: usize) -> Option<&mut MJob> {
        self.jobs.iter_mut().find(|job| job.n == n)
    }

    fn is_open(&self, n: usize) -> bool {
        self.get(n).is_some_and(|job| open(job.status))
    }

    fn open_count(&self) -> usize {
        self.jobs.iter().filter(|job| open(job.status)).count()
    }

    /// The job a `jobs_control` call names: an unfinished job by its id; for "it", with
    /// nothing announced, the focus job and then the newest job outside a fan-out.
    fn pick(&self, target: Target) -> Option<usize> {
        match target {
            Target::Id(n) => self.is_open(n).then_some(n),
            Target::It => self.focus.filter(|n| self.is_open(*n)).or_else(|| self.newest()),
        }
    }

    /// The newest unfinished job outside a fan-out.
    fn newest(&self) -> Option<usize> {
        let top = |job: &&MJob| open(job.status) && job.parent.is_none();
        self.jobs.iter().rev().find(top).map(|job| job.n)
    }

    /// A new job, `queued`: the oldest finished job goes when 32 are kept, a child counts in
    /// its fan-out's tally, and a worker's cold session starts.
    fn accept(&mut self, naming: Naming, worker: bool) -> usize {
        let n = self.ever;
        self.ever += 1;
        if self.jobs.len() >= KEPT
            && let Some(oldest) = self.jobs.iter().position(|job| !open(job.status))
        {
            self.jobs.remove(oldest);
        }
        let Naming { name, ordinal, parent, kind, task } = naming;
        if let Some(parent) = parent {
            self.tallies.entry(parent).or_default().accepted += 1;
        }
        self.expect.events.push(Ev::Accepted { job: n, name: name.clone(), ordinal, kind });
        if worker {
            self.expect.sent.push(Sent::Start(n));
        }
        self.jobs.push(MJob {
            n,
            name,
            ordinal,
            parent,
            kind,
            task,
            status: JobStatus::Queued,
            worker,
            live: worker,
            bound: false,
            owed: 0,
            waiting: String::new(),
            told: String::new(),
        });
        n
    }

    /// The job `n` takes its last step, if the graph lets it: its event, its session's end,
    /// and its place in its fan-out's tally. Whether it ended.
    fn end(&mut self, n: usize, how: How) -> bool {
        let (mv, event) = match how {
            How::Completed => (Move::Complete, Ev::Completed(n)),
            How::Failed => (Move::Fail, Ev::Failed(n)),
            How::Cancelled(by) => (Move::Cancel, Ev::Cancelled(n, by)),
        };
        let Some(job) = self.jobs.iter_mut().find(|job| job.n == n) else { return false };
        let Some(to) = edge(job.status, mv) else { return false };
        job.status = to;
        let was_live = std::mem::take(&mut job.live);
        let parent = job.parent;
        self.expect.events.push(event);
        if was_live {
            self.expect.sent.push(Sent::Cancel(n));
        }
        if let Some(parent) = parent {
            let tally = self.tallies.entry(parent).or_default();
            match how {
                How::Completed => tally.completed += 1,
                How::Failed => tally.failed += 1,
                How::Cancelled(by) => {
                    tally.cancelled += 1;
                    tally.last_cancel = Some(by);
                }
            }
        }
        self.tallies.remove(&n);
        true
    }

    /// The job `n` ends; its fan-out ends with it when it was the last child running, completed
    /// when any child completed, cancelled by whoever cancelled the last child when the user
    /// cancelled them all, and failed otherwise; and the focus moves off a finished job.
    fn end_job(&mut self, n: usize, how: How) {
        let parent = self.get(n).and_then(|job| job.parent);
        if !self.end(n, how) {
            return;
        }
        let tally = parent.and_then(|parent| self.tallies.get(&parent).copied());
        if let (Some(parent), Some(tally)) = (parent, tally)
            && tally.ended() >= tally.accepted
        {
            let how = if tally.completed > 0 {
                How::Completed
            } else if tally.cancelled == tally.ended() {
                How::Cancelled(tally.last_cancel.unwrap_or(CancelSource::Voice))
            } else {
                How::Failed
            };
            self.end(parent, how);
        }
        self.refocus();
    }

    /// A finished job gives the focus up to the newest unfinished job outside a fan-out.
    fn refocus(&mut self) {
        if self.focus.is_none_or(|n| !self.is_open(n)) {
            self.focus = self.newest();
        }
    }

    /// The user cancels the job `n`: a fan-out's unfinished children first, by their parent.
    fn cancel(&mut self, n: usize, by: CancelSource) {
        let children: Vec<usize> = self
            .jobs
            .iter()
            .filter(|job| job.parent == Some(n) && open(job.status))
            .map(|job| job.n)
            .collect();
        for child in children {
            self.end(child, How::Cancelled(CancelSource::Parent));
        }
        self.end_job(n, How::Cancelled(by));
    }

    /// `jobs_dispatch`: refused past 16 live sessions or 32 unfinished jobs; else one job, or a
    /// fan-out's parent and its agents, and the new job or the parent takes the focus.
    fn dispatch(&mut self, title: usize, fanout: u8, split: bool) -> bool {
        let workers = usize::from(fanout);
        let room = if fanout > 1 { workers + 1 } else { 1 };
        let live = self.jobs.iter().filter(|job| job.live).count();
        if live + workers > LIVE_MAX || self.open_count() + room > KEPT {
            return false;
        }
        let (_, kind, name, _) = TITLES[title];
        let top = Naming {
            name: name.to_owned(),
            ordinal: None,
            parent: None,
            kind,
            task: task_of(name),
        };
        if fanout == 1 {
            self.focus = Some(self.accept(top, true));
            return true;
        }
        let parent = self.accept(top, false);
        self.focus = Some(parent);
        for k in 1..=fanout {
            let task = if split { subtask_of(name, k) } else { task_of(name) };
            let name = AGENTS[usize::from(k) - 1].to_owned();
            let child = Naming { name, ordinal: Some(k), parent: Some(parent), kind, task };
            self.accept(child, true);
        }
        true
    }

    /// The session of `n` is ready: it gets its job, with what the user added meanwhile, the
    /// job runs, and its fan-out runs with its first agent.
    fn ready(&mut self, n: usize) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.n == n && job.live && !job.bound)
        else {
            return;
        };
        let Some(to) = edge(job.status, Move::Start) else { return };
        job.status = to;
        job.bound = true;
        job.owed = 1;
        let added = std::mem::take(&mut job.waiting);
        let parent = job.parent;
        self.expect.sent.push(Sent::Bind { job: n, task: job.task.clone(), added });
        self.expect.events.push(Ev::Started(n));
        if let Some(of) = self.jobs.iter_mut().find(|job| Some(job.n) == parent)
            && let Some(to) = edge(of.status, Move::Start)
        {
            of.status = to;
            self.expect.events.push(Ev::Started(of.n));
        }
    }

    /// A worker turn of `n` ended: the job ends with the last turn it owes, completed when it
    /// had its task and the turn did not fail.
    fn turn_done(&mut self, n: usize, is_error: bool) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.n == n && job.live) else { return };
        if job.bound && job.owed > 1 {
            job.owed -= 1;
            return;
        }
        let how = if job.bound && !is_error { How::Completed } else { How::Failed };
        self.end_job(n, how);
    }

    /// A steer: each worker of the job, or of the fan-out, that owes fewer than eight turns is
    /// told, at once when it has its task and with the task otherwise; the job takes the focus.
    fn steer(&mut self, n: usize, words: &str) -> bool {
        let runs = |job: &&MJob| job.live && (job.n == n || job.parent == Some(n));
        let workers: Vec<usize> = self.jobs.iter().filter(runs).map(|job| job.n).collect();
        let mut prompts = Vec::new();
        let mut told = false;
        for worker in workers {
            let Some(job) = self.get_mut(worker) else { continue };
            if job.bound && job.owed >= OWED_MAX {
                continue;
            }
            if job.bound {
                job.owed += 1;
                prompts.push(worker);
            } else {
                job.waiting = joined(&job.waiting, words);
            }
            job.told = joined(&job.told, words);
            told = true;
        }
        if !told {
            return false;
        }
        for worker in prompts {
            self.expect.sent.push(Sent::Interrupt(worker));
            self.expect.sent.push(Sent::Prompt(worker, words.to_owned()));
        }
        self.focus = Some(n);
        true
    }

    /// A reroute of a job a worker runs: the old session ends, a job with the same name,
    /// ordinal, parent and task starts, given what the user told the old worker, and takes the
    /// focus, and then the old job is cancelled.
    fn reroute(&mut self, n: usize) -> bool {
        let Some(old) = self.get(n).filter(|job| job.live).cloned() else { return false };
        if self.open_count() >= KEPT {
            return false;
        }
        self.expect.sent.push(Sent::Cancel(n));
        if let Some(job) = self.get_mut(n) {
            job.live = false;
        }
        let MJob { name, ordinal, parent, kind, task, told, .. } = old;
        let new = self.accept(Naming { name, ordinal, parent, kind, task }, true);
        if let Some(job) = self.get_mut(new) {
            job.waiting.clone_from(&told);
            job.told = told;
        }
        self.focus = Some(new);
        self.cancel(n, CancelSource::Voice);
        true
    }

    /// No worker outlives the core: every unfinished job is interrupted.
    fn restart(&mut self) {
        for job in &mut self.jobs {
            if let Some(to) = edge(job.status, Move::Interrupt) {
                job.status = to;
                job.live = false;
                self.expect.events.push(Ev::Interrupted(job.n));
            }
        }
        self.focus = None;
        self.tallies.clear();
    }

    /// A `jobs_control` call: whether it did what it asked.
    fn control(&mut self, target: Target, action: &Op) -> bool {
        let Some(n) = self.pick(target) else { return false };
        match action {
            Op::Steer { words, .. } => self.steer(n, WORDS[*words]),
            Op::Reroute(_) => self.reroute(n),
            Op::Follow(_) => {
                self.focus = Some(n);
                true
            }
            Op::Cancel(_) => {
                self.cancel(n, CancelSource::Voice);
                true
            }
            Op::Dispatch { .. }
            | Op::Ready(_)
            | Op::TurnDone { .. }
            | Op::Exited(_)
            | Op::HudCancel(_)
            | Op::Restart => false,
        }
    }

    pub(super) fn take(&mut self, op: &Op) {
        self.expect = Outcome::default();
        match op {
            Op::Dispatch { title, fanout, split } => {
                self.expect.refused = Some(!self.dispatch(*title, *fanout, *split));
            }
            Op::Ready(n) => self.ready(*n),
            Op::TurnDone { job, is_error } => self.turn_done(*job, *is_error),
            Op::Exited(n) => {
                if self.get(*n).is_some_and(|job| job.live) {
                    self.end_job(*n, How::Failed);
                }
            }
            Op::Steer { target, .. }
            | Op::Reroute(target)
            | Op::Follow(target)
            | Op::Cancel(target) => {
                self.expect.refused = Some(!self.control(*target, op));
            }
            Op::HudCancel(n) => self.cancel(*n, CancelSource::Hud),
            Op::Restart => self.restart(),
        }
    }
}
