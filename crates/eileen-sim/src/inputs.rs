//! The input generator: every input of a run is drawn from an [`arbitrary::Unstructured`]
//! buffer, so the same code serves a seeded run (the seed fills the buffer through
//! [`CoreRng`]), the `sim` fuzz target (the fuzzer's bytes are the buffer) and later a
//! minimiser (a shorter buffer is a smaller run).
//!
//! The generator draws what the user and the PC do: the speech process's turn events (speech start,
//! partial, speech end, end of turn) over one turn at a time, some of them named, some room talk,
//! speech over Eileen with the barge-in windows the speech process judges in it, the user's mute,
//! unmute and toggle, typed and command-line text, the dictation key, clicks on what the HUD shows
//! ([`Generator::sees`]), playback faults (a device change, a stall), what the PC and the room do
//! (other audio starting and stopping, physical input, another app taking the microphone), and the
//! passing of time to the core's next timer. What answers the core (the speech process's clauses,
//! playback reports, the brain, workers, memory readings) comes from the world's parts, not from
//! here.
//!
//! Speech over Eileen is paced, not drawn: once the user starts speaking over her, a window
//! comes every [`WINDOW_MS`] until the speech's windows are spent, the user stops or she does
//! ([`Generator::until_window`], [`Generator::window`]), as section 2.8's speech process sends
//! them. Windows drawn at random times would put the onset of speech far before the third
//! window, which invariant 2 rightly fails.

use arbitrary::Unstructured;
use eileen_contracts::core_io::{ActivityEvent, Input, KeyEdge, PlaybackEvent, UserInput};
use eileen_contracts::hud::{HudInput, HudState, MicState};
use eileen_contracts::ids::{ApprovalId, Personal, SpeakId, TurnId};
use eileen_contracts::speech::{TurnEndReason, VoiceEvent};
use eileen_stdx::rng::CoreRng;

use crate::invariants::WINDOW_MS;
use crate::profile::InputMix;

/// Short utterances the generator speaks and types; they are synthetic, never anyone's words.
const PHRASES: &[&str] = &[
    "what time is it",
    "open the editor",
    "stop",
    "go on",
    "move that window left",
    "mute",
    "never mind",
    "play the next one",
    "Eileen, what time is it?",
    "Eileen, tell me about rivers",
    "Eileen, show me the rivers",
    "Eileen, create a file called hello dot txt",
    "mm-hm",
    "yeah",
    "want coffee?",
    "Eileen, stop",
    "cancel",
    "Eileen",
    "I lean toward the left one",
];

/// What the user says to her question whether paid credits may go on.
const ANSWERS: &[&str] = &["yes", "Eileen, yes", "yes, go ahead", "no", "no, thanks", "not now"];

/// The kinds of input the generator draws, for the step log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// A speech process turn event.
    Voice,
    /// A user input (mute, text, the dictation key, a click on the HUD).
    User,
    /// Playback accounting.
    Playback,
    /// Time passing to the core's next timer.
    Timer,
    /// What the PC and the room do.
    Activity,
}

/// The chance, in percent, that a voice input drawn while Eileen speaks and the user is silent
/// starts speech over her, for a generator built without a profile.
const BARGE_IN_PCT: u8 = 33;

/// The most windows the speech process judges speech over Eileen in: 8 windows, 256 ms.
const MAX_WINDOWS: u8 = 8;

/// Speech over Eileen, whose windows the speech process sends at its pace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Over {
    /// The utterance it is over.
    speak: SpeakId,
    /// When its next window is due, ms.
    next_ms: u64,
    /// Its windows still to come.
    left: u8,
    /// The speech probability its windows carry.
    prob_pct: u8,
}

/// What the generator keeps between inputs, so turns and utterances stay coherent: an end of
/// turn names the turn its speech start minted, speech over Eileen sends its windows at the
/// speech process's pace, other audio and the microphone's other user stop only after they
/// started, and a click is one that the HUD offered.
#[derive(Debug)]
pub struct Generator {
    turn: Option<TurnId>,
    spoke: bool,
    over: Option<Over>,
    barge_in_pct: u8,
    other_audio: bool,
    mic_elsewhere: bool,
    /// Her question that the HUD shows, which the user can answer.
    question: Option<ApprovalId>,
    /// What the HUD's process shows now, and what it showed at the click before.
    shown: Option<HudState>,
    seen: Option<HudState>,
}

