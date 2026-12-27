//! Whether a brain turn was for Eileen (BUILD.md sections 2.3, "Turn output", 2.8 rule 5 and
//! 2.12, Privacy). The addressee gate passes a follow-up on a score alone, so the brain is asked
//! with `[addressee: unsure]` and may answer `---ignore---`. That marker counts wherever it stands
//! in the reply (see `clauses`), from the moment it is complete: a wrong guess only greys words
//! that a click runs, while the other way round private words are published and she says the
//! marker aloud. On any other turn, and once the brain acted on a job, it is only left out.
//!
//! An unsure turn's reply is kept back until it is clearly an answer: its first sentence is over
//! and more follows, its part for the screen says something, the core accepts a job request from
//! it, it ended with something to say, or [`HELD_MAX_WORDS`] words came with none of these.
//! Punctuation alone, such as "..." or a code fence, says nothing. Only then do its words reach
//! the bus, the conversation window and the topic, and the reply is spoken. Waiting for one
//! sentence, not the first clause, catches a model that explains itself in one sentence before
//! the marker, and costs a real follow-up only the time the brain takes to write that sentence.
//! Once a second sentence began, the words are known, and only the speech stops.
//!
//! A turn the brain ignored was not for Eileen: nothing is spoken, and its words show greyed. A
//! reply cut off inside the marker, past its first three dashes, is ignored too. When the marker
//! comes after the answer began, the reply stops there: speech is cut and its line on the HUD
//! taken back. Words already on the bus stay there, so no `Ignored` route follows them, and the
//! window and the topic stay moved. What a mute had cut from that answer can still be asked for
//! with "go on".
//!
//! An unsure turn may have cut her answer to another turn. When the brain ignores it, or ends it with
//! nothing said, she says the rest of that answer ([`Core::finish_answer`]).
//!
//! What ends or replaces an unsure turn before that, and what becomes of its words, which stay
//! off the bus:
//! - It ends or fails, or the brain's process exits, with nothing said: greyed, so that a click
//!   can run them. A failure is apologised for too, or told by its reason, as on any turn; one of
//!   the calls to the model only when that reason is news (`service`). Text kept back is spoken
//!   instead, and the words are then known.
//! - A command stops it, sent or not (`drop_reply`: the time, stop, cancel, mute, "go on" with
//!   something to play, one not built yet): greyed, even with a whole answer kept back.
//! - A new turn for the brain, sent or not, takes them on: both are asked as one.
//! - Mute by hand, a call and speech going down leave it in flight: its answer goes to the HUD.
//! - A deep answer replaces only the reply that started its job, so that turn acted.
//!
//! Section 2.3's swap to a spare or the fallback after 30 s without a stream event is not built
//! (see `life`), so a brain that stalls while text is kept back keeps it until one of these.
//!
//! So one unsure turn can publish two `TurnRouted`: `Brain` with `addressee_unsure` when it is
//! sent, and then `Ignored` with `not_for_eileen`, or `Brain` with `no_answer` for the first
//! two above when nothing was said. The later one holds. A turn that was taken, or taken on by
//! the next, publishes only the first.
//!
//! Accepted: unsure words merged into a turn with words surely for Eileen are not marked, since
//! an ignored reply would lose the sure request. So room talk can ride along with a request; its
//! words then stay off the bus and out of a job's row (`Live::known`). It never rides with a
//! request the brain acted on: that one is not sent again, or its job could start twice, so the
//! new words go out alone, marked when unsure. Accepted too: talked over before its answer began,
//! such a turn loses that answer, even when the new words are ignored. Its job still runs, and is
//! announced when it ends.

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::ids::{MonoTime, Personal, TurnId};

use super::{Live, Transcript};
use crate::clauses::Cutter;
use crate::hud::GREYED_NS;
use crate::speech::{AfterStop, Owner};
use crate::{Core, Cx, TimerKind, turn_ctx};

/// The most words kept back while no sentence ends.
const HELD_MAX_WORDS: usize = 30;

/// Whom a brain turn was for, as far as the core knows.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Addressee {
    /// Eileen: the gate was sure. Whether the brain asked for a job, or to change one.
    Sure { acted: bool },
    /// The brain was asked and has not said yet: the reply's clauses so far, and whether the judge
    /// of unnamed speech let any of the turn through.
    Unsure { held: Vec<String>, judged: bool },
    /// Eileen: the brain was asked, and answered or acted. Whether it acted, as above.
    Taken { acted: bool },
    /// Not Eileen: the brain ignored it.
    NotEileen,
}

/// Whether what came so far is an answer: a sentence among `clauses` is over with more words after
/// it, not just the quote or code fence that may open the marker, or there is something to say and
/// too many words to wait any longer. Not while the text ends in what may be the marker.
fn is_answer(clauses: &[String], cutter: &Cutter) -> bool {
    let first = clauses.iter().position(|clause| clause.ends_with(['.', '!', '?']));
    let more = |at| at + 1 < clauses.len() || cutter.pending().contains(char::is_alphanumeric);
    let words = clauses.iter().flat_map(|clause| clause.split_whitespace()).count();
    let long = !clauses.is_empty() && words + cutter.pending_words() >= HELD_MAX_WORDS;
    !cutter.may_be_ignored() && (long || first.is_some_and(more))
}

impl Live {
    /// All the words of the turn, those merged into it too; `None` for a call's.
    pub(super) fn take_words(&mut self) -> Option<String> {
        match &mut self.transcript {
            Transcript::Words(words) => Some(std::mem::take(words)),
            Transcript::DuringCall { .. } => None,
        }
    }
}

