//! The harness's `SessionEndpoints` over the runtime's session registry (BUILD.md sections 2.12
//! and 3.3.15): only the composition root sees both crates.
//!
//! - **Grounds.** A session registers with what the harness built for it (its folder,
//!   environment, job folders, git directories and snapshot) and what the run shares: Eileen's
//!   data folder and the run-wide lists of [`RunWide`], read once at start. The environment's
//!   names are kept in ASCII upper case, as the registry places paths with them. On Windows
//!   the harness gives each name once; elsewhere two names may differ only in case, and the
//!   later one wins, which places nothing until WP10 gives Linux a probe.
//! - **All or nothing.** The registry mints both tokens and registers them under one lock, so
//!   a refused `open` holds nothing; each refusal maps to the harness's own error.

use std::collections::BTreeMap;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::{HookEndpoint, ShimEndpoint};
use eileen_contracts::ids::WorkerSessionId;
use eileen_harness::{EndpointError, SessionEndpoints, SessionGrounds};
use eileen_runtime::paths::PathScope;
use eileen_runtime::paths::place::Grounds;
use eileen_runtime::paths::wide::RunWide;
use eileen_runtime::sessions::{OpenError, Sessions};

/// Every Claude session's endpoints, from the run's one registry.
#[derive(Debug)]
pub struct Endpoints {
    sessions: Sessions,
    data_dir: String,
    wide: RunWide,
}

impl Endpoints {
    /// Endpoints from `sessions`, whose sessions' paths are placed with Eileen's data folder
    /// `data_dir` (a full path) and the run-wide lists `wide`.
    #[must_use]
    pub const fn new(sessions: Sessions, data_dir: String, wide: RunWide) -> Self {
        Self { sessions, data_dir, wide }
    }

    /// What `grounds` and the run give the registry to place this session's paths against.
    fn grounds(&self, grounds: &SessionGrounds) -> Grounds {
        let env: BTreeMap<String, String> = grounds
            .env
            .iter()
            .map(|(name, value)| (name.to_ascii_uppercase(), value.clone()))
            .collect();
        let job = PathScope {
            job_folders: grounds.job_folders.clone(),
            job_temp: grounds.job_temp.clone(),
            git_dirs: grounds.git_dirs.clone(),
            snapshot: grounds.snapshot.clone(),
            data_dirs: vec![self.data_dir.clone()],
            ..PathScope::default()
        };
        Grounds { cwd: grounds.cwd.clone(), env, scope: self.wide.clone().into_scope(job) }
    }
}

impl SessionEndpoints for Endpoints {
    fn open(
        &self,
        session: WorkerSessionId,
        role: ShimRole,
        grounds: &SessionGrounds,
    ) -> Result<(HookEndpoint, ShimEndpoint), EndpointError> {
        self.sessions.open(session, role, self.grounds(grounds)).map_err(|error| match error {
            OpenError::Role => EndpointError::Role,
            OpenError::AlreadyOpen => EndpointError::AlreadyOpen,
            OpenError::Random => EndpointError::Random,
        })
    }

    fn close(&self, session: WorkerSessionId) {
        self.sessions.close(session);
    }
}

#[cfg(test)]
mod tests;
