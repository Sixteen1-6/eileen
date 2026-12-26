//! One brain turn at a time (BUILD.md sections 2.2 step 6 and 2.3): the Routed earcon at once,
//! one `BrainCmd::Turn` to the primary slot with the transcript and any heard prefix, the
//! streamed text cut into clauses and spoken as one utterance, and `TurnDone`. Text is accepted
//! only for the turn in flight and from the instance it was sent to. A reply Eileen cannot say
//! aloud, because of a call, mute, a speech outage or the speech process making no clause
//! of it, is shown on the HUD from there to its end (section 6.3); a reply muted while Eileen
//! speaks it goes on there from what the user had not heard. A primary process that exits is
//! started again after a backoff step, or at once for the next turn (`life`).
//!
//! No turn for Eileen ends in silence. For one that ends with nothing said or shown she says what
//! the brain did for it, such as the job it started, and otherwise that the answer is on the HUD
//! already, why the turn failed, or that there is no answer. A reply without a letter or a digit
//! says nothing (`clauses`). A question whose calls to the model fail ends within ten seconds, and
//! an answer that they broke off is told anew or says that it is all (`service`).
//!
//! The core keeps the authority it sent each turn with: a job starts only from the turn in
//! flight and with that authority, never with what a tool call claims (section 2.3). If a new
//! turn carries forward an unanswered request, it takes the weaker authority of the two, so an
//! `eileen say` request never rides on a later spoken turn's authority (section 2.12). Words
//! heard on a call go to the brain once and are never carried forward (section 2.8).
//!
//! A turn the addressee gate was unsure of is marked `[addressee: unsure]`, and the brain may
//! answer it `---ignore---`: `unsure` keeps its reply and its words back until that is clear.

use eileen_contracts::bus::{CancelSource, SpeakCause};
use eileen_contracts::config::{Humor, Verbosity};
use eileen_contracts::core_io::{AudioCmd, Earcon, Effect};
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainSlot, ServiceProblem};
use eileen_contracts::ids::{JobId, MonoTime, SpeakId, TurnId};
use eileen_contracts::jobs::{Depth, TurnAuthority};

use crate::clauses::Cutter;
use crate::hud::ScreenPart;
use crate::route::Routed;
use crate::speech::{AfterStop, Owner};
use crate::tool_answer::Did;
use crate::user_error::{self, Got};
use crate::{Core, Cx, TimerKind, turn_ctx};

mod life;
mod service;
mod unsure;
mod waiting;

use self::service::{Calls, Message, Outage};
use self::unsure::Addressee;
pub(crate) use self::waiting::PAID;

/// What Eileen says when a brain turn ends before she said anything, and no reason is known.
const NO_ANSWER: &str = "Sorry, I could not get an answer to that.";
/// What she says when the whole answer is on the HUD's panel from before.
const STILL_THERE: &str = "The answer is still on the HUD.";
/// The least time between two changes a streaming reply makes to the HUD's panel, ns.
const PANEL_EVERY_NS: u64 = 100_000_000;
/// The most things the brain did in a turn that Eileen keeps to tell. More would be long to listen
/// to, and a job started after them is still announced when it ends.
const DID_MAX: usize = 8;

/// The brain as the core sees it.
#[derive(Debug, Default)]
pub(crate) struct Brain {
    /// The primary instance, from its `Ready`.
    instance: Option<u32>,
    live: Option<Live>,
    /// Whether the primary process runs, and its restarts.
    life: life::Life,
    /// Since when no call to the model has got through, once one failed.
    outage: Option<Outage>,
    /// The question that waits for the user's yes to paid credits.
    waiting: Option<Box<Live>>,
}

