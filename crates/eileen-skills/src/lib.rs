//! The pure half of Eileen's learning loop (BUILD.md sections 2.10 and 3.3.13): the ladder, the
//! success verdict, shadow checks, route lines, template grammar, linting, provenance and the
//! replay state machine, as pure functions the core calls through the `SkillEngine` port. Only
//! the verdict is implemented so far.
//!
//! # Owns
//!
//! - [`Engine`], the implementation of `eileen_contracts::ports::SkillEngine`.
//! - The pure functions of section 3.3.13. [`verdict::classify`] judges the evidence and
//!   [`verdict::success`] checks the recorded outcome. [`ladder::next_level`], [`shadow::checks`],
//!   [`shadow::agree`] and [`routes::facts_line`] are stubs. WP7 adds the rest (`template`, `lint`,
//!   `provenance`, `slots`, `facts`, `routes::rank`, `sources`, `forget`, `notes`, `faults`,
//!   `ReplayMachine`).
//! - The `skill_record` fuzz target's entry (`fuzz_entry`).
//!
//! # Does not own
//!
//! - The learning store, the recorder, the librarian and every other IO (`eileen-learn`), or
//!   acting on a decision (`eileen-core`).
//!
//! # Invariants
//!
//! - Pure: no IO, no clock, no native library (check 24).
//! - A replayed skill never raises a tier, skips a confirmation or calls a tool its origin does
//!   not allow (simulator invariant 7; WP7 acceptance 8).
//! - A completed job needs a passed check or praise and no negative signal to count as a
//!   success (`tests::success_needs_a_passed_check_or_praise`).
//! - The engine still refuses every replay (`tests::the_stub_engine_refuses_every_replay`).
//!
//! # Boundaries
//!
//! - Called by `eileen-core` through the port, and by `eileen-intent`, `eileen-learn` and
//!   `eileen-sim`.
//! - May depend on `eileen-contracts` and `eileen-stdx`.
//! - Must not depend on `eileen-core` (it calls the port), `eileen-intent` or `eileen-learn`
//!   (they depend on it), `eileen-trace` (the crate logs nothing) or rmcp, nor know vendor CLI
//!   flags (section 3.1);
//!   nor on a native library or anything that can hang (check 24), or on a `-win` or `-linux`
//!   crate (check 15).
//! - Wire types: none of its own; skills and recipes are contract types.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-skills`.
//! - Layers: table tests for verdicts, the ladder and the linter, property tests for replay,
//!   and the `skill_record` fuzz target.
//! - A bug here starts as a skill promoted on too little evidence, or a replay that ran on an
//!   ambiguous slot.
//!
//! # Traps
//!
//! - Level 3 needs the user's approval as well as the ladder's thresholds.
//!
//! # Logs and tracing
//!
//! - None: the crate is pure.
//!
//! # Do not change without a decision record
//!
//! - The ladder's thresholds and the linter's rules (section 2.10).

#![forbid(unsafe_code)]

#[doc(hidden)]
pub mod fuzz_entry;

use eileen_contracts::connectors::{AppCapability, ConnectorManifest};
use eileen_contracts::ids::SkillId;
use eileen_contracts::intent::SlotValues;
use eileen_contracts::learn::{
    CheckPlan, Outcome, Recipe, ReplayRefusal, ReplayState, ReplayStep, RouteStat, ShadowVerdict,
    SkillMeta, SkillRef, StepResult, TrajectoryStep, Transition, UseRecord,
};
use eileen_contracts::ports::SkillEngine;

/// The ladder: when a skill moves up or down a level.
pub mod ladder {
    use eileen_contracts::learn::{LadderPolicy, SkillMeta, Transition, UseRecord};

    /// The ladder's decision for a skill after its uses. The stub keeps every skill where it
    /// is.
    #[must_use]
    #[expect(clippy::missing_const_for_fn, reason = "a stub until WP7's ladder")]
    pub fn next_level(
        _meta: &SkillMeta,
        _uses: &[UseRecord],
        _policy: &LadderPolicy,
    ) -> Transition {
        Transition::Stay
    }
}

/// What a job's status and the evidence from its regret window say about the result.
pub mod verdict {
    use eileen_contracts::jobs::JobStatus;
    use eileen_contracts::learn::{Outcome, Signal, Verdict};