impl Core {
    /// The clauses to speak now that `clauses` came, or `None` while the reply is kept back, when
    /// it ended with nothing said and once the turn was not for Eileen. `done` when the turn ended.
    pub(super) fn for_eileen(
        &mut self,
        cx: &mut Cx<'_>,
        clauses: Vec<String>,
        done: bool,
    ) -> Option<Vec<String>> {
        let live = self.brain.live.as_mut()?;
        let cutter = &live.cutter;
        match &mut live.addressee {
            Addressee::NotEileen => None,
            Addressee::Unsure { .. } | Addressee::Taken { acted: false } if cutter.ignored() => {
                self.brain_ignored(cx);
                None
            }
            Addressee::Sure { .. } | Addressee::Taken { .. } => Some(clauses),
            Addressee::Unsure { held, .. } => {
                held.extend(clauses);
                let answer =
                    cutter.has_screen() || is_answer(held, cutter) || (done && !held.is_empty());
                answer.then(|| self.brain_took(cx))
            }
        }
    }

    /// Stops the reply in flight, or the turn waiting to be sent, for something that takes
    /// nothing on from it.
    pub(crate) fn drop_reply(&mut self, cx: &mut Cx<'_>) {
        self.unsure_unanswered(cx);
        drop(self.interrupt_reply(cx, false));
    }

    /// The newest turn is over. Still unsure, it got no answer: its words stay off the bus and
    /// show greyed.
    pub(super) fn unsure_unanswered(&mut self, cx: &mut Cx<'_>) {
        let live = match &mut self.after_stop {
            Some(AfterStop::Brain(waiting)) => Some(waiting.as_mut()),
            _ => self.brain.live.as_mut(),
        };
        let Some(live) = live.filter(|live| live.unsure()) else { return };
        let (turn, words) = (live.turn, live.take_words());
        self.unsure_routed(cx, turn, TurnRoute::Brain, "no_answer");
        self.grey_words(cx, turn, words);
    }

    /// The brain acts on a job for the turn in flight: the core has accepted its request and is
    /// about to run it. So the turn was for Eileen, and nothing the brain says after can undo
    /// that: greyed, its words could start the job again.
    pub(crate) fn brain_acts(&mut self, cx: &mut Cx<'_>) {
        let held = self.brain_took(cx);
        if let Some(live) = self.brain.live.as_mut()
            && let Addressee::Sure { acted } | Addressee::Taken { acted } = &mut live.addressee
        {
            *acted = true;
        }
        if !held.is_empty() {
            self.reply(cx, held, false);
        }
    }

    /// An unsure turn was for Eileen: its words may be known, an older line on the HUD goes as for
    /// any question of hers, and the clauses kept back are returned to be spoken. Nothing for a
    /// turn already settled.
    fn brain_took(&mut self, cx: &mut Cx<'_>) -> Vec<String> {
        let Some(live) = self.brain.live.as_mut() else { return Vec::new() };
        let Addressee::Unsure { held, judged } = &mut live.addressee else { return Vec::new() };
        let (held, judged) = (std::mem::take(held), *judged);
        live.addressee = Addressee::Taken { acted: false };
        let (turn, authority, news) = (live.turn, live.authority, live.news_at_start);
        if let Some(said) = live.known.clone() {
            cx.emit(turn_ctx(turn), BusEvent::Heard { text: Personal::new(said) });
        }
        self.judge.was_for_eileen(turn, judged);
        self.engaged_beside(cx.now, turn, authority, news);
        self.hud.clear();
        held
    }

    /// The turn in flight was not for Eileen: all its words, those merged into it too, show
    /// greyed. It stays in flight until the brain ends it, so a new turn still interrupts it,
    /// silenced, so it gets no apology if it fails.
    fn brain_ignored(&mut self, cx: &mut Cx<'_>) {
        let Some(live) = self.brain.live.as_mut() else { return };
        let was = std::mem::replace(&mut live.addressee, Addressee::NotEileen);
        live.silenced = true;
        let (turn, speak, on_hud, words) = (live.turn, live.speak, live.on_hud, live.take_words());
        self.grey_words(cx, turn, words);
        if let Addressee::Unsure { judged, .. } = was {
            self.unsure_routed(cx, turn, TurnRoute::Ignored, "not_for_eileen");
            self.floor.ignored();
            if judged {
                self.judge.was_ignored(cx.now);
            }
        }
        if on_hud {
            self.hud.take_back(Owner::turn(turn));
        }
        // Cut off by a mute, what was left of it does not go to the HUD either.
        if let Some(current) = self.current.as_mut().filter(|current| current.turn == Some(turn)) {
            current.show_rest = false;
        }
        if speak.is_some() && self.turns.speaking() == speak {
            self.stop_speaking(cx, false);
        }
        self.finish_answer(cx, turn);
    }

    /// Shows all the words of `turn` greyed, those merged into it too.
    pub(crate) fn grey_words(&mut self, cx: &mut Cx<'_>, turn: TurnId, words: Option<String>) {
        if let Some(words) = words {
            self.hud.grey(turn, words);
            let until = MonoTime(cx.now.0.saturating_add(GREYED_NS));
            self.timers.set(cx, TimerKind::Greyed, until);
        }
    }

    /// What became of an unsure turn whose words stay off the bus.
    fn unsure_routed(&mut self, cx: &mut Cx<'_>, turn: TurnId, route: TurnRoute, reason: &str) {
        let name = if route == TurnRoute::Ignored { "ignored" } else { "brain" };
        self.spans.router(turn, name, reason);
        cx.emit(turn_ctx(turn), BusEvent::TurnRouted { route, reason: reason.to_owned() });
    }
}