/// Why a turn failed.
#[derive(Debug, Clone, Copy)]
enum Why {
    /// In the words that she says when nothing of its answer was heard or seen.
    Words(&'static str),
    /// Its calls to the model got no answer.
    Service(ServiceProblem),
}

/// The core keeps no words from a call, even for a job override or a replacement turn. A call
/// turn holds its words only while it waits for a stop report, and drops them once sent.
#[derive(Debug)]
enum Transcript {
    DuringCall { unsent: Option<String> },
    Words(String),
}

/// A brain turn. Only a turn already sent is installed in `Brain::live`.
#[derive(Debug)]
pub(crate) struct Live {
    pub(crate) turn: TurnId,
    /// The instance the turn was sent to; the first to answer when none was ready.
    instance: Option<u32>,
    /// The authority the core sent the turn with.
    authority: TurnAuthority,
    /// Who a cancel or reroute the turn asks for is recorded as; `None` refuses it.
    by: Option<CancelSource>,
    transcript: Transcript,
    /// The part of the transcript that is for Eileen if the turn is, which may then reach the bus
    /// and a job's row: not the unsure words merged into it. `None` for a call.
    known: Option<String>,
    /// Whether the turn was for Eileen.
    addressee: Addressee,
    /// The depth the user's words set, an L1 override such as "think hard about this".
    depth: Option<Depth>,
    /// The job just announced when the user spoke, even if the brain answers later.
    announced: Option<JobId>,
    cutter: Cutter,
    /// What the brain did in the turn, which Eileen tells if it says nothing itself.
    did: Vec<Did>,
    /// The reply's utterance, once it started.
    speak: Option<SpeakId>,
    /// The reply was stopped: nothing more of it is spoken or shown.
    silenced: bool,
    /// The reply goes to the HUD's line from here to its end.
    on_hud: bool,
    /// The message that the reply is in.
    message: Message,
    /// When the reply last changed the HUD's panel, once it did. Lines that the panel had already
    /// change nothing, so nobody could see that an answer came.
    panel_at: Option<MonoTime>,
    /// The HUD's count of deep answers when the turn started, which tells of one shown since.
    answers_at_start: u64,
    /// The news that was on the HUD then, by the count of all that had come.
    news_at_start: u64,
    /// Its calls to the model, once one got no answer.
    calls: Calls,
}

impl Live {
    /// Whether nobody knows yet that the turn is for Eileen.
    pub(crate) const fn unsure(&self) -> bool {
        matches!(self.addressee, Addressee::Unsure { .. })
    }

    /// Whether any of the reply was said or shown.
    const fn begun(&self) -> bool {
        self.speak.is_some() || self.on_hud || self.panel_at.is_some()
    }
}

impl Brain {
    /// The turn in flight and the authority the core sent it with; none once the brain said the
    /// turn was not for Eileen, so it can start or change nothing after that.
    pub(crate) fn live_turn(&self) -> Option<(TurnId, TurnAuthority)> {
        self.live
            .as_ref()
            .filter(|live| live.addressee != Addressee::NotEileen)
            .map(|live| (live.turn, live.authority))
    }

    /// Who a cancel asked for by the turn in flight is recorded as, from its source; `None` when
    /// no turn is in flight or its source cannot cancel.
    pub(crate) fn live_cancel_by(&self) -> Option<CancelSource> {
        self.live.as_ref().and_then(|live| live.by)
    }

    /// Only the dispatching turn's fast reply can be replaced, before its first clause.
    pub(crate) fn pending_reply(&self, turn: TurnId) -> bool {
        self.live.as_ref().is_some_and(|live| {
            live.turn == turn && live.speak.is_none() && !live.on_hud && !live.silenced
        })
    }

    /// Whether the turn in flight may still answer the user: the brain did not say that it was for
    /// somebody else, and its reply was not stopped. True for a turn that waits to be sent.
    pub(crate) fn may_answer(&self) -> bool {
        self.live.as_ref().is_none_or(|live| !live.silenced)
    }

    /// Whether the turn in flight is a question that has no word of an answer yet.
    fn owes_an_answer(&self) -> bool {
        self.live.as_ref().is_some_and(|live| {
            !live.begun() && !live.silenced && live.addressee != Addressee::NotEileen
        })
    }

    /// Whether any of the reply in flight was said or shown, and more of it may come.
    pub(crate) fn reply_begun(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.begun() && !live.silenced)
    }

    /// The user's words the turn in flight may pass on with an override: those for Eileen.
    pub(crate) fn live_words(&self) -> Option<&str> {
        self.live.as_ref()?.known.as_deref()
    }

    /// The depth the user's words set for the turn in flight (its L1 override), which a
    /// dispatch at that depth passes on as the user's.
    pub(crate) fn live_depth(&self) -> Option<Depth> {
        self.live.as_ref().and_then(|live| live.depth)
    }

