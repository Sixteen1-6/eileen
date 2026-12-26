//! Turn-taking (BUILD.md sections 2.2 and 2.8): who holds the floor, Eileen's utterance and
//! its playback accounting, barge-in with pause-then-decide, the heard prefix, mute and calls.
//!
//! [`Turns`] is pure, cloneable and hashable: `Core::step` delegates every turn-taking input to
//! it, and `turn::exhaustive` (`eileen-sim`'s `exhaustive` module) clones a state to share each
//! prefix of the sequences it enumerates and hashes it to skip states already explored. It
//! decides nothing about meaning. Whether an utterance was addressed, a backchannel or "stop" is
//! the core's call, handed back through [`Turns::resolve_barge_in`] and [`Turns::stop`]; what
//! the machine wants done comes out as [`Out`] values the core turns into effects.
//!
//! One utterance holds the floor at a time. Its clauses may arrive in several
//! `SpeechCmd::Speak` commands that name the same `SpeakId` (a brain reply is cut into clauses
//! as its text streams in), numbered on across them; [`Turns::close`] says no more will come.
//! A stop silences it at once. Between playback reports only the device knows the final
//! sample, so the interrupted utterance waits for `Stopped` or the core's deadline before
//! giving up its heard prefix and the rest for "go on".

use eileen_contracts::bus::SpeakCause;
use eileen_contracts::core_io::{AudioCmd, Earcon};
use eileen_contracts::ids::{MonoTime, SpeakId, TurnId};
use eileen_contracts::speech::SpeechCmd;

use crate::clauses::says_something;

/// How far barge-in ducks playback at the first speech window, dB (section 2.8).
pub const DUCK_DB: i8 = -20;

/// Consecutive speech windows that pause playback: three 32 ms windows, 96 ms.
pub const PAUSE_WINDOWS: u8 = 3;

/// How long the core has to decide after a pause, and how long a duck that never paused lasts,
/// in nanoseconds of virtual time (600 ms, section 2.8 and invariant 2).
pub const DECIDE_NS: u64 = 600_000_000;

/// Who holds the floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Nobody: Eileen is silent, nothing is pending and the user is not speaking.
    Idle,
    /// The user is speaking a turn.
    Hearing,
    /// A brain turn is in flight and Eileen has not started its answer.
    Thinking,
    /// Eileen is speaking.
    Speaking,
}

/// The core's decision after a barge-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// A backchannel, or speech that was not addressed: resume from the paused sample.
    Resume,
    /// Stop playback and cancel synthesis.
    Stop,
}

/// What the machine asks the core to do, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// An audio command.
    Audio(AudioCmd),
    /// A speech command.
    Speech(SpeechCmd),
    /// An utterance began (the core emits `Speaking`).
    Started {
        /// The utterance.
        speak: SpeakId,
        /// Why Eileen speaks.
        cause: SpeakCause,
        /// Its first clauses.
        text: String,
    },
    /// An utterance ended (the core emits `SpeakingStopped`).
    Stopped {
        /// The utterance.
        speak: SpeakId,
        /// Its whole text so far.
        text: String,
        /// Characters the user heard.
        heard_chars: u32,
        /// Whether the user or a command cut it short.
        interrupted: bool,
        /// Whether it resumed after a barge-in.
        resumed: bool,
    },
    /// Text of the utterance that will not be heard, because the speech process made no
    /// clause or no sound of it or went down first: the core shows it on the HUD instead.
    Unspoken {
        /// The utterance.
        speak: SpeakId,
        /// The text.
        text: String,
    },
    /// A barge-in began: playback is ducked.
    BargeIn {
        /// The utterance.
        speak: SpeakId,
    },
    /// The barge-in ended, resumed or stopped.
    BargeInEnded {
        /// The utterance.
        speak: SpeakId,
    },
    /// Set the barge-in decision timer for this instant, replacing any earlier one.
    DecideBy(MonoTime),
    /// The microphone was muted or unmuted.
    Muted(bool),
}

