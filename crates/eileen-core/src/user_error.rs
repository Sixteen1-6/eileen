//! The `UserError`s the core builds (BUILD.md section 2.13): a stable kind, one plain sentence
//! from a template here, and a fix when one exists. WP1 adds the other kinds with their
//! sentences and fixes as the core meets them.

use eileen_contracts::bus::{FixAction, UserError, UserErrorKind};
use eileen_contracts::harness::BrainExit;

/// A `jobs_dispatch` of `ml_project`, the one kind v0.1 does not run (section 2.5): the
/// sentence says ML projects on the user's Colab come in the next version and offers what runs
/// today, a research job on the models and datasets that exist and their licences. No fix
/// action starts a job, so the brain offers it in words.
pub(crate) fn job_kind_unavailable() -> UserError {
    UserError {
        kind: UserErrorKind::JobKindUnavailable,
        sentence: "ML projects on your Colab come in the next version of Eileen. I can start a \
                   research job now on the models and datasets that already exist, and their \
                   licences."
            .to_owned(),
        fix: None,
    }
}

/// The primary brain process ended by itself or could not start, for `reason`, and is started
/// again (`brain/life.rs`); `None` when the core ordered the exit, which is no error. The fix is
/// the check of the `claude` CLI, which says how to install, update and sign in to it. It reads no
/// setting, so a setting that names no brain has none.
pub(crate) fn brain_stopped(reason: BrainExit) -> Option<UserError> {
    let doctor = FixAction::Doctor { area: "claude".to_owned() };
    Some(UserError {
        kind: UserErrorKind::BrainStopped,
        sentence: brain_stopped_sentence(reason)?.to_owned(),
        fix: (reason != BrainExit::BadSetting).then_some(doctor),
    })
}

/// What [`brain_stopped`] says, which is also the answer to a question the exit ended. That
/// question is not asked again by itself, so each sentence says what to do next.
///
/// The CLI is looked for once, as Eileen starts, and an update can put it in another folder, so
/// one that is missing or too old needs a new start of hers. So does a setting, which the harness
/// reads as it starts. A new sign-in does not, since a failed one ends the process, and one
/// started after the new sign-in finds it.
pub(crate) const fn brain_stopped_sentence(reason: BrainExit) -> Option<&'static str> {
    Some(match reason {
        BrainExit::Ordered => return None,
        BrainExit::CliNotFound => {
            "I can't find Claude Code, so I can't answer: make sure it is installed, then start \
             me again."
        }
        BrainExit::CliTooOld => {
            "Claude Code is too old for me to use safely, so I can't answer: update it, then \
             start me again."
        }
        BrainExit::SignedOut => {
            "Claude Code is not signed in, so I can't answer: sign in to it, then ask me again."
        }
        BrainExit::TimedOut => {
            "Claude Code took too long to respond, so I am restarting it: ask me again in a moment."
        }
        BrainExit::BadSetting => {
            "My settings name a brain I can't run, so I can't answer: change that setting, then \
             start me again."
        }
        BrainExit::Other => {
            "The Claude session that answers your questions stopped, so I am restarting it: ask \
             me again in a moment."
        }
    })
}