impl Default for Generator {
    fn default() -> Self {
        Self::new(BARGE_IN_PCT, false)
    }
}

impl Generator {
    /// A generator that starts speech over Eileen for `barge_in_pct` percent of the voice
    /// inputs drawn while she speaks and the user is silent, and starts with other audio
    /// playing when `other_audio` is true.
    #[must_use]
    pub const fn new(barge_in_pct: u8, other_audio: bool) -> Self {
        Self {
            turn: None,
            spoke: false,
            over: None,
            barge_in_pct,
            other_audio,
            mic_elsewhere: false,
            question: None,
            shown: None,
            seen: None,
        }
    }

    /// What the user has before them at the next draw. Where a process shows the HUD that is what it
    /// has `shown`, nothing while it is down, and they click on that. In a run without one it is her
    /// `question`, which they can answer.
    pub fn sees(&mut self, question: Option<ApprovalId>, shown: Option<&HudState>) {
        self.question = question;
        self.shown = shown.cloned();
    }

    /// The turn the next voice event belongs to, if one is open.
    #[must_use]
    pub const fn open_turn(&self) -> Option<TurnId> {
        self.turn
    }

    /// The open turn is over: what the user says next is a turn of its own.
    pub const fn end_turn(&mut self) {
        self.turn = None;
        self.spoke = false;
        self.over = None;
    }

    /// How long until the next barge-in window is due, ms, while the user speaks over Eileen:
    /// time stops there, so the window comes on time.
    #[must_use]
    pub fn until_window(&self, now_ms: u64) -> Option<u64> {
        self.over.map(|over| over.next_ms.saturating_sub(now_ms))
    }

    /// The barge-in window due at `now_ms`, while the user speaks over Eileen and `sounding`,
    /// the utterances the playback device holds, still holds the one it is over; speech over an
    /// utterance the device no longer holds sends no more. A window is numbered by its place
    /// among the 32 ms windows of virtual time, modulo 256, so the windows of one run count on
    /// by one. A run whose first window falls in the slot after the last one's counts on from
    /// it, and the core and invariant 2 both take it as one run (section 2.8 counts from the
    /// utterance's start, which the core does not read).
    pub fn window(&mut self, now_ms: u64, sounding: &[SpeakId]) -> Option<Input> {
        let over = self.over?;
        if !sounding.contains(&over.speak) {
            self.over = None;
            return None;
        }
        if now_ms < over.next_ms {
            return None;
        }
        let window = (now_ms / WINDOW_MS).to_le_bytes()[0];
        self.over = over.left.checked_sub(1).filter(|left| *left > 0).map(|left| Over {
            next_ms: now_ms.saturating_add(WINDOW_MS),
            left,
            ..over
        });
        Some(Input::Voice(VoiceEvent::BargeInWindow {
            speak: over.speak,
            window,
            prob_pct: over.prob_pct,
        }))
    }

    /// Draws the next input, or `None` to let virtual time pass to the core's next timer.
    /// `now_ms` stamps any ID it mints; `rng` supplies IDs' random bits; `speaking` lists the
    /// utterances the playback device holds, which speech over Eileen may be over.
    pub fn next(
        &mut self,
        bytes: &mut Unstructured<'_>,
        mix: &InputMix,
        now_ms: u64,
        rng: &mut CoreRng,
        speaking: &[SpeakId],
    ) -> arbitrary::Result<(InputKind, Option<Input>)> {
        let kind = pick_kind(bytes, mix)?;
        let input = match kind {
            InputKind::Voice => Some(self.voice(bytes, now_ms, rng, speaking)?),
            InputKind::User => Some(self.user(bytes)?),
            InputKind::Playback => Some(playback(bytes)?),
            InputKind::Timer => None,
            InputKind::Activity => Some(self.activity(bytes)?),
        };
        Ok((kind, input))
    }

