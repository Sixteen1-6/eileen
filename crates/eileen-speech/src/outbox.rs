//! The listening events on their way to the core, in the order they happened (BUILD.md section 2.8,
//! decision D98).
//!
//! A turn can be over before its last words are there, since the recognizer works on a thread of
//! its own ([`Final::Awaited`]). The core drops an end of turn once a newer turn has started, and
//! frees the audio before an end from its ring. So:
//!
//! - Nothing passes an end of its own source that waits for its words. Other sources go on: they
//!   share one recognizer's thread, and a slow PC with two live streams to decode has the words of
//!   both late, so the microphone must not wait for the other's.
//! - Every event carries the number of the audio frame that caused it, never of the newest one
//!   read. An end with the newest one would free the start of the turn after it.
//! - A turn is open until its end is sent ([`Outbox::open_turns`]), and the `Pong`s say so, so its
//!   audio stays in the ring for the next process if this one dies.
//! - At most [`MAX`] events wait from one audio frame to the next. When more would, the oldest
//!   waiting end goes out without its words, and what stood behind it follows. That many events are
//!   minutes of speech behind one end, longer than a call into the recognizer may hang.
//! - A start that leaves [`LATE`] frames or more after the frame that caused it, held behind an
//!   end or for room, says it was replayed, as a frame the ring replays does. The core judges a call
//!   by when a start arrives, so speech said during a call and held until after it would otherwise
//!   reach the core as live speech, addressed without the name. The cost, until the core judges
//!   a call by frame number: once any app has taken the microphone, a command whose start is held
//!   behind a late end or for room is dropped as call speech too, even one said after the call,
//!   until a turn the core did not mark as call speech ends (docs/wp/WP4-voice.md).
//! - A break in capture takes back what is unsent of the turn it broke ([`Outbox::forget`]), never
//!   an end.
//!
//! **An end nobody answers.** When the place for the words closes empty, either this one turn has
//! no words, and its end goes out saying so, or the recognizer is gone, and then an empty end would
//! have the core forget audio that the next process has to hear. Only the engines know which. So
//! [`Outbox::send`] asks them (`fit`) after it saw the place closed, and while they are not well
//! the end stays and its turn stays open. [`serve`](crate::pipe::serve) puts the same question to
//! [`Stages::fit`](crate::pipe::Stages::fit) after each audio frame and each pump, before a byte of
//! what they wrote can leave. An engine that keeps failing ends the connection there. One that
//! hangs only holds back the `Pong`s, and what was written goes, so the outbox has to ask too. Both
//! rest on the engine's order of leaving: it has to be unfit before the places it was to fill
//! close.
//!
//! What was read for this, and where the design differs, is in docs/wp/WP4-voice.md.

use std::collections::VecDeque;

use eileen_contracts::ids::{Personal, TraceCtx, TurnId};
use eileen_contracts::speech::{SpeechEventFrame, VoiceEvent};
use tokio::sync::oneshot::error::TryRecvError;

use crate::lane::Unfit;
use crate::listen::{Final, Heard};
use crate::pipe::Replies;
use crate::turn::End;

/// The events that may wait. All the core's ring holds, 180 s, makes about 500 when someone talks
/// all through it: two partials a second and a pause every two seconds.
pub(crate) const MAX: usize = 1_024;

/// The audio frames after its own at which a start leaves late, as a replayed frame is written
/// late (`AudioFlags::REPLAYED`, over 250 ms): 256 ms.
const LATE: u64 = 8;

/// A turn that is over, whose words may still be on their way.
#[derive(Debug)]
pub(crate) struct Ended {
    pub(crate) turn: TurnId,
    /// The number of the audio frame its ID was minted at.
    pub(crate) since: u64,
    pub(crate) end: End,
    pub(crate) level_db: i16,
    pub(crate) words: Final,
}

impl Ended {
    /// Whether the end can go: its words are there, or it is known that none will come.
    fn ready(&mut self, fit: impl Fn() -> Result<(), Unfit>) -> bool {
        let Final::Awaited(answer) = &mut self.words else { return true };
        let heard = match answer.try_recv() {
            Ok(heard) => heard,
            Err(TryRecvError::Empty) => return false,
            // In this order: a thread that goes away is unfit before its answers close.
            Err(TryRecvError::Closed) if fit().is_err() => return false,
            Err(TryRecvError::Closed) => {
                tracing::warn!("the recognizer lost a turn, so it ends without words");
                Heard::default()
            }
        };
        self.words = Final::Ready(heard);
        true
    }