    /// A slow `jobs_control` call still belongs to the turn's follow-up window.
    pub(crate) fn live_announced(&self) -> Option<JobId> {
        self.live.as_ref().and_then(|live| live.announced)
    }

    /// The core did what the brain asked for in the turn in flight. The same thing twice, such as
    /// telling one worker more, is told once.
    pub(crate) fn did(&mut self, did: Option<Did>) {
        if let Some(live) = self.live.as_mut().filter(|live| live.did.len() < DID_MAX) {
            live.did.extend(did.filter(|did| !live.did.contains(did)));
        }
    }
}

impl Core {
    /// Whether the brain has yet to begin its answer to a question, sent or about to be.
    pub(crate) fn answer_is_due(&self) -> bool {
        matches!(self.after_stop, Some(AfterStop::Brain(_))) || self.brain.owes_an_answer()
    }

    /// Whether the brain request in flight, or the one waiting for a stop report, came from a
    /// call, even if the call has ended.
    pub(crate) fn brain_during_call(&self) -> bool {
        let waiting = match &self.after_stop {
            Some(AfterStop::Brain(live)) => Some(live.as_ref()),
            _ => None,
        };
        self.brain
            .live
            .as_ref()
            .or(waiting)
            .is_some_and(|live| matches!(live.transcript, Transcript::DuringCall { .. }))
    }

    /// Sends `turn` to the primary brain, with the depth the user's words set, if any. A turn
    /// still in flight is interrupted, and when it had not answered or acted yet and kept its
    /// transcript the new turn holds both utterances, with the weaker authority, either one's
    /// depth, the job the first utterance referred to, and the newer one's cancel source if both
    /// had one. A turn that acted is not sent again, since its request could start its job twice.
    /// It is marked unsure only when every utterance in it was, since an ignored reply would
    /// drop the request that was surely for Eileen; unsure words that join one stay off the bus.
    pub(crate) fn send_brain_turn(
        &mut self,
        cx: &mut Cx<'_>,
        routed: Routed<'_>,
        depth: Option<Depth>,
    ) {
        let Routed { turn, text, authority, during_call, by, decision } = routed;
        let mut unsure = decision.unsure();
        let old = self.interrupt_reply(cx, unsure);
        let calls = Calls::after(old.as_ref());
        // Unsure words come this far only as more of the question that waits for the yes to paid
        // credits, once there is one.
        let waits = self.take_waiting(|_| unsure);
        let unanswered = waits.or(old);
        let unanswered = unanswered.filter(|old| !old.begun()).filter(|old| match old.addressee {
            Addressee::Unsure { .. } => true,
            Addressee::Sure { acted } | Addressee::Taken { acted } => !acted,
            Addressee::NotEileen => false,
        });
        let mut judged = decision.judged();
        // `Ambient` orders after `Addressed`, so the larger is the weaker. A part whose source
        // cannot cancel keeps the merged turn from cancelling, as the weaker authority wins.
        let mut known = text.to_owned();
        let (words, authority, by, depth, announced) = if let Some(old) = unanswered
            && let Transcript::Words(first) = &old.transcript
        {
            let was_unsure = old.unsure();
            judged |= matches!(old.addressee, Addressee::Unsure { judged: true, .. });
            if let Some(sure) = old.known.filter(|_| !was_unsure) {
                known = if unsure { sure } else { format!("{sure} {text}") };
                if unsure {
                    unsure = false;
                    self.engaged(cx.now, turn, old.authority.max(authority));
                    self.judge.was_for_eileen(turn, false);
                }
            } else if unsure {
                self.judge.joined(old.turn, turn);
            }
            (
                format!("{first} {text}"),
                old.authority.max(authority),
                old.by.and(by),
                depth.or(old.depth),
                old.announced,
            )
        } else {
            (text.to_owned(), authority, by, depth, self.announced(cx.now))
        };
        // An older line would pass for this question's answer. One that may be room talk leaves it
        // there: it was heard, so she is not muted, and the earcon says that it was taken. Nothing
        // does when no speaker works, but the words may well not be for her.
        if !unsure {
            self.hud.clear();
        }
        let next = Live {
            turn,
            instance: None,
            authority,
            by,
            transcript: if during_call {
                Transcript::DuringCall { unsent: Some(words) }
            } else {
                Transcript::Words(words)
            },
            known: (!during_call).then_some(known),
            addressee: if unsure {
                Addressee::Unsure { held: Vec::new(), judged }
            } else {
                Addressee::Sure { acted: false }
            },
            depth,
            announced,
            cutter: Cutter::default(),
            did: Vec::new(),
            speak: None,
            silenced: false,
            on_hud: false,
            message: Message::default(),
            panel_at: None,
            answers_at_start: self.hud.answers(),
            news_at_start: self.news_on_the_hud(),
            calls,
        };
        if self.brain_waits() {
            self.hold(cx, next);
        } else {
            self.send(cx, next, decision.silent());
        }
    }

