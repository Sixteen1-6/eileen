//! The real core behind the driver, with stand-in ports for speech startup and recording.

mod recording;
mod shell;

use std::collections::BTreeSet;
use std::time::Duration;

use eileen_contracts::config::{Config, Proposal, SettingChange, SettingSpecView, ValidationError};
use eileen_contracts::connectors::{AppCapability, ConnectorManifest, SidecarCmd, SidecarId};
use eileen_contracts::core_io::{
    ActivityEvent, Caller, Content, Effect, EffectFamily, Input, ShimRole, ToolCallRequest,
};
use eileen_contracts::desktop::FieldCategory;
use eileen_contracts::ids::{SkillId, ToolName, TurnId, Untrusted};
use eileen_contracts::intent::{Capabilities, FollowUp, Resolution, ResolveCtx, SlotValues};
use eileen_contracts::jobs::{CallOrigin, TurnAuthority};
use eileen_contracts::learn::{
    CheckPlan, Outcome, PhrasingFact, Recipe, ReplayRefusal, ReplayState, ReplayStep, RouteStat,
    ShadowVerdict, SkillMeta, SkillRef, StepResult, TrajectoryStep, Transition, UseRecord,
    VocabularyEntry,
};
use eileen_contracts::ports::{
    Cleaned, DictationCleaner, IntentResolver, SettingsValidator, SkillEngine,
};
use eileen_contracts::tools::{ToolSpec, input_schemas};
use eileen_core::{Core, CoreConfig, CorePorts};
use eileen_stdx::rng::CoreRng;
use serde_json::Value;
use tokio::time::timeout;

use crate::dispatch::catalogue::core_tools;

use super::{Driver, Limits, Probes, Shutdown, envelope, next_seen, nz, recorded, secs, setup};

/// The ports the core does not call while it starts the speech process and waits for it.
struct Uncalled;

const UNCALLED: &str = "the core does not call this port while speech loads";

enum Resolver {
    Unused,
    NoMatch,
}

impl IntentResolver for Resolver {
    fn rebuild(&mut self, _: &[SkillMeta], _: &[PhrasingFact]) {
        panic!("{UNCALLED}");
    }
    fn resolve(&self, _: &str, _: &ResolveCtx) -> Resolution {
        match self {
            Self::Unused => panic!("{UNCALLED}"),
            Self::NoMatch => Resolution::Brain { depth: None, addressee_unsure: false },
        }
    }
    fn resolve_semantic(&self, _: &str, _: &[f32], _: &ResolveCtx) -> Resolution {
        panic!("{UNCALLED}");
    }
    fn follow_up(&self, _: &str, _: &ResolveCtx) -> FollowUp {
        match self {
            Self::Unused => panic!("{UNCALLED}"),
            Self::NoMatch => FollowUp::None,
        }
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

fn ports() -> CorePorts {
    CorePorts {
        resolver: Box::new(Resolver::Unused),
        cleaner: Box::new(Uncalled),
        settings: Box::new(Uncalled),
        skills: Box::new(Uncalled),
    }
}

#[tokio::test(start_paused = true)]
async fn the_core_it_owns_kills_a_speech_process_that_never_gets_ready() {
    let mut driver = Driver::new(CoreConfig::default(), ports(), setup(Limits::default()));
    let lane = driver.record_inputs(nz(2));
    let (probes, mut seen) = Probes::new();
    let (sidecars, sink) = probes.feeder("sidecars", &[EffectFamily::Sidecar]);
    let shutdown = Shutdown::new();
    let run = eileen_rt::task::spawn("test.driver", driver.run(vec![sidecars], shutdown.clone()));
    sink.await.unwrap().send(envelope(Input::Activity(ActivityEvent::PhysicalInput))).unwrap();

    // The core's first step starts the speech process and gives it 120 s to be ready.
    let (_, start) = next_seen(&mut seen).await.expect("the start");
    assert_eq!(start.body, Effect::Sidecar(SidecarId::Speech, SidecarCmd::Start), "started");
    assert_eq!(start.mono, secs(0), "on the first step");
    let (_, kill) = timeout(Duration::from_secs(200), seen.recv()).await.unwrap().unwrap();
    assert_eq!(
        kill.body,
        Effect::Sidecar(SidecarId::Speech, SidecarCmd::HangDumpThenKill),
        "never ready, so dumped and killed"
    );
    assert_eq!(kill.mono, secs(120), "when the core's own timer came back, at 120 s");

    shutdown.trigger();
    assert_eq!(run.await.unwrap(), Ok(()), "the run ends well");

    // Replay from the same starting state. Only the recording can fire the timer here.
    let mut core = Core::new(CoreConfig::default(), ports(), None);
    let mut rng = setup(Limits::default()).rng;
    let mut effects = Vec::new();
    for step in recorded(&lane) {
        core.step(step.now, &mut rng, step.input, &mut effects);
    }
    effects.retain(|effect| effect.body.family() == EffectFamily::Sidecar);
    assert_eq!(effects, [start, kill], "the same speech commands with the same stamps");
}

/// What the core answers when the brain calls `tool` with nothing to say.
fn answer(core: &mut Core, rng: &mut CoreRng, tool: &'static str) -> String {
    let turn = TurnId::from_parts(1, 1);
    let request = ToolCallRequest {
        caller: Caller::Shim { connection: 1, role: ShimRole::Brain },
        origin: CallOrigin::Brain { turn, authority: TurnAuthority::Addressed },
        tool: ToolName::new(tool).unwrap(),
        args: Untrusted::new(Value::Null),
        paths: Vec::new(),
        urls: Vec::new(),
        traceparent: None,
    };
    let mut effects = Vec::new();
    core.step(secs(1), rng, envelope(Input::ToolCall(request)), &mut effects);
    let said = effects.into_iter().find_map(|effect| {
        let Effect::ToolReply { result, .. } = effect.body else { return None };
        result.content.into_iter().next()
    });
    let Some(Content::Text(said)) = said else { panic!("{tool}: {said:?}") };
    said.into_inner()
}

/// The catalogue offers a tool as soon as the core answers it, and none before.
#[test]
fn the_core_answers_exactly_the_tools_the_catalogue_lists() {
    let listed = core_tools().unwrap();
    let listed: BTreeSet<&str> = listed.iter().map(|spec| spec.name.as_str()).collect();
    let mut core = Core::new(CoreConfig::default(), ports(), None);
    let mut rng = setup(Limits::default()).rng;
    let answered: BTreeSet<&str> = input_schemas()
        .into_keys()
        .filter(|tool| !answer(&mut core, &mut rng, tool).ends_with("is not available yet."))
        .collect();
    assert_eq!(answered, listed);
}
