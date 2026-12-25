//! Smart Turn v3.2 as the end-of-turn vote (BUILD.md section 2.8): from the turn's last 8 s of
//! sound, whether the speaker has finished. [`Judge`] is one vote, tested without a model through
//! [`Network`]; `session` runs the real one. The words are `turn`'s part; this model hears only
//! the sound.
//!
//! **The threshold.** [`COMPLETE_PCT`] is 90, where the model's own demo, Pipecat and nearly
//! everyone else use 50. A wrong "complete" cuts the speaker off; a wrong "not complete" costs the
//! second until the silence cap. In the scores `livekit/eot-bench` publishes for 3,902 pauses of
//! real English speech, one between 50 and 90 was a coin toss (326 ends, 287 hesitations) and one
//! from 90 was right three times in four. Higher would start to miss plain commands: complete ones
//! measured 95 to 99, and a score moves by a few hundredths between builds of ONNX Runtime.
//! docs/wp/WP4-voice.md has the numbers, and what is better still but `turn`'s to change.
//!
//! **What a vote costs, and where it runs.** 70 to 250 ms on four threads (BUILD.md section
//! 4.3), far more than the 32 ms between windows, and the same however short the turn, since the
//! input is always 8 s. So [`SmartTurn`] only copies the turn's audio to a thread of its own, the
//! log-mel included, and `turn` looks for the answer as it hears each next window. Nothing waits
//! for it: a model that hangs costs the early end of a turn and never the heartbeat.
//!
//! **Failures.** A run that fails, a score that is not one, a full queue and a dead thread all
//! mean "not complete". Pipecat takes a timeout for "complete", and `livekit/agents` any failure;
//! here the silence cap still ends the turn, so a failure never cuts anyone off.

use std::io;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::speech::LanguageSupport;
use eileen_rt::channel::{Receiver, Sender, TrySendError, bounded};
use eileen_stdx::clock::Clock;
use eileen_stdx::num::rounded_u32_from_f64;
use tokio::sync::oneshot;

use crate::lane::{self, EngineThread, LoadFailed, Loading};
use crate::mel::{LogMel, MelError};
use crate::stages::MAX_SOURCES;
use crate::turn::{Ballot, TurnDetector, Vote};

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
mod session;

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) use session::OnnxSmartTurn;

/// The score, in whole percent, from which the speaker has finished.
const COMPLETE_PCT: u8 = 90;

/// The good votes in a row after which a failure is logged again.
const SETTLED: u32 = 10;

/// The questions that wait behind the one being worked on: one for each source.
const WAITING: NonZeroUsize = NonZeroUsize::MIN.saturating_add(MAX_SOURCES - 1);

/// Why there is no score.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NetworkError {
    #[error("the end-of-turn model failed: {0}")]
    Failed(String),
    #[error("the end-of-turn model gave a score outside 0 to 1")]
    NotAScore,
    #[error(transparent)]
    Features(#[from] MelError),
    #[error("the end-of-turn model's thread did not start: {0}")]
    Thread(io::Error),
}

/// The network itself.
pub(crate) trait Network {
    /// Scores [`LogMel::features`] of a turn: 0 to 1, how surely the speaker has finished.
    fn run(&mut self, features: &[f32]) -> Result<f32, NetworkError>;
}

/// The model and its preparation, one vote at a time.
struct Judge<N> {
    mel: LogMel,
    network: N,
    /// The good votes left before a failure is logged again.
    unsettled: u32,
}

impl<N: Network> Judge<N> {
    /// The judge of `network`, which has scored silence twice; the second run's time by `clock`.
    fn warm(network: N, clock: &dyn Clock) -> Result<(Self, Duration), NetworkError> {
        let mut judge = Self { mel: LogMel::new(), network, unsettled: 0 };
        judge.score(&[])?;
        let before = clock.mono().0;
        judge.score(&[])?;
        Ok((judge, Duration::from_nanos(clock.mono().0.saturating_sub(before))))
    }

    fn score(&mut self, audio: &[i16]) -> Result<f32, NetworkError> {
        let score = self.network.run(&self.mel.features(audio)?)?;
        if (0.0..=1.0).contains(&score) { Ok(score) } else { Err(NetworkError::NotAScore) }
    }

    fn vote(&mut self, audio: &[i16]) -> Vote {
        match self.score(audio) {
            Ok(score) => {
                self.unsettled = self.unsettled.saturating_sub(1);
                let pct = rounded_u32_from_f64(f64::from(score) * 100.0);
                let smart_turn_pct = u8::try_from(pct).unwrap_or(100);
                Vote { complete: smart_turn_pct >= COMPLETE_PCT, smart_turn_pct }
            }
            Err(error) => {
                if self.unsettled == 0 {
                    tracing::warn!(%error, "end of turn is not working; waiting out each silence");
                }
                self.unsettled = SETTLED;
                Vote::NONE
            }
        }
    }