    fn voice(
        &mut self,
        bytes: &mut Unstructured<'_>,
        now_ms: u64,
        rng: &mut CoreRng,
        speaking: &[SpeakId],
    ) -> arbitrary::Result<Input> {
        if let Some(speak) = speaking.first().copied()
            && !self.spoke
            && self.over.is_none()
            && self.barge_in_pct > 0
            && bytes.ratio(self.barge_in_pct.min(100), 100)?
        {
            // The user starts speaking over Eileen, in the open turn or a new one, and the
            // speech process judges it window by window from here, the first one window on.
            let turn = self.turn.unwrap_or_else(|| TurnId::from_parts(now_ms, rng.ulid_random()));
            self.turn = Some(turn);
            self.spoke = true;
            self.over = Some(Over {
                speak,
                next_ms: now_ms.saturating_add(WINDOW_MS),
                left: bytes.int_in_range(1..=MAX_WINDOWS)?,
                prob_pct: bytes.int_in_range(50..=100)?,
            });
            return Ok(Input::Voice(VoiceEvent::SpeechStarted {
                turn,
                source: 0,
                replayed: false,
                frame: 0,
            }));
        }
        let Some(turn) = self.turn else {
            let turn = TurnId::from_parts(now_ms, rng.ulid_random());
            self.turn = Some(turn);
            self.spoke = true;
            return Ok(Input::Voice(VoiceEvent::SpeechStarted {
                turn,
                source: 0,
                replayed: false,
                frame: 0,
            }));
        };
        let event = match bytes.int_in_range(0_u8..=3)? {
            0 if !self.spoke => {
                self.spoke = true;
                VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }
            }
            0 | 1 => VoiceEvent::Partial { turn, text: phrase(bytes)?, stable: bytes.arbitrary()? },
            2 if self.spoke => {
                self.spoke = false;
                self.over = None;
                VoiceEvent::SpeechEnded { turn }
            }
            _ => {
                self.end_turn();
                let answers = self.question.is_some() && bytes.ratio(1, 2)?;
                let words = if answers { ANSWERS } else { PHRASES };
                VoiceEvent::EndOfTurn {
                    turn,
                    text: Personal::new((*bytes.choose(words)?).to_owned()),
                    smart_turn_pct: bytes.int_in_range(0..=100)?,
                    silence_ms: bytes.int_in_range(0..=2_000)?,
                    asr_confidence_pct: bytes.int_in_range(0..=100)?,
                    reason: *bytes.choose(&[
                        TurnEndReason::SmartTurn,
                        TurnEndReason::Silence,
                        TurnEndReason::MaxLength,
                        TurnEndReason::Muted,
                    ])?,
                    source: 0,
                    level_db: bytes.int_in_range(-60..=-10)?,
                    frame: 0,
                }
            }
        };
        Ok(Input::Voice(event))
    }

    /// What the user does with the keyboard and the mouse, now and then a click on what the HUD's
    /// process shows.
    fn user(&mut self, bytes: &mut Unstructured<'_>) -> arbitrary::Result<Input> {
        let Some(shown) = self.shown.take() else { return self.answer(bytes) };
        if !bytes.ratio(1_u8, 3)? {
            return user(bytes);
        }
        // Now and then the click was aimed at the picture of the one before.
        let seen = match self.seen.take() {
            Some(seen) if bytes.ratio(1_u8, 4)? => seen,
            Some(_) | None => shown,
        };
        let input = click(bytes, &seen)?;
        self.seen = Some(seen);
        Ok(input)
    }

    /// The same in a run without that process. While she asks something it can be the answer, or a
    /// click that a program made up, which is none.
    fn answer(&self, bytes: &mut Unstructured<'_>) -> arbitrary::Result<Input> {
        let Some(id) = self.question else { return user(bytes) };
        if !bytes.ratio(1, 3)? {
            return user(bytes);
        }
        let hud = |input, physical| UserInput::Hud { input, physical };
        Ok(Input::User(match bytes.int_in_range(0_u8..=5)? {
            0 => UserInput::Approve(id),
            1 => UserInput::Deny(id),
            2 | 3 => hud(HudInput::Approve(id), true),
            4 => hud(HudInput::Deny(id), true),
            _ => hud(HudInput::Approve(id), false),
        }))
    }

    /// Other audio starts or stops, the user's hands touch the keyboard or mouse, or another
    /// app takes or gives back the microphone.
    fn activity(&mut self, bytes: &mut Unstructured<'_>) -> arbitrary::Result<Input> {
        let event = match bytes.int_in_range(0_u8..=3)? {
            0 | 1 => {
                self.other_audio = !self.other_audio;
                ActivityEvent::OtherAudio { playing: self.other_audio }
            }
            2 => ActivityEvent::PhysicalInput,
            _ => {
                self.mic_elsewhere = !self.mic_elsewhere;
                ActivityEvent::MicInUseElsewhere(self.mic_elsewhere)
            }
        };
        Ok(Input::Activity(event))
    }
}