/// One clause of an utterance.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Clause {
    text: String,
    /// Its samples, once the speech process reported it ready.
    samples: Option<u32>,
}

/// Where a barge-in stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Barge {
    None,
    /// Ducked; `run` consecutive windows so far, the last numbered `window`.
    Ducked {
        window: u8,
        run: u8,
    },
    /// A pause was requested. Only the device's report fixes the position.
    Paused {
        reported: bool,
    },
}

/// The utterance holding the floor.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Utterance {
    speak: SpeakId,
    clauses: Vec<Clause>,
    /// No more clauses will come.
    closed: bool,
    /// The end of the ready clauses when the last drain arrived. A drain carries no
    /// clause number, and more audio may have been queued since the device sent it.
    drained_through: Option<(usize, u32)>,
    /// The clause and sample the device explicitly reported.
    clause: usize,
    samples: u32,
    resumed: bool,
    barge: Barge,
}

impl Utterance {
    fn text(&self) -> String {
        join(self.clauses.iter().map(|clause| clause.text.as_str()))
    }

    /// Whether nothing is left to play: the device ran dry, and every clause since, if any, was
    /// synthesized and has no sound. More text can arrive after that.
    fn all_drained(&self) -> bool {
        let from = self.drained_through.map_or(0, |(last, _)| last + 1);
        self.clauses.iter().skip(from).all(|clause| clause.samples == Some(0))
    }

    /// The text that had sound, and the words that came back with none ("..." has no words).
    fn split_silent(&self) -> (String, String) {
        let (silent, heard): (Vec<&Clause>, Vec<&Clause>) =
            self.clauses.iter().partition(|c| c.samples == Some(0));
        let words = silent.iter().filter(|c| says_something(&c.text));
        (join(heard.iter().map(|c| &c.text)), join(words.map(|c| &c.text)))
    }

    const fn pause_confirmed(&self) -> bool {
        matches!(self.barge, Barge::Paused { reported: true })
    }

    /// Keep the furthest reported position.
    fn advance(&mut self, clause: usize, samples: u32) {
        if clause < self.clauses.len() && (clause, samples) > (self.clause, self.samples) {
            self.clause = clause;
            self.samples = samples;
        }
    }

    /// The heard prefix (the clauses played in full, then the playing clause's characters in
    /// proportion to its samples played) and the rest, from the start of the cut word unless only
    /// its full stop was cut.
    fn split_heard(&self) -> (String, String) {
        let (mut heard, mut rest): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        for (index, clause) in self.clauses.iter().enumerate() {
            match index.cmp(&self.clause) {
                std::cmp::Ordering::Less => heard.push(clause.text.clone()),
                std::cmp::Ordering::Greater => rest.push(clause.text.clone()),
                std::cmp::Ordering::Equal => {
                    let chars: Vec<char> = clause.text.chars().collect();
                    let cut = heard_chars_of(chars.len(), self.samples, clause.samples);
                    heard.push(chars.iter().take(cut).collect());
                    if !chars.iter().skip(cut).any(|c| c.is_alphanumeric()) {
                        continue;
                    }
                    let mut start = cut.min(chars.len());
                    while start > 0 && chars.get(start - 1).is_some_and(|c| !c.is_whitespace()) {
                        start -= 1;
                    }
                    rest.push(chars.iter().skip(start).collect());
                }
            }
        }
        (join(heard), join(rest))
    }
}

/// The characters of a clause of `chars` characters heard after `played` of its `total`
/// samples, in proportion to time.
fn heard_chars_of(chars: usize, played: u32, total: Option<u32>) -> usize {
    let Some(total) = total.filter(|total| *total > 0) else { return 0 };
    let chars = u64::try_from(chars).unwrap_or(u64::MAX);
    let heard = chars.saturating_mul(u64::from(played.min(total))) / u64::from(total);
    usize::try_from(heard).unwrap_or(usize::MAX)
}

/// Joins the non-empty pieces, trimmed, with single spaces.
fn join<S: AsRef<str>>(pieces: impl IntoIterator<Item = S>) -> String {
    let mut out = String::new();
    for piece in pieces {
        let piece = piece.as_ref().trim();
        if piece.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(piece);
    }
    out
}

