//! Eileen speaking (BUILD.md sections 2.2 and 2.8): starting an utterance, carrying out what the
//! turn-taking machine asks for, the conversation window that opens when she stops, mute, and
//! the announcements that wait for a quiet moment. What she cannot say aloud during a call,
//! while muted or while speech is down goes to the HUD's line instead.

use eileen_contracts::bus::{BusEvent, SpeakCause};
use eileen_contracts::core_io::{AudioCmd, Effect};
use eileen_contracts::ids::{JobId, MonoTime, SpeakId, TraceCtx, TurnId};
use eileen_contracts::speech::SaidBy;

use crate::addressee::content_words;
use crate::announce::Due;
use crate::brain::Live;
use crate::clauses::Cutter;
use crate::spans::SpeakParent;
use crate::turn::{Out, Verdict};
use crate::{Core, Current, Cx, TimerKind};

/// Nanoseconds in a millisecond.
const NS_PER_MS: u64 = 1_000_000;

/// The device normally confirms a stop on its next 10 ms callback. Allow two whole
/// reporting intervals before falling back to the latest position.
const STOP_WAIT_NS: u64 = 100 * NS_PER_MS;

/// One request can be waiting for the prefix, the cut word or the floor. A new request
/// interrupts it just as it would a reply that had already started. A "go on" asked during a
/// call keeps to the HUD even if the call ends before the stop report.
pub(crate) enum AfterStop {
    Brain(Box<Live>),
    Say {
        turn: TurnId,
        cause: SpeakCause,
        text: String,
    },
    GoOn {
        turn: TurnId,
        during_call: bool,
    },
    /// The rest of the answer to `turn` ([`Core::finish_answer`]).
    Finish {
        turn: TurnId,
    },
}

impl AfterStop {
    pub(crate) const fn turn(&self) -> TurnId {
        match self {
            Self::Brain(live) => live.turn,
            Self::Say { turn, .. } | Self::GoOn { turn, .. } | Self::Finish { turn } => *turn,
        }
    }
}

/// An answer that Eileen did not finish, since the turn `by` started to talk over it. She says the
/// rest when that turn was not for her, unless she was told anything else, was muted or could not
/// speak in between ([`Core::finish_answer`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cut {
    pub(crate) by: TurnId,
    /// The turn she was answering.
    pub(crate) of: TurnId,
}

/// What Eileen last said, for the follow-up feature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LastSpoken {
    pub(crate) at: MonoTime,
    /// What was heard of it.
    pub(crate) heard: String,
    pub(crate) words: Vec<String>,
    pub(crate) job: Option<JobId>,
}

/// What an utterance belongs to: a turn it answers, or a job it announces.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Owner {
    turn: Option<TurnId>,
    job: Option<JobId>,
}

impl Owner {
    /// A reply to `turn`.
    pub(crate) const fn turn(turn: TurnId) -> Self {
        Self { turn: Some(turn), job: None }
    }

    /// An announcement about `job`.
    pub(crate) const fn job(job: JobId) -> Self {
        Self { turn: None, job: Some(job) }
    }
}

/// `text` cut into clauses the way a brain reply is.
pub(crate) fn clauses_of(text: &str) -> Vec<String> {
    let mut cutter = Cutter::default();
    let mut clauses = cutter.push(text);
    clauses.extend(cutter.finish());
    clauses
}

/// An ended utterance, as the turn-taking machine reports it.
struct Ended {
    speak: SpeakId,
    text: String,
    heard_chars: u32,
    interrupted: bool,
    resumed: bool,
}

impl Core {
    /// Cuts `text` into clauses and closes it at once. While Eileen cannot speak it goes to
    /// the HUD instead. Nothing is said while another utterance holds the floor.
    pub(crate) fn say(
        &mut self,
        cx: &mut Cx<'_>,
        owner: Owner,
        cause: SpeakCause,
        text: &str,
    ) -> Option<SpeakId> {
        if !self.can_speak() || owner.turn.is_some_and(|turn| self.turns.heard_during_call(turn)) {
            self.hud.show(owner, text);
            return None;
        }
        if self.turns.waiting_for_stop()
            && let Some(turn) = owner.turn
        {
            self.after_stop = Some(AfterStop::Say { turn, cause, text: text.to_owned() });
            return None;
        }
        let speak = self.start_speaking(cx, owner, cause, clauses_of(text))?;
        let mut out = Vec::new();
        self.turns.close(speak, &mut out);
        self.apply(cx, out);
        Some(speak)
    }

