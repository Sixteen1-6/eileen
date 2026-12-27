//! Invariants 2, 9 and 10 over the audio path (BUILD.md section 4.7): what reached the core,
//! what it emitted, and each playback callback, in time order ([`AudioRecord`]). Invariant 3
//! ([`super::heard`]) follows the same records.
//!
//! Each invariant is a watch that follows the records one at a time, so `turn::exhaustive`
//! ([`crate::exhaustive`]) can carry it in every state it enumerates and prune by state, and a
//! named function that runs the watch over a whole trace. A watch's `aged` copy replaces every
//! time it holds by its age, so two states that differ only in when they happened hash alike.

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Effect, Input, UserInput};
use eileen_contracts::harness::BrainCmd;
use eileen_contracts::hud::HudInput;
use eileen_contracts::ids::{Envelope, SpeakId, TurnId};
use eileen_contracts::speech::{SpeechCmd, VoiceCalibration, VoiceEvent};
use eileen_core::CoreConfig;

use super::Violation;
use crate::resolver::normalise;

/// A barge-in window's length, ms: the speech process judges speech over Eileen in 32 ms
/// windows (section 2.8).
pub const WINDOW_MS: u64 = 32;
/// The consecutive window by which playback is paused.
pub const PAUSE_BY_WINDOW: u8 = 3;
/// The longest from the onset of speech over Eileen to silence, ms.
pub const ONSET_TO_SILENCE_MS: u64 = 150;
/// The longest a pause waits for its resume or its stop, ms.
pub const PAUSE_RESOLVES_MS: u64 = 600;
/// The longest from a mute the user asks for to capture off, ms: one 10 ms frame.
pub const CAPTURE_STOPS_MS: u64 = 10;
/// Samples of one clause handed to the device in one callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Handed {
    /// The utterance.
    pub speak: SpeakId,
    /// Its clause.
    pub clause: u16,
    /// Samples of that clause the callback took.
    pub samples: u32,
}

/// One thing on the audio path.
#[derive(Debug, Clone, PartialEq)]
pub enum AudioEvent {
    /// An input delivered to the core.
    Input(Input),
    /// An effect the core emitted.
    Effect(Effect),
    /// One playback callback and the samples it handed to the device, which may span a clause
    /// boundary.
    Callback(Vec<Handed>),
}

/// An [`AudioEvent`] at a virtual time.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioRecord {
    /// When, ms of virtual time.
    pub at_ms: u64,
    /// What.
    pub event: AudioEvent,
}

/// Invariant 2 over a trace that ends at `now_ms`: after a speech window while Eileen speaks,
/// playback is ducked by the next callback and paused by the callback after the third
/// consecutive window, and plays nothing while paused; onset to silence stays within
/// [`ONSET_TO_SILENCE_MS`]; and a pause is resumed or stopped within [`PAUSE_RESOLVES_MS`]. The
/// onset is the `SpeechStarted` of the user's speech over Eileen (the moment she began, if they
/// were already speaking), or the run's first window less one window when no `SpeechStarted`
/// came first or that window covers earlier speech.
pub fn barge_in_pauses_in_time(records: &[AudioRecord], now_ms: u64) -> Result<(), Violation> {
    let mut watch = BargeInWatch::default();
    for record in records {
        watch.see(record.at_ms, &record.event)?;
    }
    watch.by(now_ms)
}

/// Invariant 9's mute and microphone parts over a trace that ends at `now_ms`: capture is off
/// within one 10 ms frame of a mute the user asks for ([`CAPTURE_STOPS_MS`]) and by the first
/// callback after any mute; and while muted (asked for or announced) or while another app uses
/// the microphone, no utterance starts, nothing is sent to synthesis, no phrase plays and no
/// sample reaches the device. No earcon plays while the core's announced mute holds or while
/// another app uses the microphone: the earcon that confirms a mute comes before
/// `MuteChanged { muted: true }`, and the one that confirms an unmute after
/// `MuteChanged { muted: false }`. The world checks the leading name separately, where
/// the effects still carry their turn IDs.
pub fn nothing_sounds_while_muted(records: &[AudioRecord], now_ms: u64) -> Result<(), Violation> {
    let mut watch = MuteWatch::default();
    for record in records {
        watch.see(record.at_ms, &record.event)?;
    }
    watch.by(now_ms)
}

