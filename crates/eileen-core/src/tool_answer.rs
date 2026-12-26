//! What the core answers a tool call of the brain's with: the one sentence of most results, and what
//! it did, for Eileen to tell if the brain says nothing itself.

use eileen_contracts::core_io::{Content, ToolResult};
use eileen_contracts::ids::{JobId, Untrusted};
use eileen_contracts::jobs::{Job, JobKind, JobStatus};

use crate::{Core, announce, lifecycle};

/// What the brain is told of a job that waits for the user's yes to paid credits.
pub(crate) const WAITS: &str = "The plan's limit is used up, so it waits: going on would cost paid \
                                usage credits. I ask the user about that myself after your answer.";

/// A request of the brain's that was done.
pub(crate) struct Done {
    pub(crate) result: ToolResult,
    /// `None` for what the user is not told.
    pub(crate) did: Option<Did>,
}

/// What the brain did in a turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Did {
    /// It started this job, which can have ended by the time that Eileen tells of it.
    Started(JobId),
    /// It changed a job, as this sentence says.
    Changed(String),
}

impl Done {
    /// It changed a job, and its result is the sentence that says so.
    pub(crate) fn changed(said: String) -> Self {
        Self { result: text_result(said.clone(), false, None), did: Some(Did::Changed(said)) }
    }
}

/// A result holding one sentence.
pub(crate) fn text_result(
    text: String,
    is_error: bool,
    output: Option<serde_json::Value>,
) -> ToolResult {
    ToolResult {
        content: vec![Content::Text(Untrusted::new(text))],
        is_error,
        verification: None,
        output: output.map(Untrusted::new),
        duration_ms: 0,
        rung: None,
    }
}

/// A refusal holding one sentence.
pub(crate) fn refusal(text: &str) -> ToolResult {
    text_result(text.to_owned(), true, None)
}

/// What starts with `job`, as Eileen says it: the job, or a fan-out's workers and what they are on.
pub(crate) fn what_starts(job: &Job) -> String {
    if job.spec.fanout <= 1 {
        return job.name.clone();
    }
    let count = lifecycle::ORDINALS.get(usize::from(job.spec.fanout).saturating_sub(1));
    let count = count.copied().unwrap_or("several");
    format!("{count} {} workers on {}", job.route.display_name(), job.name)
}

/// What Eileen says of a job that waits for the user's yes to paid credits, before she asks.
pub(crate) fn ready_to_start(job: &Job) -> String {
    format!("{} is ready to start.", announce::capitalised(&job.name))
}

/// What Eileen says of a job the brain started without a word about it, by what became of the job
/// since. A deep answer that found something took the reply's place, so one that is completed here
/// found nothing. How any other job ended is announced after this.
fn started_since(job: &Job) -> String {
    match job.status {
        JobStatus::Cancelled => format!("Cancelled {}.", job.name),
        JobStatus::Completed if job.spec.kind == JobKind::DeepAnswer => {
            announce::nothing_found(&job.name)
        }
        JobStatus::Queued
        | JobStatus::Running
        | JobStatus::Blocked
        | JobStatus::AwaitingApproval
        | JobStatus::Completed
        | JobStatus::Failed
        | JobStatus::Interrupted => format!("Started {}.", what_starts(job)),
    }
}

impl Core {
    /// What Eileen says of all that the brain `did` in a turn. A job it started that was cancelled
    /// since goes without saying, unless that is all there is to say.
    pub(crate) fn what_was_done(&self, did: &[Did]) -> Vec<String> {
        let (mut told, mut cancelled) = (Vec::new(), Vec::new());
        for did in did {
            match did {
                Did::Changed(said) => told.push(said.clone()),
                Did::Started(id) => {
                    let Some(job) = self.jobs.registry.get(*id) else { continue };
                    let gone = job.status == JobStatus::Cancelled;
                    let list = if gone { &mut cancelled } else { &mut told };
                    let waits = self.job_waits(*id);
                    list.push(if waits { ready_to_start(job) } else { started_since(job) });
                }
            }
        }
        if told.is_empty() { cancelled } else { told }
    }
}