    /// Judge the signals the core attributed to this job. An unfinished job is still
    /// unclear. A verification hint can pass without a separate postcheck signal.
    #[must_use]
    pub fn classify(status: JobStatus, signals: &[Signal], objective_check: bool) -> Verdict {
        if !status.is_terminal() {
            return Verdict::Unclear;
        }
        if status != JobStatus::Completed {
            return Verdict::Failure;
        }

        let mut passed_or_praised = objective_check;
        for signal in signals {
            match signal {
                Signal::Accepted => {}
                Signal::Praised | Signal::PostcheckPassed => passed_or_praised = true,
                Signal::Corrected { .. }
                | Signal::Undone { .. }
                | Signal::Retried
                | Signal::Cancelled
                | Signal::PostcheckFailed { .. } => return Verdict::Failure,
            }
        }
        if passed_or_praised { Verdict::Success } else { Verdict::Unclear }
    }

    /// Count a success toward promotion only if the final verdict and its evidence agree.
    #[must_use]
    pub fn success(outcome: &Outcome) -> bool {
        outcome.verdict == Verdict::Success
            && classify(outcome.status, &outcome.signals, outcome.objective_check)
                == Verdict::Success
    }
}

/// Shadow runs: whether a job that could have replayed a recipe did what it would have.
pub mod shadow {
    use eileen_contracts::intent::SlotValues;
    use eileen_contracts::learn::{CheckPlan, Recipe, ShadowVerdict, TrajectoryStep};

    /// The check ops the core issues after the newest step matched a recipe step whose
    /// postcondition names one. The stub issues none.
    #[must_use]
    #[expect(clippy::missing_const_for_fn, reason = "a stub until WP7's shadow rules")]
    pub fn checks(
        _recipe: &Recipe,
        _slots: &SlotValues,
        _steps: &[TrajectoryStep],
    ) -> Vec<CheckPlan> {
        Vec::new()
    }

    /// Whether a shadowed job agreed with the recipe. The stub cannot tell.
    #[must_use]
    pub fn agree(
        _recipe: &Recipe,
        _slots: &SlotValues,
        _steps: &[TrajectoryStep],
    ) -> ShadowVerdict {
        ShadowVerdict::Inconclusive {
            step: String::new(),
            reason: "the skill engine is not built yet".to_owned(),
        }
    }
}

/// Route statistics turned into what workers read.
pub mod routes {
    use eileen_contracts::connectors::AppCapability;
    use eileen_contracts::learn::RouteStat;

    /// The one-line route summary for an app that goes into a worker's facts block, for
    /// example "Resolve: scripting worked 14 of 14 times for navigation; use `apps_resolve`
    /// before the screen". The stub has none.
    #[must_use]
    #[expect(clippy::missing_const_for_fn, reason = "a stub until WP7's route lines")]
    pub fn facts_line(_stats: &[RouteStat], _caps: &AppCapability) -> Option<String> {
        None
    }
}

/// The skill engine the core calls for verdicts. Replay and the ladder are still stubs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Engine;

impl SkillEngine for Engine {
    fn rebuild(
        &mut self,
        _skills: &[SkillMeta],
        _recipes: &[Recipe],
        _manifests: &[ConnectorManifest],
        _routes: &[RouteStat],
    ) {
    }

    fn route_line(&self, _app: &str, caps: &AppCapability) -> Option<String> {
        routes::facts_line(&[], caps)
    }

    fn next_level(&self, _skill: &SkillId, _uses: &[UseRecord]) -> Transition {
        Transition::Stay
    }

    fn success(&self, outcome: &Outcome) -> bool {
        verdict::success(outcome)
    }

    fn start_replay(
        &self,
        _skill: &SkillRef,
        _slots: &SlotValues,
    ) -> Result<ReplayState, ReplayRefusal> {
        Err(ReplayRefusal::UnknownSkill)
    }

    fn next(&self, _state: &mut ReplayState, _last: Option<&StepResult>) -> ReplayStep {
        ReplayStep::Done
    }

    fn shadow_checks(
        &self,
        _skill: &SkillRef,
        _slots: &SlotValues,
        _steps: &[TrajectoryStep],
    ) -> Vec<CheckPlan> {
        Vec::new()
    }

