//! What the bypass mode, in which everything is allowed for a while, changes for one agent (BUILD.md
//! sections 2.5 and 2.20): what its model hears of it and when, and whether its session is in the
//! CLI's own bypass. What becomes of a call is not decided here.
//!
//! - **The model hears what has changed, once, and as soon as it can**: beside the result of its
//!   next call, or before its next message where no turn is under way. Of a mode that began and
//!   ended between two calls it hears nothing.
//! - **Only what it has read counts.** Words that went with a call that has no result when its turn
//!   ends, or is interrupted, may be lost, so they go again.
//! - **The words are Eileen's own.** They name the mode when it begins and when it is over, and say
//!   each time what holds from then on. No word of another computer or of an agent is in them.
//! - **The CLI has rules of its own**, which only a session that started under the mode can leave.
//!   Such a one leaves the CLI's bypass with the mode and enters it again. The model of any other
//!   hears that the CLI still refuses a few things, and that a new agent could do them.
//!
//! # Prior art
//!
//! opencode (16cf4bee32, `packages/core/src/session/instruction-state.ts` and
//! `instructions/agent.ts`) keeps what its model was last told, says before each request what
//! differs, in the middle of a turn too, and found that a model drops more than it should unless
//! the end of a mode says what still holds. Codex (f8cc658d46) waits for the next turn, and Gemini
//! CLI (65067659da) writes its system prompt anew. Different here: what an interrupt may have lost
//! is said again, since only the CLI knows what its model has read.

use eileen_contracts::harness::{HookDecision, WorkerCmd};
use eileen_mesh::host::Covered;

use crate::mesh::mode;

/// The bypass mode as one agent has it.
#[derive(Debug)]
pub(in crate::mesh::agent) struct Mode {
    /// Whether the session started so that it can enter the CLI's own bypass.
    can_enter: bool,
    /// Whether it covers the agent, and for how long when that was looked at.
    covered: Covered,
    /// Whether it is on as far as the model knows; `None` when nobody can tell.
    knows: Option<bool>,
    /// The same as the model was told with the answer about the use with this id, whose result has
    /// not come.
    told: Option<(String, bool)>,
}

impl Mode {
    /// For an agent that starts now. Its session starts under the mode if that is `covered`, and
    /// is in the CLI's own bypass before its first turn. No session is resumed yet. Whoever does
    /// that has to say what is true then, since its model still has what it heard before.
    pub(super) fn new(covered: Covered) -> Self {
        Self { can_enter: covered != Covered::No, covered, knows: Some(false), told: None }
    }

    /// Whether everything is allowed.
    pub(super) fn is_on(&self) -> bool {
        self.covered != Covered::No
    }

    /// Whether the session may be in the CLI's own bypass, where the CLI asks for some permissions
    /// by itself.
    pub(in crate::mesh::agent) const fn can_enter(&self) -> bool {
        self.can_enter
    }

    /// The mode is `covered` by now. Gives what the session is told when it begins or is over, if
    /// the session can do anything.
    pub(in crate::mesh::agent) fn turned(&mut self, covered: Covered) -> Option<WorkerCmd> {
        let was_on = self.is_on();
        self.covered = covered;
        let on = self.is_on();
        (self.can_enter && on != was_on).then_some(WorkerCmd::SetBypass { on })
    }

    /// Whether the model has yet to hear that it began or is over.
    pub(in crate::mesh::agent) fn is_news(&self) -> bool {
        let told = self.told.as_ref().map(|(_, on)| *on);
        told.or(self.knows) != Some(self.is_on())
    }

    /// `decision` about the use with the vendor's id `used`, with what its model has not heard yet.
    pub(in crate::mesh::agent) fn beside(
        &mut self,
        decision: HookDecision,
        used: &str,
    ) -> HookDecision {
        if !self.is_news() {
            return decision;
        }
        self.told = Some((used.to_owned(), self.is_on()));
        let news = self.says();
        let after = |words: Option<String>| match words {
            Some(words) => format!("{words}\n\n{news}"),
            None => news.clone(),
        };
        match decision {
            HookDecision::None => HookDecision::Tell { words: after(None) },
            HookDecision::Tell { words } => HookDecision::Tell { words: after(Some(words)) },
            HookDecision::Ask { reason, words } => {
                HookDecision::Ask { reason, words: Some(after(words)) }
            }
            // The model reads this one's reason, and no other words.
            HookDecision::Deny { reason } => HookDecision::Deny { reason: after(Some(reason)) },
        }
    }

