//! One of every input the HUD can send, for the tests that must hold for all of them.

use std::collections::BTreeSet;

use eileen_contracts::hud::{FirstRunChoice, HudInput};
use eileen_contracts::ids::{
    ApprovalId, CallId, JobId, Personal, RouteProposalId, SkillId, TurnId,
};
use eileen_contracts::schema::catalogue;
use serde::Serialize;
use serde_json::{Value, json};

/// One input of every kind, with the mic and the consent box both ways, every first-run choice and
/// every kind of setting a click changes.
pub(crate) fn every_input() -> Vec<HudInput> {
    let job = JobId::from_parts(5, 1);
    let approval = ApprovalId::from_parts(6, 2);
    let skill = SkillId::new("rename-photos").unwrap();
    let first_run = |choice| HudInput::FirstRun { choice, consent_own_voice: true };
    let set = |key: &str, value: Value| HudInput::SetSetting {
        key: key.to_owned(),
        value: Personal::new(value),
    };
    vec![
        HudInput::Mute,
        HudInput::Unmute { epoch: 7 },
        HudInput::Approve(approval),
        HudInput::Deny(approval),
        HudInput::CancelJob(job),
        HudInput::PauseDesktopJobs,
        HudInput::ContinueDesktopJobs,
        HudInput::SaveScenario { turn: TurnId::from_parts(7, 3) },
        HudInput::DismissPanel,
        HudInput::ApproveSkillLine { skill: skill.clone(), line: 3 },
        HudInput::ApproveDraft { skill },
        HudInput::Answer { id: 7, option: 1 },
        HudInput::AcceptRoute { proposal: RouteProposalId::from_parts(8, 4) },
        HudInput::RunHeardLine { turn: TurnId::from_parts(7, 3) },
        set("routing.hot_spare", json!("auto")),
        set("hud.corner", json!("top_left")),
        set("hud.corner", json!("top_right")),
        set("hud.corner", json!("bottom_left")),
        set("hud.corner", json!("bottom_right")),
        set("hud.scale_pct", json!(125)),
        set("hud.opacity_pct", json!(50)),
        set("hud.show_transcript", json!(true)),
        set("hud.show_transcript", json!(false)),
        HudInput::ConsentOwnVoice { ticked: true },
        HudInput::ConsentOwnVoice { ticked: false },
        first_run(FirstRunChoice::Tour),
        first_run(FirstRunChoice::Skip),
        first_run(FirstRunChoice::Surprise),
        HudInput::StartAnyway(job),
        HudInput::Fix { error: 2 },
        HudInput::Back { show: CallId::from_parts(8, 5) },
        HudInput::EndBypass,
        HudInput::ShowBypassed,
        HudInput::Pages { back: true, next: false },
        HudInput::DropFile { path: Personal::new(r"C:\Users\me\clip.wav".to_owned()) },
    ]
}

/// The kind of an input or a panel, by its name on the wire.
pub(crate) fn kind(value: &impl Serialize) -> String {
    let json = serde_json::to_value(value).unwrap();
    let name = json.as_str().or_else(|| json.as_object()?.keys().next().map(String::as_str));
    name.unwrap().to_owned()
}

/// Every kind the contract's schema gives `of`, an enum of its `hud` module.
pub(crate) fn kinds(of: &str) -> BTreeSet<String> {
    let modules = catalogue().modules;
    let kinds = modules["hud"][of]["oneOf"].as_array().unwrap().iter().map(|kind| {
        let name = kind["const"].as_str().or_else(|| kind["required"][0].as_str());
        name.expect("a kind has a name").to_owned()
    });
    kinds.collect()
}

#[test]
fn every_kind_of_input_the_contract_defines_has_a_sample() {
    let samples: BTreeSet<_> = every_input().iter().map(kind).collect();
    assert_eq!(samples, kinds("HudInput"));
}
