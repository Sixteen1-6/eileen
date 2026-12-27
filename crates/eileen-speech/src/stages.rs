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
//! replay after a reconnect meets fresh listeners. Events carry an empty trace context and span 0
//! until the speech spans land.
//!
//! [`Speech`] puts this half and the speaking half ([`Speaking`]) behind one pipe: audio goes to
//! the listeners, `Speak`, `Cancel` and `Resume` to the voice, a `Check` is answered `Unavailable`
//! and an `Embed` is logged and left (the core waits for neither yet), and the rest (`SetMode`,
//! hotwords, models) are taken with nothing until the parts that serve them land. `Judge` goes to
//! the judge of unnamed speech ([`Judge`]). The voice is told the room is quiet only while no turn is
//! open and no event waits.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use eileen_contracts::ids::TurnId;
use eileen_contracts::speech::{
    SpeechCheck, SpeechCmd, SpeechCommandFrame, SpeechEventFrame, VoiceEvent,
};

use crate::judge::{Judge, Question};
use crate::lane::Unfit;
use crate::listen::{Listener, MintTurn, Recognizer, VoiceActivity};
use crate::outbox::Outbox;
use crate::pipe::{AudioIn, Replies, Stages};
use crate::speaking::Speaking;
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

    /// The engines, once the connection is over.
    pub(crate) fn into_engines(self) -> E {
        self.engines
    }

    /// No turn is open and no event waits, so nothing that was said is lost with the process.
    fn quiet(&self) -> bool {
        self.outbox.is_empty() && self.open_turn().is_none()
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
                tracing::info!(
                    source = frame.source,
                    vad = ?vad.languages(),
                    vad_cost_ms = vad.measured_cost().map(|cost| cost.as_millis()),
                    asr = ?asr.languages(),
                    asr_cost_ms = asr.measured_cost().map(|cost| cost.as_millis()),
                    "a new source is heard"
                );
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

/// Every stage of the process: listening, and Eileen's speech, which it answers with her voice.
pub(crate) struct Speech<E: Engines, D, M> {
    listening: Listening<E, D, M>,
    speaking: Speaking,
    judge: Judge,
}

impl<E, D, M> Speech<E, D, M>
where
    E: Engines,
    D: TurnDetector,
    M: MintTurn,
{
    pub(crate) const fn new(
        listening: Listening<E, D, M>,
        speaking: Speaking,
        judge: Judge,
    ) -> Self {
        Self { listening, speaking, judge }
    }

    /// The listening engines, once the connection is over. The others are dropped first, which
    /// stops what the voice says and lets their threads end.
    pub(crate) fn into_engines(self) -> E {
        let Self { listening, speaking, judge } = self;
        drop((speaking, judge));
        listening.into_engines()
    }
}

impl<E, D, M> Stages for Speech<E, D, M>
where
    E: Engines,
    D: TurnDetector,
    M: MintTurn,
{
    fn audio(&mut self, frame: AudioIn, replies: &mut Replies<'_>) {
        self.listening.audio(frame, replies);
    }

    fn command(&mut self, frame: SpeechCommandFrame, replies: &mut Replies<'_>) {
        let SpeechCommandFrame { ctx, span: _, cmd } = frame;
        match cmd {
            SpeechCmd::Speak { speak, voice, clauses, .. } => {
                self.speaking.speak(ctx, speak, &voice, clauses, replies);
            }
            SpeechCmd::Cancel { speak } => self.speaking.cancel(speak, replies),
            SpeechCmd::Resume { speak } => self.speaking.resume(speak),
            SpeechCmd::Check { request, check: _ } => {
                let reason = "the speech process has no checks yet".to_owned();
                let result = SpeechCheck::Unavailable { reason };
                let event = VoiceEvent::CheckResult { request, result };
                if let Err(why) = replies.event(SpeechEventFrame { ctx, span: 0, event }) {
                    tracing::warn!(%why, "a check was not answered");
                }
            }
            SpeechCmd::Judge { turn, said, before } => {
                self.judge.ask(Question { ctx, turn, said, before });
            }
            // An embedding made up here would match things at random, so none is sent.
            SpeechCmd::Embed { .. } => tracing::debug!("no embedding model is built yet"),
            // Nothing serves these yet (the crate doc says which part does).
            SpeechCmd::SetMode(_)
            | SpeechCmd::SetHotwords { .. }
            | SpeechCmd::LoadModel { .. }
            | SpeechCmd::UnloadModel { .. }
            | SpeechCmd::Enroll { .. }
            | SpeechCmd::CloneFromRecording { .. }
            | SpeechCmd::DeleteVoice { .. } => {}
        }
    }

    fn open_turn(&self) -> Option<TurnId> {
        self.listening.open_turn()
    }

    fn ready(&self) -> impl Future<Output = ()> {
        let (listening, speaking) = (self.listening.ready(), self.speaking.ready());
        let judge = self.judge.ready();
        async move {
            tokio::select! {
                () = listening => {}
                () = speaking => {}
                () = judge => {}
            }
        }
    }

    /// The ears first: an end of turn is what the core waits for most.
    fn pump(&mut self, replies: &mut Replies<'_>) -> Result<(), Unfit> {
        self.listening.pump(replies)?;
        self.speaking.pump(replies);
        self.judge.pump(replies);
        Ok(())
    }

    fn fit(&self) -> Result<(), Unfit> {
        self.listening.fit()?;
        self.speaking.fit(self.listening.quiet())
    }
}

#[cfg(test)]
mod tests;
