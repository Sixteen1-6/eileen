//! Eileen's intent resolver (BUILD.md sections 2.4 and 3.3.10): L1 (the command grammar, then
//! learned templates), L2 (lexical and semantic matching for hints and confirmed phrasings) and
//! L3 (the brain), the follow-up feature against Eileen's last turn, and [`introspect`]. Pure and
//! deterministic. The first slice recognises the fixed safety and control phrases and the time
//! question. The interface to the core is the `IntentResolver` port.
//!
//! # Owns
//!
//! - [`Resolver`], the implementation of `eileen_contracts::ports::IntentResolver`, and the
//!   [`Grammar`] with its golden file.
//! - [`introspect`]: what Eileen can do here, each app's routes ranked.
//! - The `command_grammar` fuzz target's entry (`fuzz_entry`).
//!
//! # Does not own
//!
//! - The template grammar (`eileen-skills::template`), the embedding model (`eileen-speech`),
//!   or acting on a resolution (`eileen-core`).
//!
//! # Invariants
//!
//! - Precedence: safety and control, then the built-in grammar, then learned templates (WP7
//!   acceptance 3: a template that shadows "stop" or "undo that" is rejected).
//! - Every content word must match. The core counts a command as addressed, so even a single
//!   extra word can matter (`tests::negative_controls_reach_the_brain`).
//! - Pure: no IO, no clock, no native library (check 24).
//!
//! # Boundaries
//!
//! - For `eileen-core` through the port, and for `eileen-sim`. WP7's first pull request
//!   replaces WP2's slice resolver in the composition root once live S1 passes.
//! - May depend on `eileen-skills`, `eileen-contracts` and `eileen-stdx`.
//! - Must not depend on `eileen-core` (it calls the port), `eileen-speech` (embeddings arrive as
//!   vectors), `eileen-trace` (the crate logs nothing) or rmcp, nor know vendor CLI flags
//!   (section 3.1); nor on a native library or anything that can hang (check 24), or a `-win` or
//!   `-linux` crate (check 15).
//! - Wire types: none of its own; resolutions are contract types.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-intent`.
//! - Layers: the golden file in `src/tests/golden.rs` and the `command_grammar` fuzz target,
//!   whose seeds replay in `it::fuzz_corpus`. Latency tests follow with the skill matcher.
//! - A bug here starts as a phrase that reached the brain when the grammar has it, or the
//!   reverse.
//!
//! # Traps
//!
//! - Slot resolvers must return `Ambiguous` for bare numbers and times without units. Replay
//!   must never run on an ambiguous slot (WP7 acceptance 3).
//! - A confirmed L2 phrasing runs directly only when its target has no slots and every entity
//!   name matches; otherwise it is a hint.
//!
//! # Logs and tracing
//!
//! - None: the crate is pure.
//!
//! # Do not change without a decision record
//!
//! - The grammar's precedence and the port's signature (section 3.3.15).

#![forbid(unsafe_code)]

#[doc(hidden)]
pub mod fuzz_entry;

use eileen_contracts::connectors::AppCapability;
use eileen_contracts::intent::{
    Capabilities, CoreCommand, FollowUp, Resolution, ResolveCtx, SlotValues,
};
use eileen_contracts::learn::{ForgetTarget, PhrasingFact, RouteStat, SkillMeta};
use eileen_contracts::ports::IntentResolver;
use eileen_contracts::tools::ToolSpec;

/// The command grammar of section 2.4, in precedence order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Grammar;

impl Grammar {
    const FIXED: &[(&str, CoreCommand)] = &[
        // Safety and control always come first.
        ("mute", CoreCommand::Mute),
        ("unmute", CoreCommand::Unmute),
        ("stop", CoreCommand::Stop),
        ("cancel", CoreCommand::Cancel { job: None }),
        ("cancel that", CoreCommand::Cancel { job: None }),
        ("go on", CoreCommand::GoOn),
        ("continue", CoreCommand::GoOn),
        ("that was for you", CoreCommand::ThatWasForYou),
        ("undo that", CoreCommand::Undo),
        ("that wasn't a fact", CoreCommand::UndoFact),
        ("forget that", CoreCommand::Forget(ForgetTarget::LastUsed)),
        ("something went wrong", CoreCommand::SomethingWentWrong),
        ("save that as a test", CoreCommand::SaveScenario),
        ("stop recording", CoreCommand::StopRecording),
        ("off the record", CoreCommand::OffTheRecord(true)),
        ("pause the agents", CoreCommand::PauseAgents),
        // Built-in commands.
        ("what time is it", CoreCommand::WhatTime),
    ];

