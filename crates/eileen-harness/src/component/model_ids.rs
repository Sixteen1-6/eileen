//! The full id of the model each session the component starts names (section 2.3, decision
//! D53): a full id as it is, or a name from `routing.models` through its alias, resolved under
//! the installed CLI the first time a session needs it and kept for the run.
//!
//! - **At a session's start, not at Eileen's.** The resolution waits on the CLI, so it runs in
//!   the task of the session that first needs it, which a stop or a cancel still ends; Eileen
//!   itself starts at once, and its safety and local commands never wait on a model. Prior art:
//!   Codex's models manager (`openai/codex`, `codex-rs/models-manager/src/manager.rs`)
//!   initializes its catalog when a session needs it and serializes refreshes behind one lock.
//! - **One resolution at a time, and only for what is needed.** Sessions starting together wait
//!   on one lock, so the CLI is asked once for all of them, and a session asks only for its own
//!   alias (the model list fills the others at no cost), so an alias that fails never blocks
//!   another. A session waits for that lock no longer than for a probe, since each before it can
//!   take that long when the CLI hangs. A name already resolved is read under a short lock of its
//!   own and never waits on a resolution under way.
//! - **Kept for the run.** What each resolution finds is added to what the run knows, never put
//!   in its place, and the file under a known CLI version keeps it for the next run.
//! - **What failed is asked again.** An alias that could not be resolved is asked for again at
//!   the next session's start, so a CLI the user signs in to or updates meanwhile is picked up.

use std::sync::{Mutex, PoisonError};

use eileen_contracts::harness::ResolvedModels;
use tokio::time::timeout;

use crate::HarnessConfig;
use crate::models::{ModelError, full_id, is_full_id, resolve};

/// What the component resolved so far, and the lock one resolution at a time holds.
#[derive(Debug)]
pub(super) struct ModelIds {
    cfg: HarnessConfig,
    known: Mutex<ResolvedModels>,
    resolving: tokio::sync::Mutex<()>,
}

impl ModelIds {
    /// Nothing resolved yet, for sessions started with `cfg`.
    pub(super) fn new(cfg: &HarnessConfig) -> Self {
        Self {
            cfg: cfg.clone(),
            known: Mutex::new(ResolvedModels::default()),
            resolving: tokio::sync::Mutex::new(()),
        }
    }

    /// The full id `model` names, resolving its alias under the installed CLI when it is not
    /// resolved yet.
    ///
    /// # Errors
    ///
    /// What [`full_id`] refuses, or the [`ModelError`] that left its alias unresolved, which is
    /// [`ModelError::Deadline`] too when other sessions' resolutions took that long.
    pub(super) async fn full_id(&self, model: &str) -> Result<String, ModelError> {
        if is_full_id(model) {
            return Ok(model.to_owned());
        }
        match self.known_id(model) {
            Err(ModelError::Unresolved) => {}
            known @ (Ok(_) | Err(_)) => return known,
        }
        let deadline = self.cfg.init_deadline;
        let late = ModelError::Deadline { secs: deadline.as_secs() };
        let _turn = timeout(deadline, self.resolving.lock()).await.map_err(|_| late)?;
        // Another session may have resolved it while this one waited.
        let known = match self.known_id(model) {
            Err(ModelError::Unresolved) => self.known().clone(),
            known @ (Ok(_) | Err(_)) => return known,
        };
        let alias = self.cfg.models.get(model).map(String::as_str);
        let resolution =
            resolve(&self.cfg, &self.cfg.models, self.cfg.claude_version, &known, alias).await;
        self.known().models.extend(resolution.models.models);
        match self.known_id(model) {
            Err(ModelError::Unresolved) => Err(resolution.error.unwrap_or(ModelError::Unresolved)),
            found @ (Ok(_) | Err(_)) => found,
        }
    }

    /// The full id `model` names from what the run has resolved, without waiting.
    fn known_id(&self, model: &str) -> Result<String, ModelError> {
        full_id(model, &self.cfg.models, &self.known())
    }

    fn known(&self) -> std::sync::MutexGuard<'_, ResolvedModels> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
