//! Invariant 20, speech without the name (BUILD.md sections 2.8 and 4.7), over the running core's
//! inputs and effects:
//!
//! - The judge is asked only while the speech process has one, and only about a turn that has just
//!   ended and was heard live and in quiet from its start to its end: no word heard late, while
//!   muted, in a call or beside other audio. It reads no more than the contract allows.
//! - Words that wait for it are greyed, dropped, joined to a newer turn or on their way to the brain
//!   within [`WAIT_MS`] of the last request about them, and they pass in quiet too. Only a call
//!   drops them, and only the name said alone joins them unseen. When the speech process ends they
//!   are greyed at once. The HUD has one greyed line, so other words greyed in the same step may
//!   have it.
//! - They go to the brain after a yes or a not sure, or once the wait is over, or when another turn
//!   takes them on, and the brain never gets a turn that the judge said no to or that was greyed.
//!
//! It does not follow when only a yes goes on, nor the judge's rest: `eileen-core`'s tests do.
//! Dictation is not built yet.

use std::collections::BTreeSet;

use eileen_contracts::bus::BusEvent;
use eileen_contracts::connectors::{SidecarEvent, SidecarId};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input};
use eileen_contracts::harness::BrainCmd;
use eileen_contracts::hud::HudState;
use eileen_contracts::ids::{Envelope, TurnId};
use eileen_contracts::speech::{
    JUDGE_CHARS, JUDGE_LINES, JudgeState, Judgement, SpeechCmd, VoiceEvent,
};

use super::Violation;

/// How long the core holds words for the judge, ms.
pub(crate) const WAIT_MS: u64 = 600;

/// The most turns that are judged together.
const TURNS_MAX: usize = 3;

/// The turn being heard.
#[derive(Debug, Clone, Copy)]
struct Heard {
    turn: TurnId,
    /// Live and in quiet so far.
    quiet: bool,
}

/// Words that wait for the judge.
#[derive(Debug)]
struct Asked {
    /// The turns in them, the newest last.
    turns: Vec<TurnId>,
    at_ms: u64,
}

impl Asked {
    fn is_about(&self, turn: TurnId) -> bool {
        self.turns.last() == Some(&turn)
    }
}

/// What a step came with, as far as the words that wait go.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum With {
    #[default]
    Other,
    Timer,
    /// The user typed or clicked something.
    Hand,
    TurnEnd {
        name_alone: bool,
    },
    /// The speech process ended.
    ProcessEnd,
}

/// What one step did.
#[derive(Debug, Default)]
struct Step {
    with: With,
    /// The turn that ended with it, if it was heard live and in quiet.
    ended: Option<TurnId>,
    verdict: Option<Judgement>,
    /// The turn that the judge was asked about.
    asks: Option<TurnId>,
    /// Three turns that waited when a fourth ended and did not go on. They have to be greyed.
    full: Option<Vec<TurnId>>,
    /// Words that did not wait were greyed.
    greyed_others: bool,
    /// The turns that were routed, or that the brain got.
    passed: Vec<TurnId>,
    broken: Option<String>,
}

/// Invariant 20 as the run goes on.
#[derive(Debug, Default)]
pub(crate) struct UnnamedWatch {
    muted: bool,
    in_call: bool,
    playing: bool,
    /// What the speech process that runs has said of its judge.
    judge: Option<JudgeState>,
    heard: Option<Heard>,
    asked: Option<Asked>,
    /// The turns that the brain must never get.
    refused: BTreeSet<TurnId>,
    step: Step,
}

impl UnnamedWatch {
    pub(crate) const NAME: &'static str = "unnamed_speech_waits_for_the_judge";

    /// The core started again, with the snapshot's mute. Nothing it held is left, and what the PC is
    /// doing comes as inputs.
    pub(crate) fn core_restarted(&mut self, muted: bool) {
        *self = Self { muted, refused: std::mem::take(&mut self.refused), ..Self::default() };
    }

    const fn is_quiet(&self) -> bool {
        !self.muted && !self.in_call && !self.playing
    }