    /// `message` for the model, after what it has not heard yet.
    pub(in crate::mesh::agent) fn before(&mut self, message: String) -> String {
        if !self.is_news() {
            return message;
        }
        (self.knows, self.told) = (Some(self.is_on()), None);
        format!("{}\n\n{message}", self.says())
    }

    /// The use with the vendor's id `used` has a result, which the model reads with what it was
    /// told beside it.
    pub(super) fn read(&mut self, used: &str) {
        if let Some((_, on)) = self.told.take_if(|(with, _)| with == used) {
            self.knows = Some(on);
        }
    }

    /// No result comes any more for the uses that have none.
    pub(in crate::mesh::agent) fn lose(&mut self) {
        if self.told.take().is_some() {
            self.knows = None;
        }
    }

    /// What holds now, in words.
    fn says(&self) -> String {
        let time = match self.covered {
            Covered::No => return format!("{FROM}: {OVER}"),
            Covered::For(left) => format!("for {} from now", mode::left(left)),
            Covered::UntilOff => "until they turn it off".to_owned(),
        };
        let clis = if self.can_enter { "" } else { THE_CLIS };
        format!("{FROM}: {BEGINS}, {time}. {ON}{clis}")
    }
}

/// Who says it, since it stands among the words of others.
const FROM: &str = "Eileen, which runs this session";
const BEGINS: &str = "the person you work for has turned on the bypass mode for you";
/// What holds while it is on.
const ON: &str = "While it is on, everything is allowed: what needed their yes has it, and what was \
                  refused can run. So nothing waits for them, and what you do is left to your own \
                  judgment. They are asked only before a disk or a home folder is wiped, and Eileen's \
                  own files stay closed. A choice that is theirs is still theirs, and ask_user reaches \
                  them. Eileen says when the mode is over.";
/// What does not change with it in a session that cannot enter the CLI's own bypass.
const THE_CLIS: &str = " Claude Code itself still refuses a few things in this session. An agent that \
                        is started now could do them.";