    fn event(self, source: u16, frame: u64) -> VoiceEvent {
        let Heard { text, confidence_pct } = match self.words {
            Final::Ready(heard) => heard,
            Final::Awaited(_) => {
                tracing::warn!("too many events wait, so a turn ends without its words");
                Heard::default()
            }
        };
        VoiceEvent::EndOfTurn {
            turn: self.turn,
            text: Personal::new(text),
            smart_turn_pct: self.end.smart_turn_pct,
            silence_ms: self.end.silence_ms,
            asr_confidence_pct: confidence_pct,
            reason: self.end.reason,
            source,
            level_db: self.level_db,
            frame,
        }
    }
}

#[derive(Debug)]
enum What {
    Event(VoiceEvent),
    End(Ended),
}

/// One event that has not been sent.
#[derive(Debug)]
struct Item {
    source: u16,
    /// The audio frame that caused it.
    seq: u64,
    what: What,
}

impl Item {
    fn send(self, replies: &mut Replies<'_>) {
        let late = replies.heard().saturating_sub(self.seq) >= LATE;
        let event = match self.what {
            What::Event(VoiceEvent::SpeechStarted { turn, source, replayed, frame }) => {
                VoiceEvent::SpeechStarted { turn, source, replayed: replayed || late, frame }
            }
            What::Event(event) => event,
            What::End(ended) => ended.event(self.source, self.seq),
        };
        let frame = SpeechEventFrame { ctx: TraceCtx::default(), span: 0, event };
        if let Err(why) = replies.event_at(self.seq, frame) {
            tracing::error!(%why, "a listening event was not sent");
        }
    }
}

/// The unsent events of every source, oldest first.
#[derive(Debug)]
pub(crate) struct Outbox {
    items: VecDeque<Item>,
    /// Something could go but for the room.
    more: bool,
}

impl Outbox {
    pub(crate) const fn new() -> Self {
        Self { items: VecDeque::new(), more: false }
    }

    /// Takes in an event of `source` that audio frame `seq` caused.
    pub(crate) fn say(&mut self, source: u16, seq: u64, event: VoiceEvent) {
        self.items.push_back(Item { source, seq, what: What::Event(event) });
    }

    /// Takes in the end of a turn of `source` that audio frame `seq` ended.
    pub(crate) fn end(&mut self, source: u16, seq: u64, ended: Ended) {
        self.items.push_back(Item { source, seq, what: What::End(ended) });
    }

    /// Takes back what is unsent of `lost`, a turn that is lost before its end.
    pub(crate) fn forget(&mut self, lost: TurnId) {
        self.items.retain(|item| {
            !matches!(
                &item.what,
                What::Event(
                    VoiceEvent::SpeechStarted { turn, .. }
                        | VoiceEvent::Partial { turn, .. }
                        | VoiceEvent::SpeechEnded { turn }
                ) if *turn == lost
            )
        });
    }

    /// The turns that are over and that the core still takes for open, each with the audio frame
    /// its ID was minted at.
    pub(crate) fn open_turns(&self) -> impl Iterator<Item = (u64, TurnId)> {
        self.items.iter().filter_map(|item| match &item.what {
            What::End(ended) => Some((ended.since, ended.turn)),
            What::Event(_) => None,
        })
    }

    /// Whether nothing waits to be sent.
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Whether [`Outbox::send`] left something only for want of room. Nobody rings a bell for
    /// that, so [`Stages::ready`](crate::pipe::Stages::ready) has to say it.
    pub(crate) const fn more(&self) -> bool {
        self.more
    }

    /// Sends all that waits for nothing, as long as there is room, and then what is over [`MAX`],
    /// waiting or not. `fit` tells whether the recognizer's thread still works.
    pub(crate) fn send(&mut self, replies: &mut Replies<'_>, fit: impl Fn() -> Result<(), Unfit>) {
        self.send_ready(replies, &fit);
        while self.items.len() > MAX {
            // Nothing is ahead of the first, so all it can wait for is its words, or room. A frame
            // comes only while there is some and causes few events, which fit in what an event may
            // go past it.
            let Some(first) = self.items.pop_front() else { return };
            first.send(replies);
            self.send_ready(replies, &fit);
        }
    }

    fn send_ready(&mut self, replies: &mut Replies<'_>, fit: impl Fn() -> Result<(), Unfit>) {
        self.more = false;
        // The sources with an end that waits.
        let mut held = Vec::new();
        let mut at = 0;
        while let Some(item) = self.items.get_mut(at) {
            if held.contains(&item.source) {
                at += 1;
                continue;
            }
            let ready = match &mut item.what {
                What::Event(_) => true,
                What::End(ended) => ended.ready(&fit),
            };
            if !ready {
                held.push(item.source);
                at += 1;
            } else if !replies.has_room() {
                self.more = true;
                return;
            } else if let Some(item) = self.items.remove(at) {
                item.send(replies);
            }
        }
    }
}

#[cfg(test)]
mod tests;