    /// The earcon says that `next` was taken, unless that is to be `silent`, and it goes to the
    /// brain once her own words before it are over.
    fn send(&mut self, cx: &mut Cx<'_>, next: Live, silent: bool) {
        let during_call = matches!(next.transcript, Transcript::DuringCall { .. });
        if !silent && !during_call && self.turns.audio_allowed() {
            cx.push(turn_ctx(next.turn), Effect::Audio(AudioCmd::Earcon(Earcon::Routed)));
        }
        self.turns.think(next.turn);
        if self.turns.waiting_for_stop() {
            self.after_stop = Some(AfterStop::Brain(Box::new(next)));
        } else {
            self.start_brain_turn(cx, next);
        }
    }

    /// Only now is the prefix final and the turn allowed to receive text or request a job.
    pub(crate) fn start_brain_turn(&mut self, cx: &mut Cx<'_>, mut next: Live) {
        if self.brain_waits() {
            self.hold_late(cx, next);
            return;
        }
        let heard = self.turns.take_heard();
        let unsure = next.unsure();
        let message = match &mut next.transcript {
            Transcript::Words(words) => self.message(words, heard.as_deref(), unsure),
            // Sent once, then forgotten.
            Transcript::DuringCall { unsent } => {
                self.message(&unsent.take().unwrap_or_default(), heard.as_deref(), unsure)
            }
        };
        let Live { turn, authority, .. } = next;
        self.primary_for_turn(cx);
        let turn_cmd = BrainCmd::Turn { slot: BrainSlot::Primary, turn, message, authority };
        cx.push(turn_ctx(turn), Effect::Brain(turn_cmd));
        self.spans.open_brain(turn);
        next.instance = self.brain.instance;
        self.brain.live = Some(next);
    }

    /// Takes the reply in flight, for the turn that replaces it; one replaced by no turn goes
    /// through [`Core::drop_reply`]. An unsent turn can still be merged, but has no brain
    /// process to interrupt. The answer to a command that has yet to be said goes to the HUD if
    /// the new turn is `unsure`: talk in the room takes no answer away.
    #[must_use = "an unsure turn may not go without a trace"]
    fn interrupt_reply(&mut self, cx: &mut Cx<'_>, unsure: bool) -> Option<Live> {
        if let Some(waiting) = self.after_stop.take() {
            self.spans.close_turn_if_done(waiting.turn());
            if let AfterStop::Brain(old) = waiting {
                self.turns.thought(old.turn);
                return Some(*old);
            }
            if let AfterStop::Say { turn, cause, text } = waiting {
                self.give_up_rest();
                if unsure && cause != SpeakCause::Approval {
                    self.hud.show(Owner::turn(turn), &text);
                }
            }
            return None;
        }
        self.interrupt_brain(cx)
    }

    /// Interrupts the turn already sent to the brain. A request waiting for a stop report
    /// is a newer one and keeps its place.
    #[must_use = "an unsure turn may not go without a trace"]
    pub(crate) fn interrupt_brain(&mut self, cx: &mut Cx<'_>) -> Option<Live> {
        let old = self.brain.live.take()?;
        self.timers.cancel(cx, TimerKind::Patience);
        let interrupt = BrainCmd::Interrupt { slot: BrainSlot::Primary };
        cx.push(turn_ctx(old.turn), Effect::Brain(interrupt));
        self.turns.thought(old.turn);
        self.spans.close_brain(old.turn);
        Some(old)
    }