/// A final transcript can arrive after the other app releases the microphone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Hearing {
    turn: TurnId,
    during_call: bool,
}

/// Turn-taking state: pure, with no IO and no clock of its own. It hashes, so an exhaustive
/// search can key the states it has explored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Turns {
    muted: bool,
    mic_in_use_elsewhere: bool,
    hearing: Option<Hearing>,
    thinking: Option<TurnId>,
    utterance: Option<Utterance>,
    /// Silent, waiting only for the device's final position.
    stopping: Option<Utterance>,
    /// What the user heard of the last interrupted utterance, for the next brain turn.
    heard: Option<String>,
    /// What they did not hear of it, for "go on".
    rest: Option<String>,
}

impl Turns {
    /// A machine with nobody speaking, muted or not.
    #[must_use]
    pub fn new(muted: bool) -> Self {
        Self { muted, ..Self::default() }
    }

    /// Who holds the floor.
    #[must_use]
    pub const fn phase(&self) -> Phase {
        if self.utterance.is_some() {
            Phase::Speaking
        } else if self.thinking.is_some() {
            Phase::Thinking
        } else if self.hearing.is_some() {
            Phase::Hearing
        } else {
            Phase::Idle
        }
    }

    /// Whether the microphone is muted.
    #[must_use]
    pub const fn muted(&self) -> bool {
        self.muted
    }

    /// Whether another app is using the microphone. Eileen still listens for her name.
    #[must_use]
    pub const fn mic_in_use_elsewhere(&self) -> bool {
        self.mic_in_use_elsewhere
    }

    /// Whether any of this utterance was heard during a call, even if it has since ended.
    #[must_use]
    pub fn heard_during_call(&self, turn: TurnId) -> bool {
        self.mic_in_use_elsewhere || self.hearing.is_some_and(|h| h.turn == turn && h.during_call)
    }

    /// The only turn whose partials and final can still be accepted.
    pub(crate) fn hearing(&self) -> Option<TurnId> {
        self.hearing.map(|hearing| hearing.turn)
    }

    /// A call can overlap an open turn or the audio replayed under a new ID.
    pub(crate) const fn mark_call_overlap(&mut self) {
        if let Some(hearing) = &mut self.hearing {
            hearing.during_call = true;
        }
    }

    /// Whether speech and earcons may sound (invariant 9).
    #[must_use]
    pub const fn audio_allowed(&self) -> bool {
        !self.muted && !self.mic_in_use_elsewhere
    }

    /// Whether the user and Eileen are both quiet and no brain turn is pending.
    #[must_use]
    pub const fn quiet(&self) -> bool {
        matches!(self.phase(), Phase::Idle) && !self.waiting_for_stop()
    }

    /// Whether the last interruption still needs the device's position.
    pub(crate) const fn waiting_for_stop(&self) -> bool {
        self.stopping.is_some()
    }

    /// A follow-up can refer to the interrupted reply before the final sample is known.
    pub(crate) fn stopping_text(&self) -> Option<String> {
        self.stopping.as_ref().map(Utterance::text)
    }

    /// What was said so far of the utterance holding the floor, or of the one that is stopping, and
    /// the next two words, since the device's last report may be a word old.
    pub(crate) fn said_so_far(&self) -> Option<String> {
        let (heard, rest) = self.utterance.as_ref().or(self.stopping.as_ref())?.split_heard();
        Some(join([heard.as_str()].into_iter().chain(rest.split_whitespace().take(2))))
    }

    /// The utterance holding the floor.
    #[must_use]
    pub fn speaking(&self) -> Option<SpeakId> {
        self.utterance.as_ref().map(|utterance| utterance.speak)
    }

    /// Whether a barge-in is under way (ducked or paused).
    #[must_use]
    pub fn barge_in(&self) -> bool {
        self.utterance.as_ref().is_some_and(|utterance| utterance.barge != Barge::None)
    }

