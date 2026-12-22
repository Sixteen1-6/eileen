//! Stand-ins for the core's ports, for the tests that run `eileen-core`'s `Core` behind
//! `eileen-runtime`'s driver: each panics when called, as `eileen-runtime`'s own driver tests
//! have them (its `src/driver/tests/real_core.rs`). The core calls its ports only for what it
//! is told or hears (`eileen-core`'s `route.rs`), so a test that hands it mutes, activity or a
//! hook passes only if the core called none. Each test binary that needs them includes this file
//! by `#[path]`.

use eileen_contracts::config::{Config, Proposal, SettingChange, SettingSpecView, ValidationError};
use eileen_contracts::connectors::{AppCapability, ConnectorManifest};
use eileen_contracts::desktop::FieldCategory;
use eileen_contracts::ids::SkillId;
use eileen_contracts::intent::{Capabilities, FollowUp, Resolution, ResolveCtx, SlotValues};
use eileen_contracts::learn::{
    CheckPlan, Outcome, PhrasingFact, Recipe, ReplayRefusal, ReplayState, ReplayStep, RouteStat,
    ShadowVerdict, SkillMeta, SkillRef, StepResult, TrajectoryStep, Transition, UseRecord,
    VocabularyEntry,
};
use eileen_contracts::ports::{
    Cleaned, DictationCleaner, IntentResolver, SettingsValidator, SkillEngine,
};
use eileen_contracts::tools::ToolSpec;
use eileen_core::CorePorts;

/// Every port, none of which the tests' inputs reach.
struct Uncalled;

const UNCALLED: &str = "no input these tests give the core reaches its ports";

impl IntentResolver for Uncalled {
    fn rebuild(&mut self, _: &[SkillMeta], _: &[PhrasingFact]) {
        panic!("{UNCALLED}");
    }
    fn resolve(&self, _: &str, _: &ResolveCtx) -> Resolution {
        panic!("{UNCALLED}");
    }
    fn resolve_semantic(&self, _: &str, _: &[f32], _: &ResolveCtx) -> Resolution {
        panic!("{UNCALLED}");
    }
    fn follow_up(&self, _: &str, _: &ResolveCtx) -> FollowUp {
        panic!("{UNCALLED}");
    }
    fn introspect(
        &self,
        _: &[ToolSpec],
        _: &[AppCapability],
        _: &[RouteStat],
        _: Option<&str>,
    ) -> Capabilities {
        panic!("{UNCALLED}");
    }
}

impl DictationCleaner for Uncalled {
    fn clean(&self, _: &str, _: FieldCategory, _: &[VocabularyEntry]) -> Cleaned {
        panic!("{UNCALLED}");
    }
}

impl SettingsValidator for Uncalled {
    fn validate(&self, _: &Config, _: &[SettingChange]) -> Result<Proposal, ValidationError> {
        panic!("{UNCALLED}");
    }
    fn specs(&self) -> &[SettingSpecView] {
        panic!("{UNCALLED}");
    }
}

impl SkillEngine for Uncalled {
    fn rebuild(&mut self, _: &[SkillMeta], _: &[Recipe], _: &[ConnectorManifest], _: &[RouteStat]) {
        panic!("{UNCALLED}");
    }
    fn route_line(&self, _: &str, _: &AppCapability) -> Option<String> {
        panic!("{UNCALLED}");
    }
    fn next_level(&self, _: &SkillId, _: &[UseRecord]) -> Transition {
        panic!("{UNCALLED}");
    }
    fn success(&self, _: &Outcome) -> bool {
        panic!("{UNCALLED}");
    }
    fn start_replay(&self, _: &SkillRef, _: &SlotValues) -> Result<ReplayState, ReplayRefusal> {
        panic!("{UNCALLED}");
    }
    fn next(&self, _: &mut ReplayState, _: Option<&StepResult>) -> ReplayStep {
        panic!("{UNCALLED}");
    }
    fn shadow_checks(&self, _: &SkillRef, _: &SlotValues, _: &[TrajectoryStep]) -> Vec<CheckPlan> {
        panic!("{UNCALLED}");
    }
    fn shadow_agree(&self, _: &SkillRef, _: &SlotValues, _: &[TrajectoryStep]) -> ShadowVerdict {
        panic!("{UNCALLED}");
    }
}

/// The core's ports, each a stand-in that panics when called.
pub(super) fn ports() -> CorePorts {
    CorePorts {
        resolver: Box::new(Uncalled),
        cleaner: Box::new(Uncalled),
        settings: Box::new(Uncalled),
        skills: Box::new(Uncalled),
    }
}
