//! The stages behind the pipe, listening half (BUILD.md sections 2.2 step 2 and 3.3.7): one
//! [`Listener`] per audio source, each with that source's own voice activity and recognizer
//! streams ("VAD, ASR and barge-in state are keyed by `source`"), one end-of-turn detector they
//! share, and one source of turn IDs.
//!
//! Every event passes through one [`Outbox`], which keeps their order while an end of turn waits
//! for its words and stamps each with the audio frame that caused it, so an `EndOfTurn` tells the
//! core's ring which audio is done; the ring does not tell sources apart yet, which matters once
//! the core sends more than the PC microphone (docs/wp/WP4-voice.md). Each `Pong` reports the
//! oldest turn of any source that is opening, open, or over without the core having its end, since
//! the ring drops everything up to a `Pong` with no turn. At most [`MAX_SOURCES`] sources are
//! heard; frames from another are dropped unheard. A `Listening` serves one connection, so a
//! replay after a reconnect meets fresh listeners. Commands are taken and answered with nothing
//! until the parts that serve them land (synthesis, `SetMode`, hotwords, embeddings, checks and
//! models); `Embed` and `Check` expect a reply, so these stages alone serve only a core that sends
//! neither. Events carry an empty trace context and span 0 until the speech spans land.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use eileen_contracts::ids::TurnId;
use eileen_contracts::speech::SpeechCommandFrame;

use crate::lane::Unfit;
use crate::listen::{Listener, MintTurn, Recognizer, VoiceActivity};
use crate::outbox::Outbox;
use crate::pipe::{AudioIn, Replies, Stages};
use crate::turn::TurnDetector;

/// The sources one `Listening` hears: the PC microphone and a few connected devices (section
/// 2.14). A source keeps its place for the connection.
pub(crate) const MAX_SOURCES: usize = 8;

/// Opens the engines' streams for each source, and speaks for the threads behind them. The models
/// load before the connection opens (section 6.6), so opening a stream on them cannot fail.
pub(crate) trait Engines {
    /// Voice activity for one source.
    type Vad: VoiceActivity;
    /// A streaming recognizer for one source.
    type Asr: Recognizer;
    /// Fresh streams for a source heard for the first time.
    fn streams(&mut self, source: u16) -> (Self::Vad, Self::Asr);
    /// Waits until a recognizer has new words, as [`Stages::ready`] does: its thread's
    /// [`Bell`](crate::lane::Bell).
    fn ready(&self) -> impl Future<Output = ()>;
    /// Whether the recognizers' thread still works, as [`Stages::fit`] asks. A thread that is gone
    /// or going has to be unfit before the words it owes are given up
    /// ([`Final::Awaited`](crate::listen::Final::Awaited)).
    fn fit(&self) -> Result<(), Unfit>;
}

/// Listening on every source the core sends.
pub(crate) struct Listening<E: Engines, D, M> {
    engines: E,
    detector: D,
    mint: M,
    listeners: BTreeMap<u16, Listener<E::Vad, E::Asr>>,
    outbox: Outbox,
}

impl<E, D, M> Listening<E, D, M>
where
    E: Engines,
    D: TurnDetector,
    M: MintTurn,
{
    pub(crate) const fn new(engines: E, detector: D, mint: M) -> Self {
        Self { engines, detector, mint, listeners: BTreeMap::new(), outbox: Outbox::new() }
    }
}

impl<E, D, M> Stages for Listening<E, D, M>
where
    E: Engines,
    D: TurnDetector,
    M: MintTurn,
{
    fn audio(&mut self, frame: AudioIn, replies: &mut Replies<'_>) {
        let heard = self.listeners.len();
        let listener = match self.listeners.entry(frame.source) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) if heard < MAX_SOURCES => {
                let (vad, asr) = self.engines.streams(frame.source);
                entry.insert(Listener::new(frame.source, vad, asr))
            }
            Entry::Vacant(_) => return,
        };
        listener.hear(&frame, &mut self.detector, &mut self.mint, &mut self.outbox);
        self.outbox.send(replies, || self.engines.fit());
    }

    fn command(&mut self, _frame: SpeechCommandFrame, _replies: &mut Replies<'_>) {}

    fn open_turn(&self) -> Option<TurnId> {
        let listening = self.listeners.values().filter_map(Listener::open_turn);
        self.outbox.open_turns().chain(listening).min().map(|(_, turn)| turn)
    }

    fn ready(&self) -> impl Future<Output = ()> {
        let more = self.outbox.more();
        let engines = self.engines.ready();
        async move {
            if !more {
                engines.await;
            }
        }
    }

    /// Sends the ends whose words have come and what waited behind them. A partial that comes
    /// between two frames goes out with the next.
    fn pump(&mut self, replies: &mut Replies<'_>) -> Result<(), Unfit> {
        self.outbox.send(replies, || self.engines.fit());
        Ok(())
    }

    fn fit(&self) -> Result<(), Unfit> {
        self.listeners.values().try_for_each(Listener::fit)?;
        self.engines.fit()
    }
}

#[cfg(test)]
mod tests;
