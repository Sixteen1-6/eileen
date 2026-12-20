//! Every phrase, and what is nearly one.

use eileen_contracts::intent::{CoreCommand, FollowUp, LastTurnRefs, Resolution, ResolveCtx};
use eileen_contracts::ports::IntentResolver;

use super::{PHRASES, SliceResolver};

fn ctx() -> ResolveCtx {
    ResolveCtx {
        focused_app: None,
        media_active: false,
        dictation: false,
        awaiting: None,
        assistant_name: "Eileen".to_owned(),
        monitors: 1,
        media_history: Vec::new(),
        last_turn: Some(LastTurnRefs {
            age_ms: 500,
            items: Vec::new(),
            job: None,
            apps: Vec::new(),
            files: Vec::new(),
            media: Vec::new(),
            content_words: vec!["render".to_owned()],
            topic: None,
        }),
    }
}

/// The command `utterance` resolves to; `None` is the brain.
fn resolved(utterance: &str) -> Option<CoreCommand> {
    let resolution = SliceResolver.resolve(utterance, &ctx());
    assert_eq!(
        SliceResolver.resolve_semantic(utterance, &[0.5], &ctx()),
        resolution,
        "the embedding changes nothing: {utterance}"
    );
    match resolution {
        Resolution::Command { command, slots } => {
            assert_eq!(slots.len(), 0, "no phrase has a slot: {utterance}");
            Some(command)
        }
        Resolution::Brain { depth: None, addressee_unsure: false } => None,
        other @ (Resolution::Brain { .. }
        | Resolution::Tool { .. }
        | Resolution::Skill { .. }
        | Resolution::Ambiguous { .. }
        | Resolution::Hints(_)) => panic!("{utterance}: {other:?}"),
    }
}

#[test]
fn every_phrase_is_its_command_and_no_other() {
    let mut all: Vec<&str> = PHRASES.iter().flat_map(|(_, ways)| ways.iter().copied()).collect();
    for (command, ways) in PHRASES {
        for way in *ways {
            assert_eq!(resolved(way).as_ref(), Some(command), "{way}");
        }
    }
    let count = all.len();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), count, "a phrase names one command");
}

#[test]
fn a_phrase_is_known_as_a_recognizer_or_a_keyboard_writes_it() {
    for (utterance, command) in [
        ("Stop.", CoreCommand::Stop),
        ("STOP!", CoreCommand::Stop),
        ("Stop, stop, stop!", CoreCommand::Stop),
        ("Okay, stop talking, please.", CoreCommand::Stop),
        ("stop right now", CoreCommand::Stop),
        ("Silence!", CoreCommand::Stop),
        ("Please go on.", CoreCommand::GoOn),
        ("Cancel that, please.", CoreCommand::Cancel { job: None }),
        ("What\u{2019}s the time?", CoreCommand::WhatTime),
        ("  what time is it   now? ", CoreCommand::WhatTime),
        ("Mute.", CoreCommand::Mute),
        ("Un-mute.", CoreCommand::Unmute),
        ("un mute", CoreCommand::Unmute),
    ] {
        assert_eq!(resolved(utterance), Some(command), "{utterance}");
    }
}

#[test]
fn anything_more_or_less_than_a_phrase_goes_to_the_brain() {
    for utterance in [
        "",
        "please",
        "okay",
        "right now",
        "don't stop",
        "stop the render at noon",
        "stop cancel",
        "cancel the render",
        "cancel my dentist appointment",
        "mute the music",
        "continue the story about the fox",
        "go on a trip",
        "keep it quiet",
        "what time is it in Tokyo",
        "what time is the meeting",
        "how late is it",
        "what is the time complexity of a merge sort",
        "create a file called hello dot txt",
    ] {
        assert_eq!(resolved(utterance), None, "{utterance}");
    }
}

#[test]
fn it_finds_no_follow_up_and_names_only_the_focused_app() {
    assert_eq!(SliceResolver.follow_up("and the render", &ctx()), FollowUp::None);
    let here = SliceResolver.introspect(&[], &[], &[], Some("Notepad"));
    assert_eq!(here.focused.as_deref(), Some("Notepad"));
    assert_eq!((here.apps.len(), here.skills.len()), (0, 0), "it knows no app and no skill");
}
