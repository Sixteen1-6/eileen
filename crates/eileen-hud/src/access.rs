//! The accessibility rule as data (BUILD.md sections 2.9 and 6.10, acceptance 9): every input a
//! HUD click can send is also reached by a phrase the user can say or a hotkey of
//! `HotkeysConfig`, so no task needs a mouse. [`reach`] matches every `HudInput` variant, so a new
//! one does not build until it says how it is reached. The phrases are BUILD.md's own words, or a
//! description where the words vary (an approval's action word, a job's name); once
//! `eileen-intent` holds the grammar, its tests can check that each resolves to the same input.
//! The answer is per variant, so a new click that sends a known variant with another meaning (a
//! `SetSetting` for another key) needs its own check here.

use eileen_contracts::hud::{FirstRunChoice, HudInput};

/// How an input is reached without the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// By saying a phrase of the grammar.
    Say(&'static str),
    /// By saying a phrase, or by pressing a hotkey.
    SayOrPress(&'static str, Hotkey),
    /// By pressing a hotkey alone.
    Press(Hotkey),
    /// Neither yet. docs/wp/WP8-hud.md names each gap under Surprises.
    Gap,
}

/// A hotkey of `HotkeysConfig`, which the user can rebind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    /// `hotkeys.mute`, Ctrl+Alt+M by default.
    Mute,
    /// `hotkeys.approve`, unbound by default; the approve chord needs two modifiers.
    Approve,
    /// `hotkeys.deny`, unbound by default.
    Deny,
    /// `hotkeys.hands_off`, unbound by default; it pauses every desktop job.
    HandsOff,
}

/// How `input` is reached without the mouse, or `None` when no click sends it (a dropped voice
/// clip, which voice enrollment also takes by voice).
#[must_use]
pub const fn reach(input: &HudInput) -> Option<Reach> {
    let reach = match input {
        HudInput::Mute => Reach::SayOrPress("mute", Hotkey::Mute),
        // Nothing is captured while muted, so no phrase can end it.
        HudInput::Unmute { .. } => Reach::Press(Hotkey::Mute),
        // Tier 2 by voice needs the approval's action word in the voice window; an approval
        // shown only on the HUD (it runs code, other audio plays) takes the hotkey.
        HudInput::Approve(_) => Reach::SayOrPress("the approval's action word", Hotkey::Approve),
        HudInput::Deny(_) => Reach::SayOrPress("no", Hotkey::Deny),
        HudInput::CancelJob(_) => Reach::Say("cancel <job>"),
        HudInput::PauseDesktopJobs => Reach::SayOrPress("pause the agents", Hotkey::HandsOff),
        HudInput::ContinueDesktopJobs => Reach::Say("continue"),
        HudInput::SaveScenario => Reach::Say("save that as a test"),
        HudInput::Answer { .. } => Reach::Say("the second one"),
        HudInput::AcceptRoute { .. } => Reach::Say("add that server"),
        HudInput::RunHeardLine { .. } => Reach::Say("that was for you"),
        // The only setting a HUD click sends is the machine panel's "Back to automatic", for one
        // row. The phrase alone sets every fitted setting back (BUILD.md section 2.16).
        HudInput::SetSetting { .. } => Reach::Say("back to automatic for <setting>"),
        HudInput::ConsentOwnVoice { ticked: true } => Reach::Say(CONSENT),
        HudInput::FirstRun { choice, .. } => Reach::Say(first_run(*choice)),
        // The phrase names no job, so with several queued it reaches only one of them
        // (docs/wp/WP8-hud.md, Surprises).
        HudInput::StartAnyway(_) => Reach::Say("start it anyway"),
        HudInput::Fix { .. } => Reach::Say("fix it"),
        HudInput::Back => Reach::SayOrPress("back", Hotkey::HandsOff),
        HudInput::DismissPanel
        | HudInput::ApproveSkillLine { .. }
        | HudInput::ApproveDraft { .. }
        | HudInput::ConsentOwnVoice { ticked: false } => Reach::Gap,
        HudInput::DropFile { .. } => return None,
    };
    Some(reach)
}

/// The phrase that ticks the first run's consent box. The first run's row shows this one and
/// [`first_run`]'s, so what it tells the user to say is what the table says works.
pub(crate) const CONSENT: &str = "yes, use my voice";

/// The phrase that makes a first-run choice.
pub(crate) const fn first_run(choice: FirstRunChoice) -> &'static str {
    match choice {
        FirstRunChoice::Tour => "take the tour",
        FirstRunChoice::Skip => "skip",
        FirstRunChoice::Surprise => "show me something cool",
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use eileen_contracts::config::HotkeysConfig;
    use eileen_contracts::hud::HudInput;

    use super::{Hotkey, Reach, reach};
    use crate::protocol::samples::every_input;

    fn json(input: &HudInput) -> String {
        serde_json::to_string(input).unwrap()
    }

    /// The whole table, so a changed entry is a diff to read against BUILD.md.
    #[test]
    fn how_every_input_is_reached() {
        let mut table = String::new();
        for input in every_input() {
            let way = match reach(&input) {
                Some(Reach::Say(phrase)) => format!("say \"{phrase}\""),
                Some(Reach::SayOrPress(phrase, hotkey)) => {
                    format!("say \"{phrase}\", or press {hotkey:?}")
                }
                Some(Reach::Press(hotkey)) => format!("press {hotkey:?}"),
                Some(Reach::Gap) => "no way yet".to_owned(),
                None => "no click sends it".to_owned(),
            };
            writeln!(table, "{}: {way}", json(&input)).unwrap();
        }
        insta::assert_snapshot!(table);
    }

    /// The four that docs/wp/WP8-hud.md names under Surprises. They wait for grammar entries.
    #[test]
    fn only_the_known_gaps_have_no_way_yet() {
        let inputs = every_input();
        let gaps = inputs.iter().filter(|input| reach(input) == Some(Reach::Gap)).map(json);
        assert_eq!(
            gaps.collect::<Vec<_>>(),
            [
                r#""dismiss_panel""#,
                r#"{"approve_skill_line":{"skill":"rename-photos","line":3}}"#,
                r#"{"approve_draft":{"skill":"rename-photos"}}"#,
                r#"{"consent_own_voice":{"ticked":false}}"#,
            ]
        );
    }

    /// The defaults [`Hotkey`]'s docs state: only mute is bound until the user binds the others.
    #[test]
    fn only_the_mute_hotkey_is_bound_by_default() {
        let config = HotkeysConfig::default();
        let bound = |hotkey| match hotkey {
            Hotkey::Mute => config.mute.as_deref(),
            Hotkey::Approve => config.approve.as_deref(),
            Hotkey::Deny => config.deny.as_deref(),
            Hotkey::HandsOff => config.hands_off.as_deref(),
        };
        let hotkeys = [Hotkey::Mute, Hotkey::Approve, Hotkey::Deny, Hotkey::HandsOff];
        assert_eq!(hotkeys.map(bound), [Some("ctrl+alt+m"), None, None, None]);
    }
}