    /// Whether playback is paused for a barge-in.
    #[must_use]
    pub fn paused(&self) -> bool {
        self.utterance.as_ref().is_some_and(|u| matches!(u.barge, Barge::Paused { .. }))
    }

    /// The brain turn in flight, if any.
    #[must_use]
    pub const fn thinking(&self) -> Option<TurnId> {
        self.thinking
    }

    /// The user began speaking `turn`.
    pub fn speech_started(&mut self, turn: TurnId) {
        if !self.muted {
            self.hearing = Some(Hearing { turn, during_call: self.heard_during_call(turn) });
        }
    }

    /// The user's turn ended; returns the turn that was being heard.
    pub const fn end_of_turn(&mut self) -> Option<TurnId> {
        match self.hearing.take() {
            Some(hearing) => Some(hearing.turn),
            None => None,
        }
    }

    /// What the user did not hear of the last interrupted utterance, left for "go on".
    #[must_use]
    pub fn rest(&self) -> Option<&str> {
        self.rest.as_deref()
    }

    /// A brain turn is in flight.
    pub const fn think(&mut self, turn: TurnId) {
        self.thinking = Some(turn);
    }

    /// The brain turn `turn` ended.
    pub fn thought(&mut self, turn: TurnId) {
        if self.thinking == Some(turn) {
            self.thinking = None;
        }
    }

    /// A call stops playback and synthesis without changing capture or the user's mute.
    pub fn set_mic_in_use_elsewhere(&mut self, in_use: bool, out: &mut Vec<Out>) {
        self.mic_in_use_elsewhere = in_use;
        if in_use {
            self.mark_call_overlap();
            self.stop(true, out);
        }
    }

    /// Mutes or unmutes, stopping Eileen mid-sentence. Returns whether anything changed.
    /// Each earcon sounds outside the mute it confirms (invariant 9): the mute's before the
    /// change is announced, the unmute's after.
    pub fn set_mute(&mut self, muted: bool, out: &mut Vec<Out>) -> bool {
        self.change_mute(muted, false, out)
    }

    /// A spoken mute can reach the core after the call that made it silent.
    pub(crate) fn change_mute(
        &mut self,
        muted: bool,
        during_call: bool,
        out: &mut Vec<Out>,
    ) -> bool {
        if self.muted == muted {
            return false;
        }
        if muted {
            self.stop(true, out);
            if !during_call {
                self.earcon(Earcon::Muted, out);
            }
            self.hearing = None;
        }
        self.muted = muted;
        out.push(Out::Audio(AudioCmd::SetCapture(!muted)));
        out.push(Out::Muted(muted));
        if !muted && !during_call {
            self.earcon(Earcon::Unmuted, out);
        }
        true
    }

    /// Plays an earcon unless muted or in a call.
    pub fn earcon(&self, earcon: Earcon, out: &mut Vec<Out>) {
        if self.audio_allowed() {
            out.push(Out::Audio(AudioCmd::Earcon(earcon)));
        }
    }

    /// Starts an utterance. Refused (false) while muted or in a call, with no clauses, or while
    /// another utterance holds the floor or still owes its stop report.
    pub fn speak(
        &mut self,
        speak: SpeakId,
        cause: SpeakCause,
        voice: &str,
        clauses: Vec<String>,
        out: &mut Vec<Out>,
    ) -> bool {
        let clauses: Vec<String> = clauses.into_iter().filter(|c| !c.trim().is_empty()).collect();
        if !self.audio_allowed()
            || self.utterance.is_some()
            || self.waiting_for_stop()
            || clauses.is_empty()
        {
            return false;
        }
        let text = join(&clauses);
        self.heard = None;
        self.rest = None;
        self.utterance = Some(Utterance {
            speak,
            clauses: clauses
                .iter()
                .map(|clause| Clause { text: clause.clone(), samples: None })
                .collect(),
            closed: false,
            drained_through: None,
            clause: 0,
            samples: 0,
            resumed: false,
            barge: Barge::None,
        });
        out.push(Out::Started { speak, cause, text: text.clone() });
        out.push(Out::Speech(SpeechCmd::Speak {
            speak,
            voice: voice.to_owned(),
            clauses,
            whole_line: text,
        }));
        true
    }

