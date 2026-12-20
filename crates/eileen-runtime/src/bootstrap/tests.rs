//! Every phrase, and what is nearly one.

use eileen_contracts::intent::{CoreCommand, FollowUp, LastTurnRefs, Resolution, ResolveCtx};
use eileen_contracts::ports::IntentResolver;

use super::SliceResolver;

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
fn every_phrase_is_its_command() {
    for (command, phrases) in [
        (CoreCommand::Mute, "mute, mute yourself, mute the mic, mute the microphone"),
        (CoreCommand::Unmute, "unmute, un mute, unmute yourself, unmute the mic"),
        (CoreCommand::Unmute, "unmute the microphone"),
        (CoreCommand::Stop, "stop, stop it, stop that, stop talking, stop speaking"),
        (CoreCommand::Stop, "silence, quiet, be quiet, never mind, nevermind"),
        (CoreCommand::Cancel { job: None }, "cancel, cancel that, cancel the job, cancel that job"),
        (CoreCommand::Cancel { job: None }, "cancel the task, cancel that task"),
        (CoreCommand::GoOn, "go on, continue"),
        (CoreCommand::WhatTime, "what time is it, what's the time, what is the time"),
        (CoreCommand::WhatTime, "tell me the time"),
    ] {
        for phrase in phrases.split(", ") {
            assert_eq!(resolved(phrase).as_ref(), Some(&command), "{phrase}");
        }
    }
}

#[test]
fn a_phrase_is_known_as_people_say_it_and_a_recognizer_or_a_keyboard_writes_it() {
    for (utterance, command) in [
        ("Stop.", CoreCommand::Stop),
        ("STOP!", CoreCommand::Stop),
        ("Stop, stop, stop!", CoreCommand::Stop),
        ("Stop-stop!", CoreCommand::Stop),
        ("Stop! No! Stop!", CoreCommand::Stop),
        ("Hey Eileen, stop.", CoreCommand::Stop),
        ("Stop, Aileen, stop!", CoreCommand::Stop),
        ("Um, stop.", CoreCommand::Stop),
        ("No, stop.", CoreCommand::Stop),
        ("Hey, stop!", CoreCommand::Stop),
        ("Just stop.", CoreCommand::Stop),
        ("Stop. Stop talking.", CoreCommand::Stop),
        ("Stop it, stop!", CoreCommand::Stop),
        ("Stop, please, stop.", CoreCommand::Stop),
        ("Oh, never mind.", CoreCommand::Stop),
        ("Okay, stop talking, please.", CoreCommand::Stop),
        ("stop right now", CoreCommand::Stop),
        ("'Stop'", CoreCommand::Stop),
        ("Silence!", CoreCommand::Stop),
        ("Please go on.", CoreCommand::GoOn),
        ("Yeah, go on.", CoreCommand::GoOn),
        ("Cancel that, please.", CoreCommand::Cancel { job: None }),
        ("No, cancel that.", CoreCommand::Cancel { job: None }),
        ("What\u{2019}s the time?", CoreCommand::WhatTime),
        ("whats the time", CoreCommand::WhatTime),
        ("  what time is it   right now? ", CoreCommand::WhatTime),
        ("Mute.", CoreCommand::Mute),
        ("Un-mute.", CoreCommand::Unmute),
    ] {
        assert_eq!(resolved(utterance), Some(command), "{utterance}");
    }
}

#[test]
fn a_filler_changes_nothing_anywhere_around_a_phrase() {
    let fillers =
        "um uh er erm ah oh hey hmm yes yeah well so okay ok alright right just please now";
    for filler in fillers.split(' ') {
        let said = format!("{filler}, cancel, {filler}, cancel {filler}");
        assert_eq!(resolved(&said), Some(CoreCommand::Cancel { job: None }), "{said}");
        assert_eq!(resolved(filler), None, "{filler}");
    }
}

#[test]
fn anything_more_or_less_than_a_phrase_is_for_the_brain() {
    for utterance in [
        "",
        "please",
        "okay",
        "no, no, no",
        "right now",
        "don't stop",
        "stop the render at noon",
        "stop by the store",
        "stop cancel",
        "We'll stop.",
        "we\u{2019}ll cancel that",
        "Cancel that? No.",
        "Unmute? No, no.",
        "Eileen",
        "cancel it",
        "cancel the render",
        "cancel my dentist appointment",
        "mute the music",
        "continue the story about the fox",
        "keep going",
        "go on a trip",
        "keep it quiet",
        "what time is it in Tokyo",
        "what time is the meeting",
        "what's the right time",
        "how late is it",
        "what is the time complexity of a merge sort",
        "create a file called hello dot txt",
        "\u{441}\u{442}\u{43e}\u{43f}",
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
