//! The full id of the model each session the component starts names (section 2.3, decision
//! D53): a full id as it is, or a name from `routing.models` through its alias, resolved under
//! the installed CLI the first time a session needs it and kept for the run.
//!
//! - **At a session's start, not at Eileen's.** The resolution waits on the CLI, so it runs in
//!   the task of the session that first needs it, which a stop or a cancel still ends; Eileen
//!   itself starts at once, and its safety and local commands never wait on a model. Prior art:
//!   Codex's models manager (`openai/codex`, `codex-rs/models-manager/src/manager.rs`)
//!   initializes its catalog when a session needs it and serializes refreshes behind one lock.
//! - **One resolution at a time.** Sessions starting together wait on one lock, so the CLI is
//!   probed once for all of them.
//! - **What failed is asked again.** An alias that could not be resolved is probed again at the
//!   next session's start, so a CLI the user signs in to or updates meanwhile is picked up.

use eileen_contracts::harness::ResolvedModels;
use tokio::sync::Mutex;

use crate::HarnessConfig;
use crate::models::{ModelError, full_id, is_full_id, resolve};

/// What the component resolved so far, behind the one lock.
#[derive(Debug)]
pub(super) struct ModelIds {
    cfg: HarnessConfig,
    resolved: Mutex<ResolvedModels>,
}

impl ModelIds {
    /// Nothing resolved yet, for sessions started with `cfg`.
    pub(super) fn new(cfg: &HarnessConfig) -> Self {
        Self { cfg: cfg.clone(), resolved: Mutex::new(ResolvedModels::default()) }
    }

    /// The full id `model` names, resolving the config's aliases under the installed CLI when
    /// it names one not resolved yet.
    ///
    /// # Errors
    ///
    /// What [`full_id`] refuses, or the [`ModelError`] that stopped the resolution.
    pub(super) async fn full_id(&self, model: &str) -> Result<String, ModelError> {
        if is_full_id(model) {
            return Ok(model.to_owned());
        }
        let mut resolved = self.resolved.lock().await;
        match full_id(model, &self.cfg.models, &resolved) {
            Err(ModelError::Unresolved) => {}
            known @ (Ok(_) | Err(_)) => return known,
        }
        // Held across the resolution, so sessions starting together probe the CLI once.
        let resolution = resolve(&self.cfg, &self.cfg.models, self.cfg.claude_version).await;
        *resolved = resolution.models;
        let found = full_id(model, &self.cfg.models, &resolved);
        drop(resolved);
        match found {
            Err(ModelError::Unresolved) => Err(resolution.error.unwrap_or(ModelError::Unresolved)),
            found @ (Ok(_) | Err(_)) => found,
        }
    }
}

#[cfg(test)]
mod tests;
