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
use eileen_core::sounds_like;

/// What the minimal core answers without the brain, and the ways to say each. The utterance has to be nothing else, because a full command needs no name to be
/// obeyed (section 2.8, rule 4): one word more ("stop the render at noon") and it is for the
/// brain, if it is for Eileen at all.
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
            "cancel that",
            "cancel the job",
            "cancel that job",
            "cancel the task",
            "cancel that task",
        ],
    ),
    (CoreCommand::GoOn, &["go on", "continue"]),
    (
        CoreCommand::WhatTime,
        &[
            "what time is it",
            "what's the time",
            "whats the time",
            "what is the time",
            "tell me the time",
        ],
    ),
];

/// Words that mean nothing before, after or between a command's phrases (section 2.4's fillers).
/// Eileen's name is one too, and so is "no", except after a command it takes back.
const FILLERS: &[&str] = &[
    "um", "uh", "er", "erm", "ah", "oh", "hey", "hmm", "yes", "yeah", "well", "so", "okay", "ok",
    "alright", "right", "just", "please", "now",
];

/// Slice S1's resolver: the safety and control phrases the minimal core handles and "what time
/// is it". Everything else is the brain's, which the core asks when it was said to Eileen; a job
/// cancelled by its name is too, because only the brain can tell "cancel the render" from "cancel
/// my appointment". It keeps nothing and finds no follow-up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SliceResolver;

impl IntentResolver for SliceResolver {
    fn rebuild(&mut self, _: &[SkillMeta], _: &[PhrasingFact]) {}

    fn resolve(&self, utterance: &str, ctx: &ResolveCtx) -> Resolution {
        command(utterance, &ctx.assistant_name)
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

/// The command `utterance` is, in any case and punctuation, however often and in however many
/// ways it is said ("No, stop. Stop talking!"). Two commands at once are none.
fn command(utterance: &str, name: &str) -> Option<CoreCommand> {
    let text = utterance.replace('\u{2019}', "'").to_lowercase();
    let said: Vec<&str> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .map(|word| word.trim_matches('\''))
        .filter(|word| !word.is_empty())
        .collect();
    let name = name.to_lowercase();
    PHRASES
        .iter()
        .map(|(it, ways)| (it, is_only(&said, ways, &name, *it == CoreCommand::Stop)))
        .find(|(_, is_it)| *is_it)
        .map(|(it, _)| it.clone())
}

/// Whether `said` is one or more of `ways`, with nothing but fillers and the `name` around them.
/// A "no" after one of them takes it back ("Cancel that? No."), unless it `insists`.
fn is_only(mut said: &[&str], ways: &[&str], name: &str, insists: bool) -> bool {
    let mut found = false;
    while let [word, rest @ ..] = said {
        let after = ways
            .iter()
            .filter_map(|way| without(said, way, |word, part| word == part))
            .min_by_key(|rest| rest.len());
        if let Some(after) = after {
            found = true;
            said = after;
        } else if FILLERS.contains(word) || (*word == "no" && (insists || !found)) {
            said = rest;
        } else if let Some(after) = without(said, name, sounds_like) {
            said = after;
        } else {
            return false;
        }
    }
    found
}

/// `said` after the words of `way`, if it begins with them.
fn without<'a, 'b>(
    said: &'a [&'b str],
    way: &str,
    same: fn(&str, &str) -> bool,
) -> Option<&'a [&'b str]> {
    way.split(' ').try_fold(said, |said, word| {
        let (first, rest) = said.split_first()?;
        same(first, word).then_some(rest)
    })
}

#[cfg(test)]
mod tests;