fn pick_kind(bytes: &mut Unstructured<'_>, mix: &InputMix) -> arbitrary::Result<InputKind> {
    let total = mix.total().max(1);
    let mut draw = bytes.int_in_range(0..=total - 1)?;
    for (kind, weight) in [
        (InputKind::Voice, mix.voice),
        (InputKind::User, mix.user),
        (InputKind::Playback, mix.playback),
        (InputKind::Timer, mix.timer),
        (InputKind::Activity, mix.activity),
    ] {
        if draw < weight {
            return Ok(kind);
        }
        draw -= weight;
    }
    Ok(InputKind::Timer)
}

fn phrase(bytes: &mut Unstructured<'_>) -> arbitrary::Result<Personal<String>> {
    Ok(Personal::new((*bytes.choose(PHRASES)?).to_owned()))
}

fn user(bytes: &mut Unstructured<'_>) -> arbitrary::Result<Input> {
    let input = match bytes.int_in_range(0_u8..=5)? {
        0 => UserInput::SetMute(true),
        1 => UserInput::SetMute(false),
        2 => UserInput::ToggleMute,
        3 => UserInput::Typed { text: phrase(bytes)? },
        4 => UserInput::Cli { text: phrase(bytes)? },
        _ => UserInput::DictationKey(if bytes.arbitrary()? { KeyEdge::Down } else { KeyEdge::Up }),
    };
    Ok(Input::User(input))
}

/// A click on one of the things that the HUD offers in `state`, by the user's hand or by a program.
fn click(bytes: &mut Unstructured<'_>, state: &HudState) -> arbitrary::Result<Input> {
    let mut offers = vec![if state.mic == MicState::Muted {
        HudInput::Unmute { epoch: state.mute.epoch }
    } else {
        HudInput::Mute
    }];
    if state.panel.is_some() {
        offers.push(HudInput::DismissPanel);
    }
    for asked in &state.approvals {
        offers.extend([HudInput::Approve(asked.id), HudInput::Deny(asked.id)]);
    }
    if let Some(heard) = &state.heard
        && heard.addressed == Some(false)
    {
        offers.push(HudInput::RunHeardLine { turn: heard.turn });
    }
    let input = bytes.choose(&offers)?.clone();
    Ok(Input::User(UserInput::Hud { input, physical: bytes.arbitrary()? }))
}

/// A playback fault. The device's own reports (played, paused, stopped, drained) come from the
/// world's device, which makes them true of the samples it handed. One that is lost plays nothing
/// until another comes, so few draws lose it: most of a run is heard.
fn playback(bytes: &mut Unstructured<'_>) -> arbitrary::Result<Input> {
    let lost = bytes.int_in_range(0_u8..=7)? == 7;
    let event = if lost { PlaybackEvent::Stalled } else { PlaybackEvent::DeviceChanged };
    Ok(Input::Playback(event))
}

#[cfg(test)]
mod tests {
    use arbitrary::Unstructured;
    use eileen_contracts::core_io::{ActivityEvent, Input};
    use eileen_contracts::ids::SpeakId;
    use eileen_contracts::speech::VoiceEvent;
    use eileen_stdx::rng::CoreRng;

    use super::{Generator, InputKind, MAX_WINDOWS, PHRASES};
    use crate::invariants::WINDOW_MS;
    use crate::profile::InputMix;

    const VOICE_ONLY: InputMix = InputMix { voice: 1, user: 0, playback: 0, timer: 0, activity: 0 };
    const ACTIVITY_ONLY: InputMix =
        InputMix { voice: 0, user: 0, playback: 0, timer: 0, activity: 1 };

