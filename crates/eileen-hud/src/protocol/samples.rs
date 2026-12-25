//! One of every input the HUD can send, for the tests that must hold for all of them.

use std::collections::BTreeSet;

use eileen_contracts::hud::{FirstRunChoice, HudInput};
use eileen_contracts::ids::{ApprovalId, JobId, Personal, RouteProposalId, SkillId, TurnId};
use eileen_contracts::schema::catalogue;
use serde_json::json;

/// One input of every kind, with the mic and the consent box both ways and every first-run choice.
pub(crate) fn every_input() -> Vec<HudInput> {
    let job = JobId::from_parts(5, 1);
    let approval = ApprovalId::from_parts(6, 2);
    let skill = SkillId::new("rename-photos").unwrap();
    let first_run = |choice| HudInput::FirstRun { choice, consent_own_voice: true };
    vec![
        HudInput::Mute,
        HudInput::Unmute { epoch: 7 },
        HudInput::Approve(approval),
        HudInput::Deny(approval),
        HudInput::CancelJob(job),
        HudInput::PauseDesktopJobs,
        HudInput::ContinueDesktopJobs,
        HudInput::SaveScenario,
        HudInput::DismissPanel,
        HudInput::ApproveSkillLine { skill: skill.clone(), line: 3 },
        HudInput::ApproveDraft { skill },
        HudInput::Answer { id: 7, option: 1 },
        HudInput::AcceptRoute { proposal: RouteProposalId::from_parts(8, 4) },
        HudInput::RunHeardLine { turn: TurnId::from_parts(7, 3) },
        HudInput::SetSetting {
            key: "routing.hot_spare".to_owned(),
            value: Personal::new(json!("auto")),
        },
        HudInput::ConsentOwnVoice { ticked: true },
        HudInput::ConsentOwnVoice { ticked: false },
        first_run(FirstRunChoice::Tour),
        first_run(FirstRunChoice::Skip),
        first_run(FirstRunChoice::Surprise),
        HudInput::StartAnyway(job),
        HudInput::Fix { error: 2 },
        HudInput::Back,
        HudInput::DropFile { path: Personal::new(r"C:\Users\me\clip.wav".to_owned()) },
    ]
}

/// The input's kind, by its name on the wire.
pub(crate) fn kind(input: &HudInput) -> String {
    let json = serde_json::to_value(input).unwrap();
    let name = json.as_str().or_else(|| json.as_object()?.keys().next().map(String::as_str));
    name.unwrap().to_owned()
}

#[test]
fn every_kind_of_input_the_contract_defines_has_a_sample() {
    let modules = catalogue().modules;
    let kinds = modules["hud"]["HudInput"]["oneOf"].as_array().unwrap().iter().map(|kind| {
        let name = kind["const"].as_str().or_else(|| kind["required"][0].as_str());
        name.expect("a kind has a name").to_owned()
    });
    let samples: BTreeSet<_> = every_input().iter().map(kind).collect();
    assert_eq!(samples, kinds.collect());
}
