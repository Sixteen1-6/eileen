//! The judge of speech without the name (BUILD.md sections 2.8 and 3.3.7): the wire forms of what
//! it is asked and says, why the name is needed, and the setting in a file from before it.

use eileen_contracts::config::{Config, UnnamedSpeech};
use eileen_contracts::hud::{Indicators, JudgeGap};
use eileen_contracts::ids::{Personal, TurnId};
use eileen_contracts::speech::{JudgeState, Judgement, SaidBefore, SaidBy, SpeechCmd, VoiceEvent};
use serde_json::json;

use super::wire::round_trip;

#[test]
fn the_judge_is_asked_with_what_was_said_before_and_answers_in_one_word() {
    let turn: TurnId = "turn_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F".parse().unwrap();
    let words = |text: &str| Personal::new(text.to_owned());
    let line = |by, text, ms_ago| SaidBefore { by, text: words(text), ms_ago };
    round_trip(
        &SpeechCmd::Judge {
            turn,
            said: words("and on Sunday?"),
            before: vec![
                line(SaidBy::Someone, "want coffee?", 41_000),
                line(SaidBy::ToEileen, "what's the weather tomorrow?", 9000),
                line(SaidBy::Eileen, "Rain, then clear.", 4000),
            ],
        },
        &json!({ "judge": {
            "turn": "turn_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F",
            "said": "and on Sunday?",
            "before": [
                { "by": "someone", "text": "want coffee?", "ms_ago": 41_000 },
                { "by": "to_eileen", "text": "what's the weather tomorrow?", "ms_ago": 9000 },
                { "by": "eileen", "text": "Rain, then clear.", "ms_ago": 4000 },
            ],
        } }),
    );
    for (verdict, word) in
        [(Judgement::No, "no"), (Judgement::Unsure, "unsure"), (Judgement::Yes, "yes")]
    {
        round_trip(
            &VoiceEvent::Judged { turn, verdict },
            &json!({ "judged": { "turn": "turn_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F", "verdict": word } }),
        );
    }
    round_trip(&VoiceEvent::Judge(JudgeState::FilesMissing), &json!({ "judge": "files_missing" }));
}

#[test]
fn the_screen_hears_why_the_name_is_needed_or_that_it_is_not() {
    for (gap, word) in [
        (None, json!(null)),
        (Some(JudgeGap::TurnedOff), json!("turned_off")),
        (Some(JudgeGap::Unknown), json!("unknown")),
        (Some(JudgeGap::FilesMissing), json!("files_missing")),
        (Some(JudgeGap::NotLoaded), json!("not_loaded")),
        (Some(JudgeGap::NoRoom), json!("no_room")),
        (Some(JudgeGap::Late), json!("late")),
        (Some(JudgeGap::Credits), json!("credits")),
    ] {
        let state = Indicators { name_needed: gap, ..Indicators::default() };
        let line = serde_json::to_value(&state).unwrap();
        assert_eq!(line.get("name_needed"), Some(&word));
        assert_eq!(serde_json::from_value::<Indicators>(line).unwrap(), state);
    }
}

#[test]
fn settings_from_before_the_judge_ask_it() {
    let old: Config =
        serde_json::from_value(json!({ "conversation": { "window_s": 30 } })).unwrap();
    assert_eq!((old.conversation.window_s, old.conversation.unnamed), (30, UnnamedSpeech::Judge));
    let window = json!({ "conversation": { "unnamed": "window" } });
    let set: Config = serde_json::from_value(window).unwrap();
    assert_eq!(set.conversation.unnamed, UnnamedSpeech::Window);
}
