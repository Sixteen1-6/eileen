//! The `UserError`s the core builds (BUILD.md section 2.13): a stable kind, one plain sentence
//! from a template here, and a fix when one exists. WP1 adds the other kinds with their
//! sentences and fixes as the core meets them.

use eileen_contracts::bus::{FixAction, UserError, UserErrorKind};
use eileen_contracts::harness::{AccountProblem, BrainExit};
use eileen_contracts::speech::VoiceLoss;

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

/// Where the vendor says why it holds an account and takes an appeal, as its CLI's own message
/// for one names it.
const HOLD_PAGE: &str = "https://claude.ai/restricted";

/// The primary brain process ended by itself or could not start, for `reason`, and is started
/// again (`brain/life.rs`); `None` when the core ordered the exit, which is no error. The fix is
/// the check of the `claude` CLI, which says how to install, update and sign in to it. It reads no
/// setting and no account, so a setting that names no brain has none, and of the problems with an
/// account only a hold has one: its page. Where a bill is paid or an account verified depends on
/// the account.
pub(crate) fn brain_stopped(reason: BrainExit) -> Option<UserError> {
    let fix = match reason {
        BrainExit::Ordered => return None,
        BrainExit::CliNotFound
        | BrainExit::CliTooOld
        | BrainExit::SignedOut
        | BrainExit::TimedOut
        | BrainExit::Other => Some(FixAction::Doctor { area: "claude".to_owned() }),
        BrainExit::Account(AccountProblem::OnHold) => {
            Some(FixAction::OpenUri { uri: HOLD_PAGE.to_owned() })
        }
        BrainExit::Account(
            AccountProblem::Unpaid | AccountProblem::Unverified | AccountProblem::SubscriptionOff,
        )
        | BrainExit::BadSetting => None,
    };
    Some(UserError {
        kind: UserErrorKind::BrainStopped,
        sentence: brain_stopped_sentence(reason)?.to_owned(),
        fix,
    })
}

/// What [`brain_stopped`] says, which is also the answer to a question the exit ended, unless
/// something was said or done for it by then. That question is not asked again by itself, so each
/// sentence says what to do next.
///
/// The CLI is looked for once, as Eileen starts, and an update can put it in another folder, so
/// one that is missing or too old needs a new start of hers. So does a setting, which the harness
/// reads as it starts. A new sign-in does not, since a failed one ends the process, and one
/// started after the new sign-in finds it. Nor does an account that the vendor serves again.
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
        BrainExit::Account(problem) => match problem {
            AccountProblem::Unpaid => {
                "Your Claude account has a bill to pay or no credit left, so I can't answer: \
                 settle that, then ask me again."
            }
            AccountProblem::OnHold => {
                "Your Claude account is on hold, so I can't answer: settle that with Anthropic, \
                 or sign in to Claude Code with another account, then ask me again."
            }
            AccountProblem::Unverified => {
                "Your Claude account has to be verified first, so I can't answer: do that on \
                 Anthropic's website, then ask me again."
            }
            AccountProblem::SubscriptionOff => {
                "Your organization does not let Claude Code use its plan, so I can't answer: ask \
                 its administrator, or sign in to Claude Code with another account, then ask me \
                 again."
            }
        },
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

/// The speech process has no voice, for `why`. It says so once in its life, and so does this. No
/// fix action starts a program, so the sentence names it: setup fetches the files that are missing
/// and those that are not as listed, into the usual data folder unless the variable names another.
/// The process looks for its voice only as it starts, and only one whose voice stopped ends for it.
pub(crate) fn voice_lost(why: VoiceLoss) -> UserError {
    let sentence = match why {
        VoiceLoss::FilesMissing => {
            "Files of my voice are missing, so I only show my answers: run `eileen-speech setup` \
             (the program is beside eileen, and if you gave this run a data folder, set \
             EILEEN_DATA_DIR to it for setup), then start me again."
        }
        VoiceLoss::NotLoaded => {
            "My voice did not load, so I only show my answers: start me again, and if that does \
             not help, run `eileen-speech setup`, which checks its files (the program is beside \
             eileen, and if you gave this run a data folder, set EILEEN_DATA_DIR to it for setup)."
        }
        VoiceLoss::Stopped => {
            "My voice stopped working, so I only show my answers for now: I load it again by \
             myself once nobody has spoken for a moment."
        }
    };
    UserError { kind: UserErrorKind::VoiceLost, sentence: sentence.to_owned(), fix: None }
}