    #[test]
    fn a_turn_starts_before_its_other_events_and_ends_once() {
        let mut rng = CoreRng::from_seed(7);
        let mut buffer = vec![0_u8; 4_096];
        rng.fill_bytes(&mut buffer);
        let mut bytes = Unstructured::new(&buffer);
        let mut generator = Generator::default();
        let mut open = None;
        for step in 0..500 {
            let (kind, draw) =
                generator.next(&mut bytes, &VOICE_ONLY, step, &mut rng, &[]).unwrap();
            assert_eq!(kind, InputKind::Voice, "the mix allows only voice");
            let Some(Input::Voice(event)) = draw else { panic!("a voice input") };
            match event {
                VoiceEvent::SpeechStarted { turn, .. } => {
                    assert!(open.is_none_or(|o| o == turn), "one turn at a time");
                    open = Some(turn);
                }
                VoiceEvent::Partial { turn, .. } | VoiceEvent::SpeechEnded { turn } => {
                    assert_eq!(Some(turn), open, "within the open turn");
                }
                VoiceEvent::EndOfTurn { turn, .. } => {
                    assert_eq!(Some(turn), open, "ends the open turn");
                    open = None;
                }
                other @ (VoiceEvent::Calibration(_)
                | VoiceEvent::BargeInWindow { .. }
                | VoiceEvent::ClauseReady { .. }
                | VoiceEvent::SpeakDone { .. }
                | VoiceEvent::Embedding { .. }
                | VoiceEvent::CheckResult { .. }
                | VoiceEvent::SpeakerMatch { .. }
                | VoiceEvent::Health { .. }
                | VoiceEvent::VoiceLost { .. }
                | VoiceEvent::Judge(_)
                | VoiceEvent::Judged { .. }
                | VoiceEvent::MicElsewhereAt { .. }) => {
                    panic!("the generator does not draw {other:?}")
                }
            }
        }
    }

    /// The simulated brain and the resolver treat some words in their own way, which the random runs
    /// check only when the user says them.
    #[test]
    fn the_user_says_the_words_that_the_parts_know() {
        for known in ["show me", "tell me about", "file", "want coffee?", "play the next one"] {
            assert!(PHRASES.iter().any(|phrase| phrase.contains(known)), "{known}");
        }
    }

    #[test]
    fn an_exhausted_buffer_still_yields_inputs() {
        let mut rng = CoreRng::from_seed(1);
        let mut bytes = Unstructured::new(&[]);
        let mut generator = Generator::default();
        let mix = InputMix { voice: 1, user: 1, playback: 1, timer: 1, activity: 1 };
        for step in 0..10 {
            assert!(generator.next(&mut bytes, &mix, step, &mut rng, &[]).is_ok(), "step {step}");
        }
    }

    #[test]
    fn other_audio_and_the_microphone_stop_only_after_they_started() {
        let mut rng = CoreRng::from_seed(3);
        let mut buffer = vec![0_u8; 4_096];
        rng.fill_bytes(&mut buffer);
        let mut bytes = Unstructured::new(&buffer);
        // A video plays from the start, as the media-playing profile has it.
        let mut generator = Generator::new(33, true);
        let (mut playing, mut taken) = (true, false);
        let mut seen = [false; 3];
        for step in 0..300 {
            let (kind, draw) =
                generator.next(&mut bytes, &ACTIVITY_ONLY, step, &mut rng, &[]).unwrap();
            assert_eq!(kind, InputKind::Activity, "the mix allows only activity");
            let Some(Input::Activity(event)) = &draw else { panic!("the generator drew {draw:?}") };
            match *event {
                ActivityEvent::OtherAudio { playing: now } => {
                    assert_ne!(now, playing, "each report changes the state");
                    playing = now;
                    seen[0] = true;
                }
                ActivityEvent::MicInUseElsewhere(now) => {
                    assert_ne!(now, taken, "each report changes the state");
                    taken = now;
                    seen[1] = true;
                }
                ActivityEvent::PhysicalInput => seen[2] = true,
                other @ (ActivityEvent::SessionLocked(_) | ActivityEvent::Presentation(_)) => {
                    panic!("the generator drew {other:?}")
                }
            }
        }
        assert_eq!(seen, [true; 3], "every kind of activity is drawn");
    }