    /// Starts an utterance of `clauses`, left open for more.
    pub(crate) fn start_speaking(
        &mut self,
        cx: &mut Cx<'_>,
        owner: Owner,
        cause: SpeakCause,
        clauses: Vec<String>,
    ) -> Option<SpeakId> {
        let speak = SpeakId::from_parts(cx.mint(), cx.random());
        let chars: usize = clauses.iter().map(|clause| clause.chars().count()).sum();
        let voice = self.voice_for(cause);
        let mut out = Vec::new();
        if !self.turns.speak(speak, cause, &voice, clauses, &mut out) {
            return None;
        }
        self.floor.speaks(cause == SpeakCause::Reply);
        self.hud.clear();
        if cause != SpeakCause::Approval {
            self.credits.says_something_else(cx.now);
        }
        let Owner { turn, job } = owner;
        self.current = Some(Current { speak, cause, turn, job, show_rest: false, news: None });
        let parent = owner.turn.map_or(SpeakParent::Root, SpeakParent::Turn);
        self.spans.open_speak(speak, parent, cause, chars);
        self.apply(cx, out);
        Some(speak)
    }

    /// The voice for an utterance: the announcement voice for announcements, else the live
    /// voice; empty for the default voice in `models.toml`.
    pub(crate) fn voice_for(&self, cause: SpeakCause) -> String {
        let voice = &self.config.config.voice;
        let chosen = match cause {
            SpeakCause::Announcement => voice.announcements.as_ref().or(voice.live.as_ref()),
            SpeakCause::Narration => voice.narration.as_ref().or(voice.live.as_ref()),
            SpeakCause::Reply
            | SpeakCause::Approval
            | SpeakCause::Clarification
            | SpeakCause::Error
            | SpeakCause::FirstRun
            | SpeakCause::SessionSay => voice.live.as_ref(),
        };
        chosen.cloned().unwrap_or_default()
    }

    /// What the utterance `speak` belongs to, while it holds the floor.
    fn owner_of(&self, speak: SpeakId) -> Owner {
        self.current
            .as_ref()
            .filter(|current| current.speak == speak)
            .map_or_else(Owner::default, |current| Owner { turn: current.turn, job: current.job })
    }

    /// The turn that Eileen is answering aloud.
    pub(crate) fn answering(&self) -> Option<TurnId> {
        self.current
            .as_ref()
            .filter(|current| current.cause == SpeakCause::Reply)
            .filter(|current| self.turns.speaking() == Some(current.speak))
            .and_then(|current| current.turn)
    }

    /// The correlation of the utterance holding the floor.
    fn current_ctx(&self) -> TraceCtx {
        self.current.as_ref().map_or_else(TraceCtx::default, |current| TraceCtx {
            turn: current.turn,
            job: current.job,
            call: None,
        })
    }

    /// Carries out what the turn-taking machine asked for, in order.
    pub(crate) fn apply(&mut self, cx: &mut Cx<'_>, outs: Vec<Out>) {
        for out in outs {
            let ctx = self.current_ctx();
            match out {
                Out::Audio(cmd) => {
                    let stopping = matches!(cmd, AudioCmd::Stop { .. });
                    cx.push(ctx, Effect::Audio(cmd));
                    if stopping && self.turns.waiting_for_stop() {
                        let at = MonoTime(cx.now.0.saturating_add(STOP_WAIT_NS));
                        self.timers.set(cx, TimerKind::Stop, at);
                    }
                }
                Out::Speech(cmd) => cx.push(ctx, Effect::Speech(cmd)),
                Out::Started { speak, cause, text } => {
                    cx.emit(ctx, BusEvent::Speaking { speak, cause, text });
                }
                Out::Stopped { speak, text, heard_chars, interrupted, resumed } => {
                    self.spoke(cx, Ended { speak, text, heard_chars, interrupted, resumed });
                }
                Out::Unspoken { speak, text } => {
                    // Before any more of the same reply already shown, which it precedes.
                    self.hud.first(self.owner_of(speak), &text);
                    self.brain_reply_on_hud(speak);
                }
                Out::BargeIn { speak } => self.spans.open_barge_in(speak),
                Out::BargeInEnded { speak } => self.spans.close_barge_in(speak),
                Out::DecideBy(at) => self.timers.set(cx, TimerKind::BargeIn, at),
                Out::Muted(muted) => cx.emit(TraceCtx::default(), BusEvent::MuteChanged { muted }),
            }
        }
    }