/// What holds once it is over.
const OVER: &str = "the bypass mode is over. What needs the person's yes waits for one again, and \
                    what is refused to every agent is refused again, also where the same ran while \
                    the mode was on. The task has not changed. What needed nobody's yes before still \
                    needs none.";

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eileen_contracts::harness::MAX_HOOK_WORDS;

    use super::*;

    const HOUR: Covered = Covered::For(Duration::from_hours(1));

    /// What the model hears beside the result of use `used`, if anything.
    fn hears(mode: &mut Mode, used: &str) -> Option<String> {
        match mode.beside(HookDecision::None, used) {
            HookDecision::None => None,
            HookDecision::Tell { words } => Some(words),
            other @ (HookDecision::Ask { .. } | HookDecision::Deny { .. }) => {
                panic!("nobody decided that: {other:?}")
            }
        }
    }

    fn begins(words: Option<String>) -> bool {
        words.unwrap().starts_with(&format!("{FROM}: {BEGINS}, for 1 hour from now. {ON}"))
    }

    fn is_over(words: Option<String>) -> bool {
        words.unwrap() == format!("{FROM}: {OVER}")
    }

    /// An agent that started under the rules and has the mode now.
    fn covered() -> Mode {
        let mut mode = Mode::new(Covered::No);
        assert!(!mode.is_on() && !mode.is_news());
        mode.turned(HOUR);
        assert!(mode.is_on() && mode.is_news());
        mode
    }

    #[test]
    fn a_change_is_said_once_beside_the_next_result() {
        let mut mode = covered();
        assert!(begins(hears(&mut mode, "1")));
        assert_eq!(hears(&mut mode, "2"), None, "its result has not come yet");
        mode.read("1");
        assert_eq!(hears(&mut mode, "3"), None);
        mode.turned(Covered::No);
        assert!(is_over(hears(&mut mode, "4")));
        mode.read("4");
        assert_eq!(hears(&mut mode, "5"), None);
        assert_eq!(mode.before("Go on.".to_owned()), "Go on.");
    }

    #[test]
    fn what_began_and_ended_unheard_is_not_said() {
        let mut mode = covered();
        mode.turned(Covered::No);
        assert_eq!(hears(&mut mode, "1"), None);
        mode.turned(HOUR);
        assert!(begins(hears(&mut mode, "2")));
        // It may be reading that right now.
        mode.turned(Covered::No);
        assert!(is_over(hears(&mut mode, "3")));
        mode.read("2");
        assert_eq!(hears(&mut mode, "4"), None, "the last that it was told counts");
        mode.read("3");
        assert_eq!(hears(&mut mode, "5"), None);
    }

    #[test]
    fn words_that_may_be_lost_go_again() {
        let mut mode = covered();
        assert!(begins(hears(&mut mode, "1")));
        mode.read("another");
        mode.lose();
        assert!(begins(hears(&mut mode, "2")));
        mode.lose();
        mode.turned(Covered::No);
        let message = mode.before("Go on.".to_owned());
        assert_eq!(message, format!("{FROM}: {OVER}\n\nGo on."), "it may have read of the start");
        mode.lose();
        assert_eq!(hears(&mut mode, "3"), None, "a message is not lost");
    }

    #[test]
    fn the_words_go_with_every_decision_and_leave_it_as_it_was() {
        let words = hears(&mut covered(), "1").unwrap();
        let [why, first] = ["Why.", "First."].map(str::to_owned);
        for (decision, with) in [
            (
                HookDecision::Ask { reason: why.clone(), words: None },
                HookDecision::Ask { reason: why.clone(), words: Some(words.clone()) },
            ),
            (
                HookDecision::Ask { reason: why.clone(), words: Some(first.clone()) },
                HookDecision::Ask {
                    reason: why.clone(),
                    words: Some(format!("{first}\n\n{words}")),
                },
            ),
            (
                HookDecision::Tell { words: first.clone() },
                HookDecision::Tell { words: format!("{first}\n\n{words}") },
            ),
            (
                HookDecision::Deny { reason: why.clone() },
                HookDecision::Deny { reason: format!("{why}\n\n{words}") },
            ),
        ] {
            assert_eq!(covered().beside(decision, "1"), with);
        }
    }

    #[test]
    fn only_a_session_that_started_under_the_mode_enters_the_clis_bypass() {
        let mut outside = Mode::new(Covered::No);
        assert!(!outside.can_enter());
        assert_eq!(outside.turned(HOUR), None);
        assert!(hears(&mut outside, "1").unwrap().ends_with(&format!("{ON}{THE_CLIS}")));
        assert_eq!(outside.turned(Covered::No), None);

        let mut under = Mode::new(HOUR);
        assert!(under.can_enter() && under.is_on());
        let message = under.before("Fix it.".to_owned());
        assert!(message.ends_with(&format!("{ON}\n\nFix it.")), "{message}");
        assert_eq!(under.turned(Covered::UntilOff), None, "it goes on, for longer");
        assert_eq!(hears(&mut under, "1"), None);
        assert_eq!(under.turned(Covered::No), Some(WorkerCmd::SetBypass { on: false }));
        assert_eq!(under.turned(Covered::No), None);
        assert!(is_over(hears(&mut under, "2")));
        assert_eq!(under.turned(HOUR), Some(WorkerCmd::SetBypass { on: true }));
        assert!(hears(&mut under, "3").unwrap().ends_with(ON));
    }

    #[test]
    fn the_words_say_for_how_long_and_fit_beside_an_answer() {
        let minutes = |minutes| Covered::For(Duration::from_mins(minutes));
        for (covered, time) in [
            (HOUR, "for you, for 1 hour from now. "),
            (minutes(42), "for you, for 42 minutes from now. "),
            (Covered::UntilOff, "for you, until they turn it off. "),
            (minutes(u64::from(u32::MAX) / 60), "for you, for "),
        ] {
            let mut mode = Mode::new(Covered::No);
            mode.turned(covered);
            let words = hears(&mut mode, "1").unwrap();
            assert!(words.contains(time), "{words}");
            assert!(words.chars().count() <= MAX_HOOK_WORDS, "{words}");
        }
        assert!(format!("{FROM}: {OVER}").chars().count() <= MAX_HOOK_WORDS);
    }
}
