//! What the recognizer's thread is given and what it drives: an [`Item`] from a source, and the
//! [`Decoder`] behind them all, which is the real model or a script.
//!
//! The decoder keeps nothing of a turn itself. All of it is in the decoder's `State`, one for each
//! source, so one model serves every source and a pause can be decoded to its end on a copy: the
//! words so far come at once, and a speaker who goes on is heard from the state that no padding
//! has touched.

use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, LanguageSupport};
use tokio::sync::oneshot;

use crate::listen::Heard;

/// Why audio was not decoded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the recognizer failed: {0}")]
pub(crate) struct DecodeError(pub(crate) String);

/// Whether a flush came to the end of its audio.
#[cfg_attr(not(test), expect(dead_code, reason = "the first real decoder answers so"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flushed {
    /// [`Decoder::heard`] has every word.
    Whole,
    /// It was told to stop first, so the state is good for nothing more.
    GivenUp,
}

/// A streaming recognizer. Its calls take as long as the model does, so they run on its thread.
pub(crate) trait Decoder: Send + 'static {
    /// What one turn's audio has come to.
    type State: Clone + Send;
    /// The state a turn starts from.
    fn open(&self) -> Self::State;
    /// Takes the turn's next window.
    fn feed(
        &mut self,
        state: &mut Self::State,
        window: &[i16; AUDIO_FRAME_SAMPLES],
    ) -> Result<(), DecodeError>;
    /// Pads the audio with silence and decodes it to the end, after which no window may follow, so
    /// a turn that may go on is flushed on a copy. `go_on` is asked before each run of the model:
    /// a copy is not worth finishing once the speaker has gone on.
    fn flush(
        &mut self,
        state: &mut Self::State,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Result<Flushed, DecodeError>;
    /// The words so far, and how sure they are.
    fn heard(&self, state: &Self::State) -> Heard;
    /// The languages the engine hears, which each source's `Recognizer` passes on.
    fn languages(&self) -> LanguageSupport;
}

/// One thing a source sends the recognizer's thread, in the order it happened.
pub(crate) struct Item {
    /// The audio source, which has one state on the thread.
    pub(crate) source: u16,
    /// The number of the source's turn this belongs to. A number the thread has not met opens a
    /// fresh state, whatever became of the turn before: with a queue that can be full, its
    /// `Finish` or `Reset` may never have come, and two turns must not run together.
    pub(crate) turn: u64,
    pub(crate) work: Work,
}

/// What an [`Item`] asks for.
pub(crate) enum Work {
    /// Take in the turn's next window.
    Window(Box<[i16; AUDIO_FRAME_SAMPLES]>),
    /// Speech paused: decode a copy to the end, unless more of the turn already waits.
    Settle,
    /// The turn is over: answer with its words. Nobody waits once the receiver is gone.
    Finish(oneshot::Sender<Heard>),
    /// The turn is lost: drop its state.
    Reset,
}