    /// The turn's message: the `[assistant]` block from settings, then `[heard]` with the
    /// transcript and, after a barge-in, the exact prefix the user heard, and the mark of a turn
    /// the addressee gate passed on a score.
    fn message(&self, transcript: &str, heard: Option<&str>, unsure: bool) -> String {
        let assistant = &self.config.config.assistant;
        let mut first = format!(
            "[assistant] name {}; verbosity {}; humor {}",
            assistant.name,
            verbosity_word(assistant.verbosity),
            humor_word(assistant.humor)
        );
        if !assistant.personality.is_empty() {
            first.push_str("; personality \"");
            first.push_str(&assistant.personality);
            first.push('"');
        }
        let mut lines = vec![first, format!("[heard] {transcript}")];
        if let Some(heard) = heard {
            lines.push(format!("        [interrupted] they heard: \"{heard}\""));
        }
        if unsure {
            lines.push("        [addressee: unsure]".to_owned());
        }
        lines.join("\n")
    }

    /// From the brain driver.
    pub(crate) fn brain_event(&mut self, cx: &mut Cx<'_>, event: BrainEvent) {
        match event {
            BrainEvent::Ready { which, instance, .. } => {
                if which == BrainSlot::Primary {
                    self.brain.instance = Some(instance);
                    self.primary_ready(cx);
                }
            }
            BrainEvent::TextDelta { instance, turn, text } => {
                if self.accepts(instance, turn) {
                    self.message_goes_on(cx);
                    let clauses = self.brain.live.as_mut().map(|live| {
                        let clauses = live.cutter.push(text.get());
                        live.message.led_in(clauses)
                    });
                    let clauses = clauses.unwrap_or_default();
                    if let Some(clauses) = self.for_eileen(cx, clauses, false) {
                        self.reply(cx, clauses, false);
                        self.show_screen(cx, ScreenPart::Lines);
                    }
                }
            }
            BrainEvent::TurnDone { instance, turn, is_error, .. } => {
                if self.accepts(instance, turn) {
                    let why = is_error.then(|| self.why_failed());
                    self.brain_done(cx, turn, why);
                }
            }
            BrainEvent::Exited { which, instance, reason, .. } => {
                // Before its `Ready` the core does not know the primary's instance, so any
                // primary exit then is the starting process's.
                if which == BrainSlot::Primary
                    && !self.brain.life.down()
                    && self.brain.instance.is_none_or(|primary| primary == instance)
                {
                    self.brain.instance = None;
                    self.primary_exited(cx, reason);
                }
                let turn = self.brain.live.as_ref().map(|live| live.turn);
                if let Some(turn) = turn
                    && self.accepts(instance, turn)
                {
                    let why = user_error::brain_stopped_sentence(reason).unwrap_or(NO_ANSWER);
                    self.brain_done(cx, turn, Some(Why::Words(why)));
                }
            }
            BrainEvent::RateLimit(usage) => self.brain_used(cx, usage),
            BrainEvent::Service { instance, turn, failed } => {
                if self.accepts(instance, turn) {
                    self.brain_service(cx, failed);
                }
            }
        }
    }

    /// Whether text for `turn` from `instance` belongs to the turn in flight.
    fn accepts(&mut self, instance: u32, turn: TurnId) -> bool {
        let Some(live) = self.brain.live.as_mut().filter(|live| live.turn == turn) else {
            return false;
        };
        if let Some(sent) = live.instance {
            return sent == instance;
        }
        live.instance = Some(instance);
        true
    }