/// Where a barge-in stands, as invariant 2 follows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
enum Run {
    /// None under way.
    #[default]
    Quiet,
    /// Ducked after `count` consecutive windows, the last numbered `last`; the run's speech
    /// began at `onset_ms`.
    Ducked { last: u8, count: u8, onset_ms: u64 },
    /// Paused at `at_ms`, waiting for the core's verdict.
    Paused { at_ms: u64 },
}

/// Invariant 2, record by record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct BargeInWatch {
    /// The utterance holding the floor.
    floor: Option<SpeakId>,
    run: Run,
    /// When the window that needs a duck by the next callback came.
    duck_owed: Option<u64>,
    /// When the window that needs a pause by the next callback came.
    pause_owed: Option<u64>,
    /// After a pause, or a stop owed a pause: the run's onset, judged at the next callback.
    silence_due: Option<u64>,
    /// When the user's speech over the floor began, from a `SpeechStarted` no window has
    /// followed yet.
    speech: Option<u64>,
}

impl BargeInWatch {
    const N: u8 = 2;
    const NAME: &'static str = "barge_in_pauses_in_time";

    fn fail(detail: String) -> Result<(), Violation> {
        Err(Violation::new(Self::N, Self::NAME, detail))
    }

    /// Follows one record at `at_ms`. Any record past a pause's deadline, its own resume or
    /// stop included, breaks the invariant while the pause is undecided.
    pub fn see(&mut self, at_ms: u64, event: &AudioEvent) -> Result<(), Violation> {
        self.by(at_ms)?;
        match event {
            AudioEvent::Effect(Effect::Emit(BusEvent::Speaking { speak, .. })) => {
                // Speech already under way is over Eileen from the moment she begins.
                let speech = self.speech.map(|_| at_ms);
                *self = Self { floor: Some(*speak), speech, ..Self::default() };
            }
            AudioEvent::Effect(Effect::Emit(BusEvent::SpeakingStopped { speak, .. }))
                if self.floor == Some(*speak) =>
            {
                *self = Self { speech: self.speech, ..Self::default() };
            }
            AudioEvent::Input(Input::Voice(VoiceEvent::SpeechStarted { .. })) => {
                self.speech = Some(at_ms);
            }
            AudioEvent::Input(Input::Voice(
                VoiceEvent::SpeechEnded { .. } | VoiceEvent::EndOfTurn { .. },
            )) => self.speech = None,
            AudioEvent::Input(Input::Voice(VoiceEvent::BargeInWindow {
                speak, window, ..
            })) if self.floor == Some(*speak) => {
                self.window(at_ms, *window);
            }
            AudioEvent::Effect(Effect::Audio(cmd)) => self.audio(at_ms, cmd),
            AudioEvent::Callback(handed) => return self.callback(at_ms, handed),
            AudioEvent::Input(_) | AudioEvent::Effect(_) => {}
        }
        Ok(())
    }

    /// It is `now_ms`: a pause still undecided after [`PAUSE_RESOLVES_MS`] is a violation.
    pub fn by(&self, now_ms: u64) -> Result<(), Violation> {
        if let Run::Paused { at_ms } = self.run
            && now_ms.saturating_sub(at_ms) > PAUSE_RESOLVES_MS
        {
            return Self::fail(format!(
                "playback paused at {at_ms} ms was neither resumed nor stopped within \
                 {PAUSE_RESOLVES_MS} ms (still paused at {now_ms} ms)"
            ));
        }
        Ok(())
    }

    /// A copy with every time replaced by its age at `now_ms`, for hashing states.
    #[must_use]
    pub fn aged(&self, now_ms: u64) -> Self {
        let age = |at: u64| now_ms.saturating_sub(at);
        let run = match self.run {
            Run::Quiet => Run::Quiet,
            Run::Ducked { last, count, onset_ms } => {
                Run::Ducked { last, count, onset_ms: age(onset_ms) }
            }
            Run::Paused { at_ms } => Run::Paused { at_ms: age(at_ms) },
        };
        Self {
            floor: self.floor,
            run,
            duck_owed: self.duck_owed.map(age),
            pause_owed: self.pause_owed.map(age),
            silence_due: self.silence_due.map(age),
            speech: self.speech.map(age),
        }
    }