    /// Match both ends of the utterance. In particular, "stop" must leave "stop recording"
    /// for its own entry, and neither may claim the first half of a longer request.
    fn fixed(utterance: &str) -> Option<CoreCommand> {
        let mut words = utterance
            .split_whitespace()
            .map(|word| word.trim_matches(['.', ',', '!', '?']))
            .filter(|word| {
                !word.is_empty()
                    && !["uh", "um", "please"]
                        .iter()
                        .any(|filler| word.eq_ignore_ascii_case(filler))
            })
            .peekable();
        // Skip leading fillers once, even for a long transcript of hesitations.
        words.peek()?;
        for (phrase, command) in Self::FIXED {
            let mut input = words.clone();
            let matched = phrase
                .split_ascii_whitespace()
                .all(|literal| input.next().is_some_and(|word| matches_literal(word, literal)));
            if matched && input.next().is_none() {
                return Some(command.clone());
            }
        }
        None
    }
}

/// Keep punctuation inside a word significant, including the apostrophe in "wasn't".
fn matches_literal(word: &str, literal: &str) -> bool {
    word.chars().map(|c| if c == '’' { '\'' } else { c.to_ascii_lowercase() }).eq(literal.chars())
}

/// Resolves known phrases locally and leaves unmatched requests to the brain.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Resolver;

impl Resolver {
    /// A resolver for `grammar`.
    #[must_use]
    pub const fn new(_grammar: Grammar) -> Self {
        Self
    }

    /// Rebuilds the indexes from the current skills and phrasings. Fixed phrases need no index.
    #[expect(clippy::unused_self, reason = "section 3.3.10's signature until the skill matcher")]
    pub const fn rebuild(&mut self, _skills: &[SkillMeta], _phrasings: &[PhrasingFact]) {}

    /// L1 fixed phrases. The core handles the assistant's name and decides whether to act.
    #[must_use]
    #[expect(
        clippy::unused_self,
        clippy::trivially_copy_pass_by_ref,
        reason = "section 3.3.10 takes &self even while the grammar is static"
    )]
    pub fn resolve(&self, utterance: &str, _ctx: &ResolveCtx) -> Resolution {
        if let Some(command) = Grammar::fixed(utterance) {
            return Resolution::Command { command, slots: SlotValues::new() };
        }
        Resolution::Brain { depth: None, addressee_unsure: false }
    }

    /// L2 defers to L1 until the semantic matcher is available.
    #[must_use]
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "section 3.3.10 takes &self even while the grammar is static"
    )]
    pub fn resolve_semantic(
        &self,
        utterance: &str,
        _embedding: &[f32],
        ctx: &ResolveCtx,
    ) -> Resolution {
        self.resolve(utterance, ctx)
    }

    /// The conversation window's follow-up feature (section 2.8 rule 3). The stub finds none.
    #[must_use]
    #[expect(
        clippy::unused_self,
        clippy::trivially_copy_pass_by_ref,
        reason = "section 3.3.10's signature; the stub finds no follow-up"
    )]
    pub const fn follow_up(&self, _utterance: &str, _ctx: &ResolveCtx) -> FollowUp {
        FollowUp::None
    }
}

impl IntentResolver for Resolver {
    fn rebuild(&mut self, skills: &[SkillMeta], phrasings: &[PhrasingFact]) {
        Self::rebuild(self, skills, phrasings);
    }

    fn resolve(&self, utterance: &str, ctx: &ResolveCtx) -> Resolution {
        Self::resolve(self, utterance, ctx)
    }

    fn resolve_semantic(&self, utterance: &str, embedding: &[f32], ctx: &ResolveCtx) -> Resolution {
        Self::resolve_semantic(self, utterance, embedding, ctx)
    }

    fn follow_up(&self, utterance: &str, ctx: &ResolveCtx) -> FollowUp {
        Self::follow_up(self, utterance, ctx)
    }

    fn introspect(
        &self,
        tools: &[ToolSpec],
        app_caps: &[AppCapability],
        routes: &[RouteStat],
        focused: Option<&str>,
    ) -> Capabilities {
        introspect(tools, app_caps, &[], routes, focused)
    }
}