    /// The turn ended: the last clause is spoken, then what is left to say about it
    /// ([`Self::left_to_say`]), and the reply is closed, unless the turn was not for Eileen. When
    /// she says nothing to it, she says the rest of the answer that it cut
    /// ([`Self::finish_answer`]).
    fn brain_done(&mut self, cx: &mut Cx<'_>, turn: TurnId, failed: Option<Why>) {
        if failed.is_none() {
            self.brain_served(cx);
        }
        // A call that fails breaks the answer off in the middle of a sentence.
        let broke_off = matches!(failed, Some(Why::Service(_)));
        let rest = self.brain.live.as_mut().map(|live| {
            let whole = !broke_off && !live.message.is_broken();
            live.message.led_in(live.cutter.finish().filter(|_| whole).into_iter().collect())
        });
        if let Some(clauses) = self.for_eileen(cx, rest.unwrap_or_default(), true) {
            // The reply first, as on each delta: it is what finds a stopped reply.
            self.reply(cx, clauses, false);
            let cut_short = failed.is_some();
            let part = if cut_short { ScreenPart::CutShort } else { ScreenPart::Whole };
            self.show_screen(cx, part);
        }
        self.unsure_unanswered(cx);
        self.timers.cancel(cx, TimerKind::Panel);
        self.timers.cancel(cx, TimerKind::Patience);
        let words = self.left_to_say(cx, failed);
        if words == [STILL_THERE] && !self.hud.keeps_a_deep_answer() {
            // A notice still waiting is about a deep answer in the same words, and says the same.
            self.announcements.panel_notice(None);
        }
        self.reply(cx, words, true);
        let told = self.brain.live.take().is_some_and(|live| live.begun() && !live.silenced);
        self.credits.answered(turn, told);
        self.turns.thought(turn);
        self.spans.close_brain(turn);
        self.finish_answer(cx, turn);
    }

    /// What Eileen has yet to say for the turn in flight as it ends. When nothing of it was said or
    /// came on the screen, or a deep answer has taken the place of what did: what the brain did for
    /// it, or else that the answer was there already, why it `failed`, or that she has none. A
    /// model can end a turn with no text, most often after a tool's result, and the user would hear
    /// nothing. What was done comes before why the turn failed, since that asks the user to ask
    /// again, which would do it twice; the next question tells the reason. A turn that nobody knows
    /// was for Eileen gets only a reason: its words are greyed instead.
    ///
    /// An answer that failed calls broke off says so after any part of it, and what was done,
    /// unless the user closed all that there was of it. One that the user stopped says nothing.
    fn left_to_say(&mut self, cx: &mut Cx<'_>, failed: Option<Why>) -> Vec<String> {
        let Some(live) = self.brain.live.as_ref().filter(|live| !live.silenced) else {
            return Vec::new();
        };
        let (turn, unsure) = (live.turn, live.unsure());
        let heard = live.speak.is_some() || live.on_hud;
        let closed = self.hud.closed_reply_of(turn);
        let part = heard || live.panel_at.is_some() && (closed || self.hud.shows_reply_of(turn));
        let broke_off = matches!(failed, Some(Why::Service(_)));
        if part && (!broke_off || closed && !heard) {
            return Vec::new();
        }
        let mut words = self.what_was_done(&live.did);
        let done = !words.is_empty();
        let why = match failed {
            Some(Why::Service(problem)) if done => self.no_answer(cx, problem, Got::Done),
            Some(Why::Service(problem)) if part => self.no_answer(cx, problem, Got::Part),
            _ if done => None,
            _ if self.hud.shows_all_of(turn) => Some(STILL_THERE.to_owned()),
            Some(Why::Service(problem)) => self.no_answer(cx, problem, Got::Nothing),
            Some(Why::Words(why)) => Some(why.to_owned()),
            None => (!unsure).then(|| NO_ANSWER.to_owned()),
        };
        words.extend(why);
        words
    }

    /// Shows the reply's screen part, the Markdown after its `---hud---` line, on the HUD's
    /// panel (BUILD.md section 2.3, "Turn output"): its whole lines while it streams, at most
    /// once every [`PANEL_EVERY_NS`], so a run of short lines does not resend the panel each
    /// time, and the rest at the end; a line held back that way is shown by the panel timer once
    /// that time has passed, so a reply that stalls (a tool call mid-reply) still shows it. It
    /// replaces any panel shown before the turn started and any notice still to be spoken about
    /// one. A deep answer shown since then keeps the panel until the user closes it, unless the
    /// screen part turns out to be the whole reply: the user asked for that one last. But they
    /// asked for the deep answer too, so one that she has not told of yet, as she never has while a
    /// turn is in flight, stays under the reply, and the notice about it is still spoken. A reply
    /// that the user closed or stopped shows no more.
    pub(crate) fn show_screen(&mut self, cx: &mut Cx<'_>, part: ScreenPart) {
        let now = cx.now;
        let Some(live) = self.brain.live.as_mut().filter(|live| !live.silenced) else { return };
        let taken = self.hud.answers() != live.answers_at_start && self.hud.shows_a_deep_answer();
        let whole = part == ScreenPart::Whole && live.speak.is_none() && !live.on_hud;
        if self.hud.closed_reply_of(live.turn) || (taken && !whole) {
            return;
        }
        if let Some(at) = live.panel_at
            && now.0.saturating_sub(at.0) < PANEL_EVERY_NS
            && part == ScreenPart::Lines
        {
            // Nothing when no line is waiting: the timer finds none and does nothing.
            let due = MonoTime(at.0.saturating_add(PANEL_EVERY_NS));
            self.timers.set(cx, TimerKind::Panel, due);
            return;
        }
        let Some(text) = live.cutter.screen(part != ScreenPart::Lines) else { return };
        if !self.hud.show_reply_part(live.turn, text, part) {
            return;
        }
        if !live.begun() {
            self.turns.forget_rest();
        }
        live.panel_at = Some(now);
        if !self.hud.keeps_a_deep_answer() {
            self.announcements.panel_notice(None);
        }
    }