    /// An utterance ended: `SpeakingStopped`, its spans close, and the conversation window
    /// opens.
    fn spoke(&mut self, cx: &mut Cx<'_>, ended: Ended) {
        let ctx = self.current_ctx();
        let Ended { speak, text, heard_chars, interrupted, resumed } = ended;
        cx.emit(ctx, BusEvent::SpeakingStopped { speak, heard_chars, interrupted, resumed });
        self.spans.close_speak(speak, heard_chars, interrupted);
        self.timers.cancel(cx, TimerKind::Stop);
        let owner = self.owner_of(speak);
        // While a question waits for this report, the line is what says that it was taken. Talk
        // that may not be for her takes no line.
        let asked = matches!(&self.after_stop, Some(AfterStop::Brain(live)) if !live.unsure());
        // No speaker took her question about paid credits, so the user reads it on the HUD.
        let approval = self.current.as_ref().is_some_and(|now| now.cause == SpeakCause::Approval);
        if approval && (!interrupted || self.no_speaker) {
            self.credits.asked_aloud(cx.now, self.config.config.approvals.voice_window_s);
        }
        if let Some(current) = self.current.take().filter(|current| current.show_rest)
            && let Some(rest) = self.turns.rest()
        {
            if let Some(line) = current.news.filter(|_| self.no_speaker) {
                // It waits for a speaker with the other news, to be told from its beginning.
                self.announcements.put_back(line);
                self.turns.forget_rest();
            } else if !asked {
                // A mute or a call cut playback short. More of the reply may have reached the HUD
                // while the stop was in flight, or earlier because speech went down: the part the
                // device had yet to play goes in front of it.
                self.hud.lead(owner, rest);
            }
        }
        if approval {
            // "Go on" has her ask it whole, and listen for the answer.
            self.turns.forget_rest();
        }
        let heard: String = text.chars().take(heard_chars as usize).collect();
        self.keep_line(None, SaidBy::Eileen, &heard, cx.now);
        self.last_spoken =
            Some(LastSpoken { at: cx.now, heard, words: content_words(&text), job: owner.job });
        let conversation = self.config.config.conversation;
        let until = self.window.spoke(cx.now, conversation.follow_up_s, conversation.window_s);
        let until_ms =
            u32::try_from(until.0.saturating_sub(cx.now.0) / NS_PER_MS).unwrap_or(u32::MAX);
        cx.emit(TraceCtx::default(), BusEvent::ConversationWindow { open: true, until_ms });
        self.timers.set(cx, TimerKind::Window, until);
        if let Some(next) = self.after_stop.take() {
            let turn = next.turn();
            match next {
                AfterStop::Brain(live) => self.start_brain_turn(cx, *live),
                AfterStop::Say { cause, text, .. } => {
                    self.say(cx, Owner::turn(turn), cause, &text);
                }
                AfterStop::GoOn { during_call, .. } => self.go_on(cx, turn, during_call),
                AfterStop::Finish { .. } => drop(self.says_rest(cx, turn, false)),
            }
            self.spans.close_turn_if_done(turn);
        }
    }

    /// The conversation window's timer fired.
    pub(crate) fn window_deadline(&mut self, cx: &mut Cx<'_>) {
        if self.window.expire(cx.now) {
            cx.emit(TraceCtx::default(), BusEvent::ConversationWindow { open: false, until_ms: 0 });
        }
    }

    /// Stops whatever Eileen is saying; `interrupted` keeps its heard prefix and its rest.
    pub(crate) fn stop_speaking(&mut self, cx: &mut Cx<'_>, interrupted: bool) {
        let mut out = Vec::new();
        self.turns.stop(interrupted, &mut out);
        self.apply(cx, out);
    }

    /// Applies a verdict on a barge-in.
    pub(crate) fn resolve_barge_in(&mut self, cx: &mut Cx<'_>, verdict: Verdict) {
        let mut out = Vec::new();
        self.turns.resolve_barge_in(verdict, &mut out);
        self.apply(cx, out);
    }

    /// Ignore late events for a turn cut off by mute, speech loss or a newer turn.
    pub(crate) fn retire_hearing(&mut self) {
        if let Some(open) = self.turns.end_of_turn() {
            self.handled.first_time(open);
        }
        self.partial = None;
    }

    /// A mute, a call or a lost device cuts Eileen off mid-sentence. Once her last position is
    /// known, what the user had not heard goes to the HUD, and when it was the reply in flight, the
    /// rest of the reply follows it there. A stop already owed keeps its rest for "go on".
    fn silence_to_hud(&mut self) {
        self.cut = None;
        if let Some(speak) = self.turns.speaking() {
            if let Some(current) = self.current.as_mut() {
                current.show_rest = true;
            }
            self.brain_reply_on_hud(speak);
        }
    }