/// What Eileen can do here: each app's routes ranked by their declared rungs and the recorded
/// route statistics (`eileen_skills::routes::rank`), and the learned skills that apply. The stub
/// names the focused app and ranks nothing.
#[must_use]
pub fn introspect(
    _tools: &[ToolSpec],
    _app_caps: &[AppCapability],
    _skills: &[SkillMeta],
    _routes: &[RouteStat],
    focused: Option<&str>,
) -> Capabilities {
    Capabilities { focused: focused.map(str::to_owned), apps: Vec::new(), skills: Vec::new() }
}

#[cfg(test)]
mod tests {
    mod controls;
    mod golden;

    use std::collections::BTreeSet;

    use eileen_contracts::intent::{CoreCommand, FollowUp, Resolution, ResolveCtx, SlotValues};
    use eileen_contracts::ports::IntentResolver;

    use super::{Grammar, Resolver};

    fn ctx() -> ResolveCtx {
        ResolveCtx {
            focused_app: Some("notepad".to_owned()),
            media_active: false,
            dictation: false,
            awaiting: None,
            assistant_name: "Eileen".to_owned(),
            monitors: 1,
            media_history: Vec::new(),
            last_turn: None,
        }
    }

    fn check(utterance: &str, expected: &Resolution) {
        let resolver: &dyn IntentResolver = &Resolver::new(Grammar);
        let ctx = ctx();
        assert_eq!(&resolver.resolve(utterance, &ctx), expected, "{utterance:?}");
        assert_eq!(&resolver.resolve_semantic(utterance, &[0.5], &ctx), expected, "{utterance:?}");
        assert_eq!(resolver.follow_up(utterance, &ctx), FollowUp::None, "{utterance:?}");
    }

    #[test]
    fn fixed_controls_and_time_resolve_without_slots() {
        for (phrase, _) in Grammar::FIXED {
            assert!(
                golden::FIXED.iter().any(|(known, ..)| known == phrase),
                "{phrase:?} needs a golden case and ten paraphrases"
            );
        }
        for (phrase, command, _) in golden::FIXED {
            let expected =
                Resolution::Command { command: command.clone(), slots: SlotValues::new() };
            check(phrase, &expected);
            check(&format!("  Uh, {}!  ", phrase.to_uppercase()), &expected);
        }
    }

    #[test]
    fn unconfirmed_paraphrases_reach_the_brain() {
        let brain = Resolution::Brain { depth: None, addressee_unsure: false };
        let mut seen = BTreeSet::new();
        for (phrase, _, paraphrases) in golden::FIXED {
            for utterance in paraphrases {
                assert!(seen.insert(utterance), "{phrase:?} repeats {utterance:?}");
                check(utterance, &brain);
            }
        }
    }

    #[test]
    fn negative_controls_reach_the_brain() {
        let negative = |utterance: &str| {
            for (phrase, _, paraphrases) in golden::FIXED {
                assert!(
                    !paraphrases.contains(&utterance),
                    "{phrase:?} counts the negative control {utterance:?} as a paraphrase"
                );
            }
            check(utterance, &Resolution::Brain { depth: None, addressee_unsure: false });
        };
        for (phrase, ..) in golden::FIXED {
            negative(&format!("don't {phrase}"));
            negative(&format!("{phrase} and open the file"));
        }
        for utterance in controls::CASES {
            negative(utterance);
        }
    }

    #[test]
    fn fillers_and_punctuation_leave_content_words_intact() {
        for (utterance, command) in [
            ("What\tTIME, um, is it?", CoreCommand::WhatTime),
            ("Stop, please!", CoreCommand::Stop),
            ("That wasn’t a fact.", CoreCommand::UndoFact),
        ] {
            check(utterance, &Resolution::Command { command, slots: SlotValues::new() });
        }
        let brain = Resolution::Brain { depth: None, addressee_unsure: false };
        for utterance in [
            "",
            "   ",
            "uh, um...",
            "stop recording and send it",
            "stopwatch",
            "stop \u{200b} recording",
            "stop +",
            "go-on",
            "what date is it?",
            "open the file I was working on",
            "go to 15:30 and make the face less blurry",
        ] {
            check(utterance, &brain);
        }
    }

    #[test]
    fn the_stub_introspection_names_the_focused_app() {
        let capabilities = Resolver::new(Grammar).introspect(&[], &[], &[], Some("notepad"));
        assert_eq!(capabilities.focused.as_deref(), Some("notepad"), "the focused app");
        assert!(capabilities.apps.is_empty(), "nothing ranked yet");
    }
}