    /// Speaks clauses of the reply: the first starts its utterance, the rest are added to it.
    /// While Eileen cannot speak they go to the HUD's line instead: a new line at the first, and
    /// added to it after.
    fn reply(&mut self, cx: &mut Cx<'_>, clauses: Vec<String>, close: bool) {
        let can_speak = self.can_speak();
        let Some(live) = self.brain.live.as_mut() else { return };
        let (turn, speak) = (live.turn, live.speak);
        if live.silenced {
            return;
        }
        live.message.gives(&clauses);
        // The first complete clause can arrive after the call.
        if live.on_hud || !can_speak || matches!(live.transcript, Transcript::DuringCall { .. }) {
            let text = clauses.join(" ");
            if text.trim().is_empty() {
                return;
            }
            let owner = Owner::turn(turn);
            if live.on_hud {
                self.hud.append(owner, &text);
            } else {
                // A reply that she had begun to say goes on from its rest (`brain_reply_on_hud`).
                // This one begins here.
                self.turns.forget_rest();
                live.on_hud = true;
                self.hud.show(owner, &text);
            }
            return;
        }
        match speak {
            Some(speak) if self.turns.speaking() == Some(speak) => {
                let voice = self.voice_for(SpeakCause::Reply);
                let mut out = Vec::new();
                self.turns.append(speak, &voice, clauses, &mut out);
                if close {
                    self.turns.close(speak, &mut out);
                }
                self.apply(cx, out);
            }
            Some(_) => self.silence_reply(),
            None => {
                if clauses.is_empty() {
                    return;
                }
                self.stop_speaking(cx, false);
                let started =
                    self.start_speaking(cx, Owner::turn(turn), SpeakCause::Reply, clauses);
                let Some(speak) = started else {
                    self.silence_reply();
                    return;
                };
                if let Some(live) = self.brain.live.as_mut() {
                    live.speak = Some(speak);
                }
                if close {
                    let mut out = Vec::new();
                    self.turns.close(speak, &mut out);
                    self.apply(cx, out);
                }
            }
        }
    }

    const fn silence_reply(&mut self) {
        if let Some(live) = self.brain.live.as_mut() {
            live.silenced = true;
        }
    }

    /// The user stopped the utterance `speak`: when it is the reply in flight, nothing more of it
    /// is spoken or shown.
    pub(crate) fn brain_reply_stopped(&mut self, speak: SpeakId) {
        if self.brain.live.as_ref().is_some_and(|live| live.speak == Some(speak)) {
            self.silence_reply();
        }
    }

    /// The utterance `speak` will not be heard to its end, and its text is on the HUD: when it
    /// is the reply in flight, the rest of the reply follows it there.
    pub(crate) fn brain_reply_on_hud(&mut self, speak: SpeakId) {
        if let Some(live) = self.brain.live.as_mut().filter(|live| live.speak == Some(speak)) {
            live.on_hud = true;
        }
    }
}

const fn verbosity_word(verbosity: Verbosity) -> &'static str {
    match verbosity {
        Verbosity::Brief => "brief",
        Verbosity::Normal => "normal",
        Verbosity::Detailed => "detailed",
    }
}

const fn humor_word(humor: Humor) -> &'static str {
    match humor {
        Humor::Off => "off",
        Humor::Light => "light",
        Humor::Playful => "playful",
    }
}
