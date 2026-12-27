//! Where a worker works (BUILD.md sections 2.5 and 2.15), as its session's `SessionSpec.cwd` says
//! it: a relative path, since the core knows no folder of this computer and no home may reach its
//! effects. `eileen-harness` finds the folder each one means (its `job_folders`).
//!
//! - A general job's files are the user's, so it gets a folder of its own in the jobs folder,
//!   named for the day and a few words of its task: `jobs/<session>/2026-12-23-hello-txt`. The
//!   words are the job's slug, never the model's own text: lower-case ASCII letters, digits and
//!   hyphens, at most [`SLUG_MAX`](crate::lifecycle::SLUG_MAX) of them before a number, and a
//!   plain word when the title leaves none. The day stands first, so the name is none that
//!   Windows reserves and none that starts with a dot.
//! - The name is a wish, since only the harness sees which are taken. So the path says whose the
//!   folder is too, by the first session that worked in it, and a job that takes the place of
//!   another (a reroute) says the same and goes on in that folder.
//! - Any other worker has its session's own folder in Eileen's data folder, `run/<session>/cwd`.

use std::fmt;

use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::jobs::{Job, JobKind};

use crate::clock::{LocalTime, local_day};

/// The folder a worker works in. Its [`Display`](fmt::Display) is what `SessionSpec.cwd` holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkFolder {
    /// A session's own in Eileen's data folder.
    Session(WorkerSessionId),
    /// A general job's own in the user's jobs folder.
    Job {
        /// The first session that worked in it, which no other job's folder has.
        session: WorkerSessionId,
        /// The name it gets there, with a number added when another folder has it.
        name: String,
    },
}

impl WorkFolder {
    /// The folder of the new `job`, whose session is `session`. Its day is the one the user's own
    /// calendar shows when the job is accepted.
    pub(crate) fn of(job: &Job, session: WorkerSessionId, local: &LocalTime) -> Self {
        if job.spec.kind != JobKind::General {
            return Self::Session(session);
        }
        let name = format!("{}-{}", local_day(job.created, local), job.slug);
        Self::Job { session, name }
    }
}

impl fmt::Display for WorkFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Session(session) => write!(f, "run/{session}/cwd"),
            Self::Job { session, name } => write!(f, "jobs/{session}/{name}"),
        }
    }
}