    /// A generator drawn from `seed`'s bytes, with the first draw made while Eileen speaks
    /// `speak` at `now_ms`; and the draw.
    fn first_draw(seed: u64, pct: u8, speak: SpeakId, now_ms: u64) -> (Generator, Option<Input>) {
        let mut rng = CoreRng::from_seed(seed);
        let mut buffer = vec![0_u8; 256];
        rng.fill_bytes(&mut buffer);
        let mut bytes = Unstructured::new(&buffer);
        let mut generator = Generator::new(pct, false);
        let (_, draw) =
            generator.next(&mut bytes, &VOICE_ONLY, now_ms, &mut rng, &[speak]).unwrap();
        (generator, draw)
    }

    #[test]
    fn speech_over_eileen_sends_a_window_every_32_ms_until_its_windows_are_spent() {
        let speak = SpeakId::from_parts(1, 1);
        for seed in 0..20 {
            let (mut generator, draw) = first_draw(seed, 100, speak, 1_000);
            assert!(
                matches!(draw, Some(Input::Voice(VoiceEvent::SpeechStarted { .. }))),
                "speech starts over Eileen: {draw:?}"
            );
            assert_eq!(generator.until_window(1_000), Some(WINDOW_MS), "one window on");
            assert_eq!(generator.window(1_000 + WINDOW_MS - 1, &[speak]), None, "not yet");
            let mut windows = Vec::new();
            while let Some(wait) = generator.until_window(1_000 + 32 * windows.len() as u64) {
                assert_eq!(wait, WINDOW_MS, "seed {seed}: windows {windows:?} come 32 ms apart");
                let at = 1_000 + WINDOW_MS * (windows.len() as u64 + 1);
                let Some(Input::Voice(VoiceEvent::BargeInWindow { speak: over, window, .. })) =
                    generator.window(at, &[speak])
                else {
                    panic!("seed {seed}: a window is due at {at} ms");
                };
                assert_eq!(over, speak, "over the utterance Eileen speaks");
                windows.push(window);
            }
            assert!((1..=usize::from(MAX_WINDOWS)).contains(&windows.len()), "{windows:?}");
            assert!(
                windows.windows(2).all(|pair| pair[1] == pair[0].wrapping_add(1)),
                "seed {seed}: consecutive windows count on by one: {windows:?}"
            );
        }
    }

    #[test]
    fn speech_over_eileen_sends_no_window_once_she_or_the_user_stops() {
        let speak = SpeakId::from_parts(1, 1);
        let (mut generator, _) = first_draw(3, 100, speak, 1_000);
        assert_eq!(generator.window(1_000 + WINDOW_MS, &[]), None, "she stopped");
        assert_eq!(generator.until_window(1_000 + WINDOW_MS), None, "and sends no more");

        let mut rng = CoreRng::from_seed(4);
        let mut buffer = vec![0_u8; 4_096];
        rng.fill_bytes(&mut buffer);
        let mut bytes = Unstructured::new(&buffer);
        let (mut generator, _) = first_draw(4, 100, speak, 1_000);
        loop {
            assert!(generator.until_window(1_000).is_some(), "windows while the user speaks");
            let (_, draw) =
                generator.next(&mut bytes, &VOICE_ONLY, 1_000, &mut rng, &[speak]).unwrap();
            if matches!(
                draw,
                Some(Input::Voice(VoiceEvent::SpeechEnded { .. } | VoiceEvent::EndOfTurn { .. }))
            ) {
                break;
            }
        }
        assert_eq!(generator.until_window(1_000), None, "the user stopped speaking");
    }

    #[test]
    fn the_barge_in_chance_follows_the_profile() {
        let speak = SpeakId::from_parts(1, 1);
        let over = |pct| {
            (0..400)
                .filter(|seed| first_draw(*seed, pct, speak, 1_000).0.until_window(1_000).is_some())
                .count()
        };
        assert_eq!(over(0), 0, "never at 0 percent");
        assert_eq!(over(100), 400, "always at 100 percent");
        let (low, high) = (over(20), over(70));
        assert!(low < high, "70 percent starts more speech over Eileen than 20: {low} and {high}");
    }
}