    /// The step's input, before the core takes it.
    pub(crate) fn input(&mut self, input: &Input) {
        self.step = Step::default();
        if let Input::Voice(event) = input {
            self.voice(event);
        } else if let Input::Timer(_) = input {
            self.step.with = With::Timer;
        } else if let Input::User(_) = input {
            self.step.with = With::Hand;
        } else if let Input::Activity(ActivityEvent::OtherAudio { playing }) = input {
            self.playing = *playing;
        } else if let Input::Activity(ActivityEvent::MicInUseElsewhere(taken)) = input {
            self.in_call = *taken;
        } else if let Input::Sidecar(SidecarId::Speech, SidecarEvent::Exited { .. }) = input {
            self.heard = None;
            self.judge = None;
            self.step.with = With::ProcessEnd;
        }
        self.stays_quiet();
    }

    fn voice(&mut self, event: &VoiceEvent) {
        if let VoiceEvent::SpeechStarted { turn, replayed, .. } = event {
            let known = self.heard.filter(|heard| heard.turn == *turn);
            let quiet = known.is_none_or(|heard| heard.quiet) && !replayed;
            self.heard = Some(Heard { turn: *turn, quiet });
        } else if let VoiceEvent::Judge(state) = event {
            self.judge = Some(*state);
        } else if let VoiceEvent::EndOfTurn { turn, text, .. } = event {
            self.stays_quiet();
            let words = text.get().trim_matches(|c: char| !c.is_alphanumeric());
            let name_alone = words.eq_ignore_ascii_case("Eileen");
            self.step.with = With::TurnEnd { name_alone };
            let heard = self.heard.take_if(|heard| heard.turn == *turn);
            self.step.ended = heard.filter(|heard| heard.quiet).map(|heard| heard.turn);
        } else if let VoiceEvent::Judged { turn, verdict } = event {
            let about = self.asked.as_ref().is_some_and(|asked| asked.is_about(*turn));
            self.step.verdict = about.then_some(*verdict);
        }
    }

    /// Whatever begins while a turn is heard, the whole turn was not heard in quiet.
    const fn stays_quiet(&mut self) {
        let quiet = self.is_quiet();
        if let Some(heard) = self.heard.as_mut() {
            heard.quiet &= quiet;
        }
    }

    /// Follows an effect of the step at `at_ms`.
    pub(crate) fn effect(&mut self, at_ms: u64, effect: &Envelope<Effect>) {
        if let Effect::Speech(SpeechCmd::Judge { turn, said, before }) = &effect.body {
            let lines = before.iter().map(|line| line.text.get());
            let long = |text: &String| text.chars().count() > JUDGE_CHARS;
            if before.len() > JUDGE_LINES || lines.chain([said.get()]).any(long) {
                self.broke(format!("the judge gets more to read about {turn} than it may"));
            }
            self.asks(at_ms, *turn);
        } else if let Effect::Emit(BusEvent::TurnRouted { .. }) = &effect.body {
            if let Some(turn) = effect.ctx.turn {
                self.passes(at_ms, turn);
            }
        } else if let Effect::Brain(BrainCmd::Turn { turn, .. }) = &effect.body {
            self.passes(at_ms, *turn);
        } else if let Effect::Emit(BusEvent::MuteChanged { muted }) = &effect.body {
            self.muted = *muted;
            self.stays_quiet();
        } else if let Effect::Hud(state) = &effect.body {
            self.shows(state);
        }
    }

    fn broke(&mut self, why: String) {
        self.step.broken.get_or_insert(why);
    }