    /// Answers questions until [`SmartTurn`] is gone.
    fn serve(mut self, mut questions: Receiver<Question>) {
        while let Some(Question { audio, answer }) = questions.blocking_recv() {
            // Once the speaker went on, or the silence cap came first, nobody needs the vote.
            if !answer.is_closed() && answer.send(self.vote(&audio)).is_err() {
                tracing::debug!("the end-of-turn vote came too late");
            }
        }
    }
}

/// One pause: the turn's audio so far, and where its vote goes.
struct Question {
    audio: Box<[i16]>,
    answer: oneshot::Sender<Vote>,
}

/// The end-of-turn vote every source shares, on a thread of its own. The thread ends after this is
/// dropped, once the run it is on is done; only the end of the process waits for that.
#[derive(Debug)]
pub(crate) struct SmartTurn {
    questions: Sender<Question>,
    languages: LanguageSupport,
    cost: Duration,
    /// The last question was refused, which has been logged.
    refused: bool,
}

impl SmartTurn {
    /// Starts the thread on `network`, which reports `languages`. It scores silence twice first,
    /// so call it before the connection opens; `clock` times the second run, since a model's first
    /// is its slowest.
    ///
    /// # Errors
    ///
    /// When the network cannot score silence, so a model that does not run is known at the start,
    /// or the OS gives no thread.
    #[cfg(test)]
    pub(crate) fn start<N: Network + Send + 'static>(
        network: N,
        languages: LanguageSupport,
        clock: &dyn Clock,
    ) -> Result<Self, NetworkError> {
        let (judge, cost) = Judge::warm(network, clock)?;
        let (questions, asked) = bounded("speech.turn", WAITING);
        eileen_stdx::thread::spawn_named("eileen-turn", move || judge.serve(asked))
            .map_err(NetworkError::Thread)?;
        Ok(Self { questions, languages, cost, refused: false })
    }

    /// Starts the thread, which loads the network with `load` and warms it up there, where it
    /// will run, as [`SmartTurn::start`] does.
    ///
    /// # Errors
    ///
    /// When the OS gives no thread. One that fails to load says so through [`StartingTurn`].
    pub(crate) fn spawn<N: Network>(
        load: impl FnOnce() -> Result<N, NetworkError> + Send + 'static,
        languages: LanguageSupport,
        clock: Arc<dyn Clock>,
    ) -> Result<StartingTurn, NetworkError> {
        let (questions, asked) = bounded("speech.turn", WAITING);
        let (loaded, loading) = lane::loading();
        let thread = EngineThread::spawn("eileen-turn", "end of turn", move || {
            match load().and_then(|network| Judge::warm(network, &*clock)) {
                Ok((judge, cost)) => {
                    loaded.say(Ok(cost));
                    judge.serve(asked);
                }
                Err(why) => loaded.say(Err(why.to_string())),
            }
        })
        .map_err(NetworkError::Thread)?;
        Ok(StartingTurn { questions, languages, loading, thread })
    }
}

/// Smart Turn's thread while its model loads.
pub(crate) struct StartingTurn {
    questions: Sender<Question>,
    languages: LanguageSupport,
    loading: Loading<Duration>,
    thread: EngineThread,
}

impl StartingTurn {
    /// Waits for the model, for at most `within`, and gives back the thread with it, or with why
    /// not, for whoever ends the process. On a failure the queue is dropped here, so a thread
    /// that loaded late ends at once.
    pub(crate) fn wait(
        self,
        within: Duration,
    ) -> Result<(SmartTurn, EngineThread), (LoadFailed, EngineThread)> {
        let Self { questions, languages, loading, thread } = self;
        match loading.wait(within) {
            Ok(cost) => Ok((SmartTurn { questions, languages, cost, refused: false }, thread)),
            Err(why) => Err((why, thread)),
        }
    }
}

impl TurnDetector for SmartTurn {
    fn vote(&mut self, audio: &[i16], _partial: &str) -> Ballot {
        let (answer, awaited) = oneshot::channel();
        let sent = self.questions.try_send(Question { audio: audio.into(), answer });
        let why = match sent {
            Ok(()) => {
                self.refused = false;
                return Ballot::Awaited(awaited);
            }
            Err(TrySendError::Full(_)) => "it is far behind",
            Err(TrySendError::Closed(_)) => "its thread has stopped",
        };
        if !std::mem::replace(&mut self.refused, true) {
            tracing::warn!(why, "end of turn is not working; waiting out each silence");
        }
        Ballot::Cast(Vote::NONE)
    }

    fn languages(&self) -> LanguageSupport {
        self.languages.clone()
    }

    fn measured_cost(&self) -> Option<Duration> {
        Some(self.cost)
    }
}

#[cfg(test)]
mod tests;
