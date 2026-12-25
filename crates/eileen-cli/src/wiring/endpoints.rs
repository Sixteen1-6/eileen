//! The harness's `SessionEndpoints` over the runtime's session registry (BUILD.md sections 2.12
//! and 3.3.15): only the composition root sees both crates.
//!
//! - **Grounds.** A session registers with what the harness built for it (its folder,
//!   environment, job folders, git directories and snapshot) and what the run shares: Eileen's
//!   data folder and the run-wide lists of [`RunWide`], read once at start, whose form says how
//!   the session's paths are read. In Windows' form the environment's names are kept in ASCII
//!   upper case, and the harness gives each name once; in Linux's they keep their case, since
//!   two names may differ in it alone.
//! - **Final paths.** In Linux's form a job's own folders register as their final paths, read
//!   once here through the probe the servers place paths with, since a file's class compares
//!   its final path with them ([`RunWide::place_job`]). Each read has a deadline
//!   ([`AT_START`]), and one past it leaves its folder as written, which only makes the job's
//!   calls stricter. So `open` can block its caller for that long for each folder outside
//!   Eileen's data folder: none in S1, whose jobs work inside it. Whoever gives a job a folder
//!   of the user's moves the call to the blocking pool first, since the harness makes it on a
//!   runtime thread.
//! - **All or nothing.** The registry mints both tokens and registers them under one lock, so
//!   a refused `open` holds nothing; each refusal maps to the harness's own error.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::{HookEndpoint, ShimEndpoint};
use eileen_contracts::ids::WorkerSessionId;
use eileen_harness::{EndpointError, SessionEndpoints, SessionGrounds};
use eileen_runtime::paths::place::Grounds;
use eileen_runtime::paths::wide::{AT_START, RunWide};
use eileen_runtime::paths::{PathForm, PathProbe, PathScope};
use eileen_runtime::sessions::{OpenError, Sessions};

/// The run's one registry of sessions, with the probe its servers place their paths through.
#[derive(Clone)]
pub struct Registry {
    /// The registry.
    pub sessions: Sessions,
    /// The probe, which reads the folders a session's paths are placed against too.
    pub probe: Arc<dyn PathProbe>,
}

impl fmt::Debug for Registry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Registry").field("sessions", &self.sessions).finish_non_exhaustive()
    }
}

/// Every Claude session's endpoints, from the run's one registry.
#[derive(Debug)]
pub struct Endpoints {
    registry: Registry,
    data_dir: String,
    wide: RunWide,
}

impl Endpoints {
    /// Endpoints from `registry`, whose sessions' paths are placed with Eileen's data folder
    /// `data_dir` (a full path) and the run-wide lists `wide`.
    #[must_use]
    pub const fn new(registry: Registry, data_dir: String, wide: RunWide) -> Self {
        Self { registry, data_dir, wide }
    }

    /// What `grounds` and the run give the registry to place this session's paths against.
    fn grounds(&self, grounds: &SessionGrounds) -> Grounds {
        let form = self.wide.form;
        let name = |name: &String| match form {
            PathForm::Windows => name.to_ascii_uppercase(),
            PathForm::Linux => name.clone(),
        };
        let env: BTreeMap<String, String> =
            grounds.env.iter().map(|(var, value)| (name(var), value.clone())).collect();
        let job = PathScope {
            job_folders: grounds.job_folders.clone(),
            job_temp: grounds.job_temp.clone(),
            git_dirs: grounds.git_dirs.clone(),
            snapshot: grounds.snapshot.clone(),
            data_dirs: vec![self.data_dir.clone()],
            ..PathScope::default()
        };
        let job = self.wide.place_job(job, &*self.registry.probe, AT_START);
        Grounds { form, cwd: grounds.cwd.clone(), env, scope: self.wide.clone().into_scope(job) }
    }
}

impl SessionEndpoints for Endpoints {
    fn open(
        &self,
        session: WorkerSessionId,
        role: ShimRole,
        grounds: &SessionGrounds,
    ) -> Result<(HookEndpoint, ShimEndpoint), EndpointError> {
        let opened = self.registry.sessions.open(session, role, self.grounds(grounds));
        opened.map_err(|error| match error {
            OpenError::Role => EndpointError::Role,
            OpenError::AlreadyOpen => EndpointError::AlreadyOpen,
            OpenError::Random => EndpointError::Random,
        })
    }

    fn close(&self, session: WorkerSessionId) {
        self.registry.sessions.close(session);
    }

    fn let_through(&self, session: WorkerSessionId, call: &str) -> bool {
        self.registry.sessions.let_through(session, call)
    }
}

#[cfg(test)]
mod tests;