    /// Adds clauses to the utterance `speak`, numbered on from its last.
    pub fn append(
        &mut self,
        speak: SpeakId,
        voice: &str,
        clauses: Vec<String>,
        out: &mut Vec<Out>,
    ) {
        let clauses: Vec<String> = clauses.into_iter().filter(|c| !c.trim().is_empty()).collect();
        let Some(utterance) = self.utterance.as_mut().filter(|u| u.speak == speak && !u.closed)
        else {
            return;
        };
        if clauses.is_empty() {
            return;
        }
        utterance
            .clauses
            .extend(clauses.iter().map(|clause| Clause { text: clause.clone(), samples: None }));
        let whole_line = join(&clauses);
        out.push(Out::Speech(SpeechCmd::Speak {
            speak,
            voice: voice.to_owned(),
            clauses,
            whole_line,
        }));
    }

    /// No more clauses will come for `speak`; it ends once its last sample is played.
    pub fn close(&mut self, speak: SpeakId, out: &mut Vec<Out>) {
        let Some(utterance) = self.utterance.as_mut().filter(|u| u.speak == speak) else {
            return;
        };
        utterance.closed = true;
        self.finish_if_done(out);
    }

    /// A report already on its way when playback stopped still counts.
    fn accounting(&mut self, speak: SpeakId) -> Option<&mut Utterance> {
        self.utterance.as_mut().or(self.stopping.as_mut()).filter(|u| u.speak == speak)
    }

    /// The speech process synthesized clause `clause` of `speak`. One with no sound may be all that
    /// was left of it, and then no `Drained` will come to say so.
    pub fn clause_ready(&mut self, speak: SpeakId, clause: u16, samples: u32, out: &mut Vec<Out>) {
        let Some(utterance) = self.accounting(speak) else { return };
        if let Some(entry) = utterance.clauses.get_mut(usize::from(clause)) {
            entry.samples = Some(samples);
        }
        self.finish_if_done(out);
    }

    /// Records a periodic playback position. Acknowledgments go through
    /// [`Self::device_paused`] and [`Self::device_stopped`] so they can settle a stop.
    pub fn played(&mut self, speak: SpeakId, clause: u16, samples: u32) {
        if let Some(utterance) = self.accounting(speak) {
            utterance.advance(usize::from(clause), samples);
        }
    }

    /// The device confirmed a pause. A stop can now settle at this sample without waiting.
    pub fn device_paused(&mut self, speak: SpeakId, clause: u16, samples: u32) {
        let Some(utterance) = self.accounting(speak) else { return };
        utterance.advance(usize::from(clause), samples);
        if let Barge::Paused { reported } = &mut utterance.barge {
            *reported = true;
        }
    }

    /// The device answered a stop, or stopped `speak` on its own.
    pub fn device_stopped(
        &mut self,
        speak: SpeakId,
        clause: u16,
        samples: u32,
        out: &mut Vec<Out>,
    ) {
        self.played(speak, clause, samples);
        if let Some(utterance) = self.stopping.take_if(|u| u.speak == speak) {
            self.record_stop(&utterance, true, out);
        } else if self.speaking() == Some(speak) {
            self.end(false, out);
        }
    }

    /// A dry device may never answer a stop. Only fall back to the inferred boundary
    /// if neither the stop nor a confirmed pause gave us a final position.
    pub(crate) fn complete_stop(&mut self, out: &mut Vec<Out>) {
        if let Some(mut utterance) = self.stopping.take() {
            if !utterance.pause_confirmed()
                && let Some((clause, samples)) = utterance.drained_through
            {
                utterance.advance(clause, samples);
            }
            self.record_stop(&utterance, true, out);
        }
    }

