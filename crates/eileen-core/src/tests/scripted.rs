//! The same scripted ports for unit tests and the job model's integration test.

use eileen_contracts::config::{Config, Proposal, SettingChange, SettingSpecView, ValidationError};
use eileen_contracts::connectors::{AppCapability, ConnectorManifest};
use eileen_contracts::desktop::FieldCategory;
use eileen_contracts::ids::SkillId;
use eileen_contracts::intent::{
    Capabilities, CoreCommand, FollowUp, Resolution, ResolveCtx, SlotValues,
};
use eileen_contracts::jobs::Depth;
use eileen_contracts::learn::{
    CheckPlan, ForgetTarget, Outcome, PhrasingFact, Recipe, ReplayRefusal, ReplayState, ReplayStep,
    RouteStat, ShadowVerdict, SkillMeta, SkillRef, StepResult, TrajectoryStep, Transition,
    UseRecord, VocabularyEntry,
};
use eileen_contracts::ports::{
    Cleaned, DictationCleaner, IntentResolver, SettingsValidator, SkillEngine,
};
use eileen_contracts::tools::ToolSpec;
use eileen_contracts::tools::brain::JobRef;

use crate::CorePorts;

/// The ports the minimal core never calls.
struct NoPort;

const UNCALLED: &str = "the minimal core does not call this port";

impl DictationCleaner for NoPort {
    fn clean(&self, _: &str, _: FieldCategory, _: &[VocabularyEntry]) -> Cleaned {
        panic!("{UNCALLED}");
    }
}

impl SettingsValidator for NoPort {
    fn validate(&self, _: &Config, _: &[SettingChange]) -> Result<Proposal, ValidationError> {
        panic!("{UNCALLED}");
    }
    fn specs(&self) -> &[SettingSpecView] {
        panic!("{UNCALLED}");
    }
}

impl SkillEngine for NoPort {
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

/// A resolver that knows a few phrases and the follow-ups it is told about.
struct Scripted {
    follow_ups: Vec<&'static str>,
}

impl IntentResolver for Scripted {
    fn rebuild(&mut self, _: &[SkillMeta], _: &[PhrasingFact]) {}

    fn resolve(&self, utterance: &str, _: &ResolveCtx) -> Resolution {
        if utterance.starts_with("think hard") {
            return Resolution::Brain { depth: Some(Depth::Deep), addressee_unsure: false };
        }
        if self.follow_ups.contains(&utterance) {
            return Resolution::Brain { depth: None, addressee_unsure: false };
        }
        let command = match utterance {
            "what time is it" => Some(CoreCommand::WhatTime),
            "stop" => Some(CoreCommand::Stop),
            "go on" => Some(CoreCommand::GoOn),
            "mute" => Some(CoreCommand::Mute),
            "unmute" => Some(CoreCommand::Unmute),
            "cancel" => Some(CoreCommand::Cancel { job: None }),
            "cancel agent one" => Some(CoreCommand::Cancel { job: Some(JobRef::Ordinal(1)) }),
            "cancel the hello file" => {
                Some(CoreCommand::Cancel { job: Some(JobRef::Name("The hello file".to_owned())) })
            }
            "cancel the other file" => {
                Some(CoreCommand::Cancel { job: Some(JobRef::Name("the other file".to_owned())) })
            }
            "cancel the render" | "cancel the research" | "cancel it" | "cancel claude's job" => {
                let words = utterance.trim_start_matches("cancel ").to_owned();
                Some(CoreCommand::Cancel { job: Some(JobRef::Name(words)) })
            }
            "how's it going" => Some(CoreCommand::HowsItGoing),
            "forget that" => Some(CoreCommand::Forget(ForgetTarget::Fact { id: "f1".to_owned() })),
            "off the record" => Some(CoreCommand::OffTheRecord(true)),
            _ => None,
        };
        command.map_or(Resolution::Brain { depth: None, addressee_unsure: false }, |command| {
            Resolution::Command { command, slots: SlotValues::new() }
        })
    }

    fn resolve_semantic(&self, utterance: &str, _: &[f32], ctx: &ResolveCtx) -> Resolution {
        self.resolve(utterance, ctx)
    }

    fn follow_up(&self, utterance: &str, ctx: &ResolveCtx) -> FollowUp {
        if ctx.last_turn.is_some() && self.follow_ups.contains(&utterance) {
            FollowUp::Shared { word: "render".to_owned() }
        } else {
            FollowUp::None
        }
    }

    fn introspect(
        &self,
        _: &[ToolSpec],
        _: &[AppCapability],
        _: &[RouteStat],
        _: Option<&str>,
    ) -> Capabilities {
        Capabilities { focused: None, apps: Vec::new(), skills: Vec::new() }
    }
}

pub(crate) fn ports(follow_ups: Vec<&'static str>) -> CorePorts {
    CorePorts {
        resolver: Box::new(Scripted { follow_ups }),
        cleaner: Box::new(NoPort),
        settings: Box::new(NoPort),
        skills: Box::new(NoPort),
    }
}