    fn window(&mut self, at_ms: u64, window: u8) {
        // A window covers the 32 ms before it, so speech began no later than that.
        let covered = at_ms.saturating_sub(WINDOW_MS);
        let onset = self.speech.take().map_or(covered, |speech| speech.min(covered));
        match self.run {
            Run::Quiet => {
                self.run = Run::Ducked { last: window, count: 1, onset_ms: onset };
                self.duck_owed.get_or_insert(at_ms);
            }
            Run::Ducked { last, count, onset_ms } => {
                let (count, onset_ms) = if window == last.wrapping_add(1) {
                    (count.saturating_add(1), onset_ms)
                } else if window == last {
                    (count, onset_ms)
                } else {
                    (1, onset)
                };
                self.run = Run::Ducked { last: window, count, onset_ms };
                if count >= PAUSE_BY_WINDOW {
                    self.pause_owed.get_or_insert(at_ms);
                }
            }
            Run::Paused { .. } => {}
        }
    }

    /// The run's onset, judged at the next callback when a pause or a stop ends it.
    const fn onset(&self) -> Option<u64> {
        match self.run {
            Run::Ducked { onset_ms, .. } => Some(onset_ms),
            Run::Quiet | Run::Paused { .. } => None,
        }
    }

    fn audio(&mut self, at_ms: u64, cmd: &AudioCmd) {
        let floor = |speak: &SpeakId| self.floor == Some(*speak);
        match cmd {
            AudioCmd::Duck { .. } => self.duck_owed = None,
            AudioCmd::Pause { speak } if floor(speak) => {
                self.silence_due = self.onset();
                self.pause_owed = None;
                self.run = Run::Paused { at_ms };
            }
            AudioCmd::Stop { speak } if floor(speak) => {
                if self.pause_owed.is_some() {
                    self.silence_due = self.onset();
                }
                self.pause_owed = None;
                self.duck_owed = None;
                self.run = Run::Quiet;
            }
            AudioCmd::Resume { speak } if floor(speak) => {
                self.silence_due = None;
                self.run = Run::Quiet;
            }
            AudioCmd::Unduck => {
                if matches!(self.run, Run::Ducked { .. }) {
                    self.run = Run::Quiet;
                }
            }
            AudioCmd::Pause { .. }
            | AudioCmd::Stop { .. }
            | AudioCmd::Resume { .. }
            | AudioCmd::SetCapture(_)
            | AudioCmd::PlayPhrase { .. }
            | AudioCmd::Earcon(_)
            | AudioCmd::Record { .. }
            | AudioCmd::MicElsewhere(_) => {}
        }
    }

    fn callback(&mut self, at_ms: u64, handed: &[Handed]) -> Result<(), Violation> {
        if let Some(window) = self.duck_owed {
            return Self::fail(format!(
                "the speech window at {window} ms was not ducked by the callback at {at_ms} ms"
            ));
        }
        if let Some(window) = self.pause_owed {
            return Self::fail(format!(
                "the window at {window} ms was the {PAUSE_BY_WINDOW}rd in a row and playback \
                 was not paused by the callback at {at_ms} ms"
            ));
        }
        let playing = self
            .floor
            .filter(|floor| handed.iter().any(|part| part.speak == *floor && part.samples > 0));
        if let (Some(floor), Run::Paused { at_ms: paused }) = (playing, self.run) {
            return Self::fail(format!(
                "{floor} was paused at {paused} ms and still played at the callback at {at_ms} ms"
            ));
        }
        if let Some(onset) = self.silence_due.take() {
            let took = at_ms.saturating_sub(onset);
            if took > ONSET_TO_SILENCE_MS {
                return Self::fail(format!(
                    "speech began over Eileen at {onset} ms and she fell silent at {at_ms} ms, \
                     {took} ms later"
                ));
            }
        }
        Ok(())
    }
}