    /// The queue ran dry, with all the sound of the clauses ready so far played: playback drops a
    /// report that audio queued since has made stale. A stop can let an old drain through after the next clause
    /// became ready, so keep this estimate separate from the device's position.
    pub fn drained(&mut self, speak: SpeakId, out: &mut Vec<Out>) {
        let Some(utterance) = self.accounting(speak) else { return };
        utterance.drained_through =
            utterance.clauses.iter().map_while(|c| c.samples).enumerate().last();
        self.finish_if_done(out);
    }

    /// The speech process finished what `speak` was sent. An utterance it made no clause for
    /// (speech is down, section 6.6) ends here, unheard, rather than holding the floor, and its
    /// text goes to the HUD.
    pub fn speak_done(&mut self, speak: SpeakId, out: &mut Vec<Out>) {
        let Some(utterance) = self.utterance.as_ref().filter(|utterance| {
            utterance.speak == speak && utterance.clauses.iter().all(|c| c.samples.is_none())
        }) else {
            return;
        };
        out.push(Out::Unspoken { speak, text: utterance.text() });
        self.end(false, out);
    }

    /// The speech process went down and will synthesize nothing more. The utterance keeps the
    /// clauses it had synthesized in order from the first, whose samples the audio driver holds
    /// and plays, and is closed; the text of the rest goes to the HUD. With no clause
    /// synthesized it ends here, unheard.
    pub fn speech_lost(&mut self, out: &mut Vec<Out>) {
        let Some(utterance) = self.utterance.as_mut() else { return };
        let mut ready = utterance.clauses.iter().take_while(|c| c.samples.is_some()).count();
        if utterance.clauses.iter().take(ready).all(|c| c.samples == Some(0)) {
            ready = 0;
        }
        let lost = utterance.clauses.split_off(ready);
        utterance.closed = true;
        let (speak, drained) = (utterance.speak, utterance.all_drained());
        if !lost.is_empty() {
            let text = join(lost.iter().map(|clause| clause.text.as_str()));
            out.push(Out::Unspoken { speak, text });
        }
        if ready == 0 {
            self.end(false, out);
        } else if drained {
            self.finish(out);
        }
    }

    /// One barge-in window while `speak` plays: duck at the first, pause at the third
    /// consecutive one.
    pub fn barge_in_window(
        &mut self,
        now: MonoTime,
        speak: SpeakId,
        window: u8,
        out: &mut Vec<Out>,
    ) {
        let Some(utterance) = self.utterance.as_mut().filter(|u| u.speak == speak) else {
            return;
        };
        let deadline = MonoTime(now.0.saturating_add(DECIDE_NS));
        match utterance.barge {
            Barge::None => {
                utterance.barge = Barge::Ducked { window, run: 1 };
                out.push(Out::BargeIn { speak });
                out.push(Out::Audio(AudioCmd::Duck { db: DUCK_DB }));
                out.push(Out::DecideBy(deadline));
            }
            Barge::Ducked { window: last, run } => {
                let run = if window == last.wrapping_add(1) {
                    run.saturating_add(1)
                } else if window == last {
                    run
                } else {
                    1
                };
                if run >= PAUSE_WINDOWS {
                    utterance.barge = Barge::Paused { reported: false };
                    out.push(Out::Audio(AudioCmd::Pause { speak }));
                    out.push(Out::DecideBy(deadline));
                } else {
                    utterance.barge = Barge::Ducked { window, run };
                }
            }
            Barge::Paused { .. } => {}
        }
    }

    /// The decision timer fired. A duck that never paused is undone here (false); a pause
    /// needs the core's verdict now (true).
    pub fn barge_in_deadline(&mut self, out: &mut Vec<Out>) -> bool {
        let Some(utterance) = self.utterance.as_mut() else { return false };
        match utterance.barge {
            Barge::None => false,
            Barge::Ducked { .. } => {
                utterance.barge = Barge::None;
                out.push(Out::Audio(AudioCmd::Unduck));
                out.push(Out::BargeInEnded { speak: utterance.speak });
                false
            }
            Barge::Paused { .. } => true,
        }
    }