    fn shadow_agree(
        &self,
        _skill: &SkillRef,
        _slots: &SlotValues,
        _steps: &[TrajectoryStep],
    ) -> ShadowVerdict {
        ShadowVerdict::Inconclusive {
            step: String::new(),
            reason: "the skill engine is not built yet".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::connectors::AppCapability;
    use eileen_contracts::ids::{Personal, SkillId};
    use eileen_contracts::intent::SlotValues;
    use eileen_contracts::jobs::JobStatus;
    use eileen_contracts::learn::{Outcome, ReplayRefusal, Signal, SkillRef, Transition, Verdict};
    use eileen_contracts::ports::SkillEngine;

    use super::{Engine, verdict};

    fn skill() -> SkillRef {
        SkillRef { id: SkillId::new("resolve-sharpen-face").unwrap(), version: 1 }
    }

    #[test]
    fn the_stub_engine_refuses_every_replay() {
        let refused = Engine.start_replay(&skill(), &SlotValues::new());
        assert_eq!(refused.err(), Some(ReplayRefusal::UnknownSkill), "it knows no skill");
        assert_eq!(Engine.next_level(&skill().id, &[]), Transition::Stay, "no level changes");
    }

    fn reported_success(signals: Vec<Signal>, objective_check: bool) -> Outcome {
        Outcome {
            status: JobStatus::Completed,
            signals,
            verdict: Verdict::Success,
            objective_check,
        }
    }

    #[test]
    fn silence_is_unclear_and_a_correction_means_failure() {
        let status = JobStatus::Completed;
        assert_eq!(verdict::classify(status, &[], false), Verdict::Unclear, "silence");
        let corrected = Signal::Corrected { text: Personal::new("that's wrong".to_owned()) };
        assert_eq!(verdict::classify(status, &[corrected], false), Verdict::Failure, "correction");
    }

    #[test]
    fn success_needs_a_passed_check_or_praise() {
        for (signals, checked, expected) in [
            (vec![], false, false),
            (vec![Signal::Accepted], false, false),
            (vec![], true, true),
            (vec![Signal::PostcheckPassed], false, true),
            (vec![Signal::Praised], false, true),
            (vec![Signal::Praised, Signal::Accepted], false, true),
        ] {
            let outcome = reported_success(signals, checked);
            assert_eq!(Engine.success(&outcome), expected, "{outcome:?}");
        }
    }

    #[test]
    fn negative_signals_outweigh_positive_evidence_in_either_order() {
        for negative in [
            Signal::Corrected { text: Personal::new("that's wrong".to_owned()) },
            Signal::Undone { after_ms: 119_999 },
            Signal::Retried,
            Signal::Cancelled,
            Signal::PostcheckFailed { step: "position".to_owned() },
        ] {
            let mut outcome =
                reported_success(vec![Signal::Praised, Signal::PostcheckPassed, negative], true);
            assert_eq!(
                verdict::classify(outcome.status, &outcome.signals, outcome.objective_check),
                Verdict::Failure,
                "{outcome:?}"
            );
            assert!(!Engine.success(&outcome), "{outcome:?}");
            outcome.signals.reverse();
            assert!(!Engine.success(&outcome), "{outcome:?}");
        }
    }

    #[test]
    fn only_a_completed_job_can_succeed() {
        for (status, expected) in [
            (JobStatus::Queued, Verdict::Unclear),
            (JobStatus::Running, Verdict::Unclear),
            (JobStatus::Blocked, Verdict::Unclear),
            (JobStatus::AwaitingApproval, Verdict::Unclear),
            (JobStatus::Failed, Verdict::Failure),
            (JobStatus::Cancelled, Verdict::Failure),
            (JobStatus::Interrupted, Verdict::Failure),
        ] {
            let outcome = Outcome { status, ..reported_success(vec![Signal::Praised], true) };
            assert_eq!(verdict::classify(status, &outcome.signals, true), expected, "{status:?}");
            assert!(!Engine.success(&outcome), "{status:?}");
        }
    }

    #[test]
    fn a_check_cannot_upgrade_a_failed_or_unclear_verdict() {
        for verdict in [Verdict::Failure, Verdict::Unclear] {
            let outcome = Outcome { verdict, ..reported_success(vec![], true) };
            assert!(!Engine.success(&outcome), "{verdict:?}");
        }
    }

    #[test]
    fn the_stub_engine_has_no_route_line() {
        let resolve = AppCapability {
            app: "resolve".to_owned(),
            verbs: vec!["goto".to_owned()],
            version: None,
            rungs: Vec::new(),
        };
        assert_eq!(Engine.route_line("resolve", &resolve), None, "no statistics yet");
    }
}