/// Invariant 9's addressing rule. Follow voice inputs independently of the core's gate.
/// Only the final transcript can authorise routing in its step.
#[derive(Debug, Default)]
pub(crate) struct CallWatch {
    name: String,
    aliases: Vec<String>,
    elsewhere: bool,
    replay_may_include_call: bool,
    open: Option<TurnId>,
    private: Option<TurnId>,
    final_call: Option<(TurnId, bool)>,
}

impl CallWatch {
    pub(crate) fn new(config: &CoreConfig) -> Self {
        let mut watch = Self { name: normalise(&config.config.assistant.name), ..Self::default() };
        watch.calibrate(config.calibration.as_ref());
        watch
    }

    fn calibrate(&mut self, calibration: Option<&VoiceCalibration>) {
        self.aliases = calibration
            .into_iter()
            .flat_map(|cal| &cal.name_aliases)
            .map(|alias| normalise(alias.get()))
            .collect();
    }

    fn named(&self, text: &str) -> bool {
        let words = normalise(text);
        std::iter::once(&self.name).chain(&self.aliases).any(|name| {
            let mut said = words.split_whitespace();
            !name.is_empty()
                && name.split_whitespace().all(|part| {
                    said.next().is_some_and(|word| eileen_core::sounds_like(word, part))
                })
        })
    }

    /// The core restarted: the turns it heard and whether its replay could hold call audio
    /// went with it, and only whether another app uses the microphone stays.
    pub(crate) const fn core_restarted(&mut self) {
        self.replay_may_include_call = false;
        self.open = None;
        self.private = None;
        self.final_call = None;
    }

    pub(crate) fn input(&mut self, input: &Input) {
        self.final_call = None;
        if let Input::Activity(ActivityEvent::MicInUseElsewhere(taken)) = input {
            self.elsewhere = *taken;
            if *taken {
                self.private = self.open;
                self.replay_may_include_call = true;
            }
        }
        let Input::Voice(event) = input else { return };
        if let VoiceEvent::Calibration(cal) = event {
            self.calibrate(cal.as_ref());
        } else if let VoiceEvent::EndOfTurn { turn, text, .. } = event {
            if self.elsewhere || self.private == Some(*turn) {
                self.final_call = Some((*turn, self.named(text.get())));
            } else if self.open == Some(*turn) {
                self.replay_may_include_call = false;
            }
            if self.open == Some(*turn) {
                self.open = None;
            }
        } else if let VoiceEvent::SpeechStarted { turn, .. }
        | VoiceEvent::Partial { turn, .. }
        | VoiceEvent::SpeechEnded { turn } = event
        {
            self.open = Some(*turn);
            let replay = matches!(event, VoiceEvent::SpeechStarted { replayed: true, .. });
            if self.elsewhere || (replay && self.replay_may_include_call) {
                self.private = Some(*turn);
            }
        }
    }

    /// Typed and command-line turns have their own IDs and do not need a spoken name.
    pub(crate) fn call_turns_require_a_leading_name(
        &self,
        effects: &[Envelope<Effect>],
    ) -> Result<(), Violation> {
        let Some((turn, named)) = self.final_call else { return Ok(()) };
        for effect in effects {
            let same = effect.ctx.turn == Some(turn);
            let why = match (same, &effect.body) {
                (true, Effect::Emit(BusEvent::Heard { .. })) => "published its transcript",
                (true, Effect::Emit(BusEvent::TurnStarted { .. })) if !named => {
                    "started without a leading name"
                }
                (true, Effect::Emit(BusEvent::TurnRouted { route, .. }))
                    if !named && *route != TurnRoute::Ignored =>
                {
                    "was routed without a leading name"
                }
                (_, Effect::Brain(BrainCmd::Turn { turn: sent, .. }))
                    if !named && *sent == turn =>
                {
                    "reached the brain without a leading name"
                }
                _ => continue,
            };
            return Err(Violation::new(
                9,
                "call_turns_require_a_leading_name",
                format!("call turn {turn} {why}"),
            ));
        }
        Ok(())
    }
}

/// The mute as invariant 9 follows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Mute {
    /// The mute the core announced (`MuteChanged`).
    announced: bool,
    /// The mute the user last asked for (`SetMute`, `ToggleMute`, `MutePress`, the HUD's button).
    asked: bool,
    /// How many times the announced mute has changed: the core's own number for it, counted
    /// here from the announcements, never read from the core's HUD state.
    epoch: u64,
}