    /// Applies the core's verdict on a barge-in.
    pub fn resolve_barge_in(&mut self, verdict: Verdict, out: &mut Vec<Out>) {
        match verdict {
            Verdict::Stop => self.stop(true, out),
            Verdict::Resume => {
                let Some(utterance) = self.utterance.as_mut() else { return };
                let speak = utterance.speak;
                match utterance.barge {
                    Barge::None => return,
                    Barge::Paused { .. } => {
                        utterance.resumed = true;
                        out.push(Out::Audio(AudioCmd::Resume { speak }));
                        out.push(Out::Speech(SpeechCmd::Resume { speak }));
                    }
                    Barge::Ducked { .. } => {}
                }
                utterance.barge = Barge::None;
                out.push(Out::Audio(AudioCmd::Unduck));
                out.push(Out::BargeInEnded { speak });
            }
        }
    }

    /// Stops the utterance holding the floor, if any: playback stops and synthesis is
    /// cancelled. An interrupted utterance leaves its heard prefix for the next brain turn and
    /// its rest for "go on".
    pub fn stop(&mut self, interrupted: bool, out: &mut Vec<Out>) {
        let Some(speak) = self.speaking() else { return };
        out.push(Out::Audio(AudioCmd::Stop { speak }));
        out.push(Out::Speech(SpeechCmd::Cancel { speak }));
        self.end(interrupted, out);
    }

    /// End the barge-in at once. With no audio ready there is nothing to count, and a
    /// confirmed pause already tells us the exact sample.
    fn end(&mut self, interrupted: bool, out: &mut Vec<Out>) {
        let Some(utterance) = self.utterance.take() else { return };
        if utterance.barge != Barge::None {
            out.push(Out::Audio(AudioCmd::Unduck));
            out.push(Out::BargeInEnded { speak: utterance.speak });
        }
        if interrupted
            && !utterance.pause_confirmed()
            && utterance.clauses.iter().any(|clause| clause.samples.is_some())
        {
            self.stopping = Some(utterance);
        } else {
            self.record_stop(&utterance, interrupted, out);
        }
    }

    fn record_stop(&mut self, utterance: &Utterance, interrupted: bool, out: &mut Vec<Out>) {
        let (heard, rest) = utterance.split_heard();
        out.push(Out::Stopped {
            speak: utterance.speak,
            text: utterance.text(),
            heard_chars: u32::try_from(heard.chars().count()).unwrap_or(u32::MAX),
            interrupted,
            resumed: utterance.resumed,
        });
        self.heard = Some(heard).filter(|heard| interrupted && !heard.is_empty());
        self.rest = Some(rest).filter(|rest| interrupted && says_something(rest));
    }

    /// Ends the utterance once it is closed and nothing of it is left to play.
    fn finish_if_done(&mut self, out: &mut Vec<Out>) {
        if self.utterance.as_ref().is_some_and(|u| u.closed && u.all_drained()) {
            self.finish(out);
        }
    }

    /// Ends the utterance with every sample played. Words that came back with no sound were not
    /// heard, and go to the HUD.
    fn finish(&mut self, out: &mut Vec<Out>) {
        let Some(utterance) = self.utterance.take() else { return };
        if utterance.barge != Barge::None {
            out.push(Out::Audio(AudioCmd::Unduck));
            out.push(Out::BargeInEnded { speak: utterance.speak });
        }
        let (heard, silent) = utterance.split_silent();
        if !silent.is_empty() {
            out.push(Out::Unspoken { speak: utterance.speak, text: silent });
        }
        out.push(Out::Stopped {
            speak: utterance.speak,
            heard_chars: u32::try_from(heard.chars().count()).unwrap_or(u32::MAX),
            text: utterance.text(),
            interrupted: false,
            resumed: utterance.resumed,
        });
        self.heard = None;
        self.rest = None;
    }

    /// What the user heard of the last interrupted utterance, once: the next brain turn is
    /// told it.
    pub const fn take_heard(&mut self) -> Option<String> {
        self.heard.take()
    }

    /// A newer reply began on the HUD, so "go on" is about that one, as when she begins to speak.
    pub fn forget_rest(&mut self) {
        self.rest = None;
    }
}

#[cfg(test)]
mod tests;
