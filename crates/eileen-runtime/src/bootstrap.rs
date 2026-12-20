//! What `eileen run` uses until the crate that owns a part builds it (BUILD.md section 6.4).
//!
//! [`SliceResolver`] is the only one: slice S1's intent resolver. `eileen-intent` replaces it,
//! and this module goes, with WP7's first pull request.

use eileen_contracts::connectors::AppCapability;
use eileen_contracts::intent::{
    Capabilities, CoreCommand, FollowUp, Resolution, ResolveCtx, SlotValues,
};
use eileen_contracts::learn::{PhrasingFact, RouteStat, SkillMeta};
use eileen_contracts::ports::IntentResolver;
use eileen_contracts::tools::ToolSpec;

/// What the minimal core answers without the brain, and the ways to say each. The whole
/// utterance has to be one of them, because a full command needs no name to be obeyed
/// (section 2.8, rule 4): one word more ("stop the render at noon") and the brain hears it.
const PHRASES: &[(CoreCommand, &[&str])] = &[
    (CoreCommand::Mute, &["mute", "mute yourself", "mute the mic", "mute the microphone"]),
    (
        CoreCommand::Unmute,
        &["unmute", "un mute", "unmute yourself", "unmute the mic", "unmute the microphone"],
    ),
    (
        CoreCommand::Stop,
        &[
            "stop",
            "stop it",
            "stop that",
            "stop talking",
            "stop speaking",
            "silence",
            "quiet",
            "be quiet",
            "never mind",
            "nevermind",
        ],
    ),
    (
        CoreCommand::Cancel { job: None },
        &[
            "cancel",
            "cancel it",
            "cancel that",
            "cancel this",
            "cancel the job",
            "cancel that job",
            "cancel the task",
            "cancel that task",
        ],
    ),
    (CoreCommand::GoOn, &["go on", "continue", "carry on", "keep going"]),
    (
        CoreCommand::WhatTime,
        &["what time is it", "what's the time", "what is the time", "tell me the time"],
    ),
];

/// Words that may come before a phrase and change nothing.
const BEFORE: &[&[&str]] = &[&["please"], &["okay"], &["ok"]];

/// Words that may come after one.
const AFTER: &[&[&str]] = &[&["please"], &["right", "now"], &["now"]];

/// Slice S1's resolver: the safety and control phrases the minimal core handles and "what time
/// is it". Everything else goes to the brain, a job cancelled by its name included, because
/// only the brain can tell "cancel the render" from "cancel my appointment". It keeps nothing
/// and finds no follow-up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SliceResolver;

impl IntentResolver for SliceResolver {
    fn rebuild(&mut self, _: &[SkillMeta], _: &[PhrasingFact]) {}

    fn resolve(&self, utterance: &str, _: &ResolveCtx) -> Resolution {
        command(utterance)
            .map_or(Resolution::Brain { depth: None, addressee_unsure: false }, |command| {
                Resolution::Command { command, slots: SlotValues::new() }
            })
    }

    fn resolve_semantic(&self, utterance: &str, _: &[f32], ctx: &ResolveCtx) -> Resolution {
        self.resolve(utterance, ctx)
    }

    fn follow_up(&self, _: &str, _: &ResolveCtx) -> FollowUp {
        FollowUp::None
    }

    fn introspect(
        &self,
        _: &[ToolSpec],
        _: &[AppCapability],
        _: &[RouteStat],
        focused: Option<&str>,
    ) -> Capabilities {
        Capabilities { focused: focused.map(str::to_owned), apps: Vec::new(), skills: Vec::new() }
    }
}

/// The command `utterance` is, in any case and punctuation, with a courtesy around it or said
/// several times over ("stop, stop, stop"). A hyphen joins its word ("un-mute").
fn command(utterance: &str) -> Option<CoreCommand> {
    let text = utterance.replace('\u{2019}', "'").replace('-', "").to_lowercase();
    let said: Vec<&str> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .map(|word| word.trim_matches('\''))
        .filter(|word| !word.is_empty())
        .collect();
    let said = bare(&said);
    let is_said = |phrase: &&str| {
        let phrase: Vec<&str> = phrase.split(' ').collect();
        !said.is_empty()
            && said.len().is_multiple_of(phrase.len())
            && said.chunks(phrase.len()).all(|part| part == phrase)
    };
    PHRASES.iter().find(|(_, ways)| ways.iter().any(is_said)).map(|(it, _)| it.clone())
}

/// `said` without the courtesies at either end.
fn bare<'a, 'b>(mut said: &'a [&'b str]) -> &'a [&'b str] {
    loop {
        let before = BEFORE.iter().find_map(|words| said.strip_prefix(*words));
        let shorter = before.or_else(|| AFTER.iter().find_map(|words| said.strip_suffix(*words)));
        let Some(shorter) = shorter else { return said };
        said = shorter;
    }
}

#[cfg(test)]
mod tests;