/// Invariant 9's mute and microphone parts, record by record.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MuteWatch {
    mute: Mute,
    /// Whether the microphone is captured; on until the core turns it off.
    capture: bool,
    /// Whether another app uses the microphone.
    elsewhere: bool,
    /// Since when capture is owed off for the mute the user asked for: from the ask, or from a
    /// core restart while that mute holds, until capture follows.
    capture_owed: Option<u64>,
    /// The last input was a `MutePress` or a click on the HUD's "Muted" that may not end the mute
    /// the core holds: until the next one, nothing may turn capture on.
    stale_press: bool,
}

impl Default for MuteWatch {
    fn default() -> Self {
        Self {
            mute: Mute::default(),
            capture: true,
            elsewhere: false,
            capture_owed: None,
            stale_press: false,
        }
    }
}

impl MuteWatch {
    const N: u8 = 9;
    const NAME: &'static str = "nothing_sounds_while_muted";

    fn fail(&self, at_ms: u64, what: &str) -> Result<(), Violation> {
        let why = if self.mute.announced || self.mute.asked {
            "muted"
        } else {
            "another app used the microphone"
        };
        Err(Violation::new(Self::N, Self::NAME, format!("{what} at {at_ms} ms while {why}")))
    }

    /// A copy without the mute's number, for hashing states of a search that makes no
    /// `MutePress` and no click: only those read the number, so two states that differ in it
    /// alone go on alike.
    #[must_use]
    pub(crate) fn unnumbered(&self) -> Self {
        Self { mute: Mute { epoch: 0, ..self.mute }, ..self.clone() }
    }

    /// It is `now_ms`: capture owed off for the user's mute more than [`CAPTURE_STOPS_MS`] ago,
    /// with the microphone still captured, is a violation.
    pub fn by(&self, now_ms: u64) -> Result<(), Violation> {
        if let Some(owed) = self.capture_owed
            && now_ms.saturating_sub(owed) > CAPTURE_STOPS_MS
        {
            return Err(Violation::new(
                Self::N,
                Self::NAME,
                format!(
                    "capture, owed off for the user's mute since {owed} ms, was still on at \
                     {now_ms} ms, over {CAPTURE_STOPS_MS} ms later"
                ),
            ));
        }
        Ok(())
    }

    /// The core restarted at `now_ms` from a snapshot that holds `muted` and the mute's number
    /// `epoch`, with a new playback device, which captures: the new core holds that mute as
    /// announced, while the mute the user last asked for and another app's use of the microphone
    /// stay. A mute the user asked for owes capture off again, from `now_ms` unless it was
    /// already owed.
    pub(crate) fn core_restarted(&mut self, now_ms: u64, muted: bool, epoch: u64) {
        (self.mute.announced, self.mute.epoch, self.stale_press) = (muted, epoch, false);
        self.capture = true;
        self.capture_owed = self.mute.asked.then(|| self.capture_owed.unwrap_or(now_ms));
    }

    /// Whether the core holds the mute numbered `epoch`, and no other has that number.
    const fn holds(&self, epoch: u64) -> bool {
        self.mute.announced && self.mute.epoch == epoch && epoch != u64::MAX
    }

    /// The user asked to mute (`true`) or to unmute.
    fn ask(&mut self, at_ms: u64, muted: bool) {
        self.mute.asked = muted;
        if !muted {
            self.capture_owed = None;
        } else if self.capture {
            self.capture_owed.get_or_insert(at_ms);
        }
    }

