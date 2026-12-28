//! The judge of speech without the name, as the simulated speech process has it (BUILD.md section
//! 2.8, "Speech without the name"): loaded some seconds after the process is up, or missing, and
//! quick, slow or silent when it is asked. What it answers has nothing to do with the words, since
//! the core has to do the right thing with any answer.

use eileen_contracts::connectors::SidecarEvent;
use eileen_contracts::core_io::Input;
use eileen_contracts::ids::TurnId;
use eileen_contracts::speech::{JudgeState, Judgement, SpeechCmd, VoiceEvent};
use eileen_stdx::rng::CoreRng;

use super::Due;

/// How long its model loads after the process is up, ms.
const LOAD_MS: u64 = 2_000;
/// How long an answer takes at most, ms: from a quick judge, and from a slow one, which the core
/// does not wait for each time.
const QUICK_MS: u64 = 300;
const SLOW_MS: u64 = 1_500;

/// The judge. A world has none until it is given one.
#[derive(Debug, Default)]
pub enum Judge {
    /// The process has no judge and says nothing about one.
    #[default]
    None,
    /// Everything about it is drawn from these numbers.
    Drawn(CoreRng, Speed),
    /// It is there and gives one answer to everything, after so many milliseconds.
    Says(Judgement, u64),
}

/// How a drawn judge answers since it was loaded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Speed {
    /// Each time within `QUICK_MS`.
    #[default]
    Quick,
    /// Within `SLOW_MS`, or not at all.
    Slow,
}

impl Judge {
    /// A judge drawn from `rng`.
    #[must_use]
    pub fn drawn(rng: CoreRng) -> Self {
        Self::Drawn(rng, Speed::default())
    }

    /// The world delivered `event` from the process: once it is up, the judge loads.
    pub fn delivered(&mut self, now_ms: u64, event: &SidecarEvent, due: &mut Due) {
        let SidecarEvent::Ready { .. } = event else { return };
        let state = match self {
            Self::None => return,
            Self::Says(..) => JudgeState::Ready,
            Self::Drawn(rng, speed) => {
                *speed = if rng.chance(1, 2) { Speed::Slow } else { Speed::Quick };
                match rng.below(8) {
                    0 => JudgeState::FilesMissing,
                    1 => JudgeState::NotLoaded,
                    _ => JudgeState::Ready,
                }
            }
        };
        due.schedule(now_ms.saturating_add(LOAD_MS), Input::Voice(VoiceEvent::Judge(state)));
    }

    /// The core sent `cmd` to the process while it is up.
    pub fn command(&mut self, now_ms: u64, cmd: &SpeechCmd, due: &mut Due) {
        let SpeechCmd::Judge { turn, .. } = cmd else { return };
        if let Some((verdict, after)) = self.answers() {
            due.schedule(now_ms.saturating_add(after), judged(*turn, verdict));
        }
    }

    /// Its next answer, and how long it takes over it, ms; `None` when it never comes.
    fn answers(&mut self) -> Option<(Judgement, u64)> {
        match self {
            Self::None => None,
            Self::Says(verdict, after) => Some((*verdict, *after)),
            Self::Drawn(rng, speed) => {
                let verdict = match rng.below(4) {
                    0 | 1 => Judgement::No,
                    2 => Judgement::Unsure,
                    _ => Judgement::Yes,
                };
                match speed {
                    Speed::Quick => Some((verdict, rng.below(QUICK_MS))),
                    Speed::Slow if rng.chance(1, 5) => None,
                    Speed::Slow => Some((verdict, rng.below(SLOW_MS))),
                }
            }
        }
    }
}

const fn judged(turn: TurnId, verdict: Judgement) -> Input {
    Input::Voice(VoiceEvent::Judged { turn, verdict })
}