    /// The user said something newer than what a mute or a lost device cut off, so that does not come
    /// to the HUD any more. News does.
    pub(crate) const fn give_up_rest(&mut self) {
        if let Some(current) = self.current.as_mut() {
            current.show_rest &= current.news.is_some();
        }
    }

    /// No device takes her sound: the one that did is gone, or there was none. What was not heard
    /// goes to the HUD, as on a mute. Her next words are tried aloud all the same and come back
    /// here for as long as there is no device, so a report that never came cannot keep her silent.
    pub(crate) fn speaker_lost(&mut self, cx: &mut Cx<'_>) {
        self.no_speaker = true;
        self.silence_to_hud();
        self.stop_speaking(cx, true);
    }

    /// Muting stops capture and Eileen. A call command is confirmed only on the HUD.
    pub(crate) fn set_mute(&mut self, cx: &mut Cx<'_>, muted: bool, during_call: bool) {
        if muted {
            self.floor.over();
            self.retire_hearing();
            self.judge_muted(cx);
            self.silence_to_hud();
        }
        let mut out = Vec::new();
        if self.turns.change_mute(muted, during_call, &mut out) {
            self.mute_epoch = self.mute_epoch.next();
        }
        self.apply(cx, out);
    }

    /// The first step after a restart from a snapshot that holds a mute: capture goes off again,
    /// and the new process's audio component takes that mute before it opens the microphone
    /// (invariant 9).
    /// The mute itself did not change, so nothing announces it.
    pub(crate) fn resume_mute(&mut self, cx: &mut Cx<'_>) {
        if self.turns.muted() {
            self.apply(cx, vec![Out::Audio(AudioCmd::SetCapture(false))]);
        }
    }

    /// Another app took or released the microphone. Taking it stops playback and synthesis
    /// without changing capture or the user's mute; the speech ring may now replay call audio.
    /// A change asks the audio component to stamp it with a capture frame (decision D107); a
    /// notice repeated is not sent on, since a second release would count back over the gap.
    pub(crate) fn set_mic_in_use_elsewhere(&mut self, cx: &mut Cx<'_>, in_use: bool) {
        if in_use {
            self.replay_may_include_call = true;
            self.partial = None;
            self.judge_in_call(cx);
            self.silence_to_hud();
        }
        let mut out = Vec::new();
        if self.turns.mic_in_use_elsewhere() != in_use {
            out.push(Out::Audio(AudioCmd::MicElsewhere(in_use)));
        }
        self.turns.set_mic_in_use_elsewhere(in_use, &mut out);
        self.apply(cx, out);
    }

    /// After every step: speaks the next announcement once the conversation has been quiet for
    /// a second, or sets the timer that brings the step that will. Announcements wait while
    /// nobody can hear Eileen: muted, with speech down or without a speaker. They wait too while a
    /// user who called her by name may be about to say what for.
    pub(crate) fn announce(&mut self, cx: &mut Cx<'_>) {
        // The panel remains visible. Its notice must not play on unmute or speech recovery.
        if !self.can_be_heard() {
            self.announcements.panel_notice(None);
        }
        // Without a speaker the HUD shows what waits, so this waits for no pause.
        if self.no_speaker
            && !self.turns.mic_in_use_elsewhere()
            && let Some(summary) = self.announcements.take_summary()
        {
            self.announcements.push(summary);
        }
        // While the user can answer her aloud she says nothing else, and words that wait for the
        // judge may be a question.
        let waits = self.credits.listens(cx.now) || self.judge.holds();
        let quiet = self.turns.quiet() && self.can_be_heard() && !waits;
        let called = self.floor.open_call(cx.now).filter(|_| quiet && self.announcements.waiting());
        self.announcements.note_quiet(quiet && called.is_none(), cx.now);
        if let Some(until) = called {
            self.timers.set(cx, TimerKind::Announce, until);
        }
        match self.announcements.due(cx.now) {
            Due::Never => {}
            Due::At(at) => self.timers.set(cx, TimerKind::Announce, at),
            Due::Now if self.announcements.take_question() => self.ask_aloud(cx),
            Due::Now => {
                let of_the_panel = self.announcements.next_is_of_the_panel();
                let summary = self.announcements.take_summary();
                let of_the_panel = of_the_panel && summary.is_none();
                let Some(next) = summary.or_else(|| self.announcements.pop()) else { return };
                let owner = Owner { turn: None, job: next.job };
                let words = next.words(cx.at, &self.config.local_time);
                let said = self.say(cx, owner, SpeakCause::Announcement, &words);
                if let Some(current) = self.current.as_mut().filter(|_| said.is_some()) {
                    current.news = Some(next);
                }
                if of_the_panel {
                    self.hud.told_of_answer();
                }
            }
        }
    }
}