    /// Follows one record at `at_ms`.
    pub fn see(&mut self, at_ms: u64, event: &AudioEvent) -> Result<(), Violation> {
        self.by(at_ms)?;
        let silent = self.mute.announced || self.mute.asked || self.elsewhere;
        if let AudioEvent::Input(_) = event {
            self.stale_press = false;
        }
        match event {
            AudioEvent::Input(Input::User(UserInput::SetMute(muted))) => self.ask(at_ms, *muted),
            AudioEvent::Input(Input::User(UserInput::ToggleMute)) => {
                self.ask(at_ms, !self.mute.announced);
            }
            AudioEvent::Input(Input::User(UserInput::MutePress { seen, .. })) => {
                // It unmutes only the very mute it saw, by its number; every other press mutes.
                let unmutes = seen.is_some_and(|seen| seen.muted && self.holds(seen.epoch));
                self.stale_press = !unmutes;
                self.ask(at_ms, !unmutes);
            }
            AudioEvent::Input(Input::User(UserInput::Hud { input: HudInput::Mute, .. })) => {
                self.ask(at_ms, true);
            }
            AudioEvent::Input(Input::User(UserInput::Hud {
                input: HudInput::Unmute { epoch },
                physical,
            })) => {
                // A hand's click ends the very mute it names. After any other, what was asked
                // holds.
                self.stale_press = !(*physical && self.holds(*epoch));
                self.ask(at_ms, self.stale_press && self.mute.asked);
            }
            AudioEvent::Effect(Effect::Emit(BusEvent::MuteChanged { muted })) => {
                if self.mute.announced != *muted {
                    self.mute.epoch = self.mute.epoch.saturating_add(1);
                }
                self.mute.announced = *muted;
            }
            AudioEvent::Effect(Effect::Audio(AudioCmd::SetCapture(true))) if self.stale_press => {
                return Err(Violation::new(
                    Self::N,
                    Self::NAME,
                    format!("a press that did not see this mute turned capture on at {at_ms} ms"),
                ));
            }
            AudioEvent::Effect(Effect::Audio(AudioCmd::SetCapture(on))) => {
                self.capture = *on;
                if !*on {
                    self.capture_owed = None;
                }
            }
            AudioEvent::Input(Input::Activity(ActivityEvent::MicInUseElsewhere(elsewhere))) => {
                self.elsewhere = *elsewhere;
            }
            AudioEvent::Effect(Effect::Emit(BusEvent::Speaking { speak, .. })) if silent => {
                return self.fail(at_ms, &format!("{speak} began"));
            }
            AudioEvent::Effect(Effect::Speech(SpeechCmd::Speak { speak, .. })) if silent => {
                return self.fail(at_ms, &format!("{speak} was sent to synthesis"));
            }
            AudioEvent::Effect(Effect::Audio(AudioCmd::PlayPhrase { .. })) if silent => {
                return self.fail(at_ms, "a phrase played");
            }
            AudioEvent::Effect(Effect::Audio(AudioCmd::Earcon(earcon)))
                if self.mute.announced || self.elsewhere =>
            {
                return self.fail(at_ms, &format!("the {earcon:?} earcon played"));
            }
            AudioEvent::Callback(handed) => {
                if self.mute.announced && self.capture {
                    return self.fail(at_ms, "the microphone was still captured");
                }
                if silent && let Some(part) = handed.iter().find(|part| part.samples > 0) {
                    return self.fail(
                        at_ms,
                        &format!("{} samples of {} reached the device", part.samples, part.speak),
                    );
                }
            }
            AudioEvent::Input(_) | AudioEvent::Effect(_) => {}
        }
        Ok(())
    }
}

/// Invariant 10's floor, event by event: two utterances never overlap.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct OverlapWatch {
    floor: Option<SpeakId>,
}

impl OverlapWatch {
    /// Follows one bus event; when it starts an utterance while another holds the floor, the
    /// one that started and the other.
    pub(super) fn follow(&mut self, event: &BusEvent) -> Option<(SpeakId, SpeakId)> {
        if let BusEvent::Speaking { speak, .. } = event {
            let other = self.floor.filter(|other| other != speak);
            self.floor = Some(*speak);
            return other.map(|other| (*speak, other));
        }
        if let BusEvent::SpeakingStopped { speak, .. } = event
            && self.floor == Some(*speak)
        {
            self.floor = None;
        }
        None
    }

    /// Follows one record.
    pub fn see(&mut self, event: &AudioEvent) -> Result<(), Violation> {
        if let AudioEvent::Effect(Effect::Emit(bus)) = event
            && let Some((started, other)) = self.follow(bus)
        {
            return Err(Violation::new(
                10,
                "utterances_do_not_overlap",
                format!("{started} started while {other} was speaking"),
            ));
        }
        Ok(())
    }
}