    /// The judge is asked about `turn`, and about the words that wait already with it.
    fn asks(&mut self, at_ms: u64, turn: TurnId) {
        if self.judge != Some(JudgeState::Ready) {
            self.broke(format!("the judge is asked about {turn}, and there is none"));
        }
        if self.step.ended != Some(turn) || !self.is_quiet() {
            self.broke(format!("the judge is asked about {turn}, which was not heard in quiet"));
        }
        let mut turns = self.asked.take().map(|asked| asked.turns).unwrap_or_default();
        if turns.len() >= TURNS_MAX {
            // The HUD shows at the step's end that they were not for Eileen.
            self.step.full = Some(std::mem::take(&mut turns));
        }
        turns.push(turn);
        self.asked = Some(Asked { turns, at_ms });
        self.step.asks = Some(turn);
    }

    /// `turn` goes to the router or the brain.
    fn passes(&mut self, at_ms: u64, turn: TurnId) {
        self.step.passed.push(turn);
        if self.refused.contains(&turn) {
            self.broke(format!("{turn} goes on, which was not for Eileen"));
        }
        let Some(asked) = self.asked.take_if(|asked| asked.is_about(turn)) else { return };
        let waited = at_ms.saturating_sub(asked.at_ms) >= WAIT_MS;
        let may = match self.step.verdict {
            Some(verdict) => verdict != Judgement::No,
            // A fourth turn ends the wait of three.
            None => match self.step.with {
                With::Timer => waited,
                With::TurnEnd { .. } => asked.turns.len() == TURNS_MAX,
                With::Other | With::Hand | With::ProcessEnd => false,
            },
        };
        if !may {
            self.broke(format!("{turn} goes on before the judge has said so"));
        }
        if !self.is_quiet() {
            self.broke(format!("{turn} goes on by the judge's word, and it is not quiet"));
        }
    }

    /// The HUD shows words greyed: nobody gets them, and if they waited, that is over.
    fn shows(&mut self, state: &HudState) {
        let greyed = state.heard.as_ref().filter(|line| line.addressed == Some(false));
        let Some(turn) = greyed.map(|line| line.turn) else { return };
        let newly = self.refused.insert(turn);
        if let Some(asked) = self.asked.take_if(|asked| asked.is_about(turn)) {
            self.refused.extend(asked.turns);
        } else if let Some(full) = self.step.full.take_if(|full| full.last() == Some(&turn)) {
            self.refused.extend(full);
        } else {
            self.step.greyed_others |= newly;
        }
    }

    /// Judges the step that ends at `now_ms`.
    pub(crate) fn check(&mut self, now_ms: u64) -> Result<(), Violation> {
        let mut step = std::mem::take(&mut self.step);
        let broken = step.broken.take().or_else(|| self.waits(now_ms, &step));
        broken.map_or(Ok(()), |why| Err(Violation::new(20, Self::NAME, why)))
    }

    /// What is wrong with the words that still wait after `step`.
    fn waits(&mut self, now_ms: u64, step: &Step) -> Option<String> {
        if let Some(full) = &step.full {
            return Some(format!("{} turns are judged together", full.len() + 1));
        }
        let asked = self.asked.as_ref()?;
        let turn = *asked.turns.last()?;
        if step.asks == Some(turn) {
            return None;
        }
        // The brain says for whom an older turn was at any time, which takes nothing on.
        let passed = !step.passed.is_empty();
        let (ends, joins) = match step.with {
            With::TurnEnd { name_alone } => (passed, name_alone),
            With::Hand => (passed, false),
            With::ProcessEnd => (true, false),
            With::Other | With::Timer => (false, false),
        };
        // A call drops them. The name said alone takes them on under its own turn.
        if self.in_call || (ends && (joins || step.greyed_others)) {
            let asked = self.asked.take()?;
            self.refused.extend(asked.turns);
            return None;
        }
        if ends {
            return Some(format!(
                "{turn} waited for the judge, and nothing says what became of it"
            ));
        }
        if step.verdict.is_some() {
            return Some(format!("the judge has said it, and nothing became of {turn}"));
        }
        if !self.is_quiet() {
            return Some(format!("{turn} still waits for the judge, and it is not quiet"));
        }
        let waited = now_ms.saturating_sub(asked.at_ms);
        (waited > WAIT_MS).then(|| format!("{turn} has waited for the judge for {waited} ms"))
    }
}
