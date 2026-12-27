//! The minimal core through `Core::step`, with a scripted resolver: the gate, the fast path,
//! one brain turn and mute. Barge-in is in `barge_in`, one job in `jobs`, many jobs in
//! `steering`, `fan_out`, `router`, `apps` and `refusals`, who a cancel is recorded as in
//! `cancels`, turns that may not be for Eileen in `ignored`, turns the brain ends with nothing said
//! in `no_answer`, a model that gives none in `service`, or none to a job in `job_service`, a
//! speaker that is gone in `no_speaker`, answers that cost extra in `credits`, the speech process in
//! `life`, a mute press that names what it saw in `mute`, and speech without the name in `unnamed`.

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::connectors::{ConnectorManifest, Platform, RunsIn, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{
    AudioCmd, Earcon, Effect, Input, PlaybackEvent, TimerId, UserInput,
};
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainSlot};
use eileen_contracts::hud::{HudState, MicState};
use eileen_contracts::ids::{
    ConnectorId, Envelope, MonoTime, Personal, SpeakId, TraceCtx, TurnId, Untrusted, WallTime,
};
use eileen_contracts::jobs::{Cost, TurnAuthority, TurnSource};
use eileen_contracts::record::CoreSnapshotV1;
use eileen_contracts::speech::{SpeechCmd, TurnEndReason, VoiceEvent};
use eileen_stdx::rng::CoreRng;

use self::scripted::ports;
use crate::{Core, CoreConfig, fresh_snapshot};

/// 2026-01-01T15:05:00Z, in microseconds: every step's wall clock starts here.
const AFTERNOON_US: i64 = 1_767_225_600_000_000 + 905 * 60_000_000;

/// A core with a virtual clock, whose speech process is up: the HUD states it sends are kept
/// apart from the other effects, in `hud`.
struct Harness {
    core: Core,
    rng: CoreRng,
    seq: u64,
    now_ms: u64,
    /// How long the computer slept, which the wall clock alone has counted.
    asleep_ms: u64,
    turns: u64,
    hud: Option<HudState>,
    /// How many HUD states the core has sent.
    hud_sent: usize,
}

impl Harness {
    fn new() -> Self {
        Self::with(CoreConfig::default(), Vec::new())
    }

    fn with(config: CoreConfig, follow_ups: Vec<&'static str>) -> Self {
        let mut h = Self::booting(config, follow_ups);
        h.step(Input::User(UserInput::SetMute(false)));
        h.step(speech(ready()));
        h
    }

    /// A core restarted from `snapshot`, as a new process with its clock and random numbers
    /// starting again, whose speech process is up; with the effects of its first step.
    fn resumed(snapshot: CoreSnapshotV1) -> (Self, Vec<Effect>) {
        let mut h = Self::booting(CoreConfig::default(), Vec::new());
        h.core = Core::new(CoreConfig::default(), ports(Vec::new()), Some(snapshot));
        let first = h.step(Input::User(UserInput::SetMute(false)));
        h.step(speech(ready()));
        (h, first)
    }

    /// A core that has taken no step yet.
    fn booting(config: CoreConfig, follow_ups: Vec<&'static str>) -> Self {
        Self {
            core: Core::new(config, ports(follow_ups), None),
            rng: CoreRng::from_seed(3),
            seq: 0,
            now_ms: 1_000,
            asleep_ms: 0,
            turns: 0,
            hud: None,
            hud_sent: 0,
        }
    }

    /// The time by both clocks.
    fn now(&self) -> (MonoTime, WallTime) {
        let wall_ms = i64::try_from(self.now_ms + self.asleep_ms).unwrap();
        (MonoTime(self.now_ms * 1_000_000), WallTime(AFTERNOON_US + wall_ms * 1_000))
    }

    /// One step; the HUD state it sends, if any, goes to `hud`.
    fn step(&mut self, body: Input) -> Vec<Effect> {
        self.seq += 1;
        let (mono, at) = self.now();
        let input = Envelope { seq: self.seq, at, mono, ctx: TraceCtx::default(), body };
        let mut effects = Vec::new();
        self.core.step(mono, &mut self.rng, input, &mut effects);
        let mut rest = Vec::new();
        for effect in effects {
            if let Effect::Hud(state) = effect.body {
                self.hud = Some(*state);
                self.hud_sent += 1;
            } else {
                rest.push(effect.body);
            }
        }
        rest
    }

    /// Plays what a step began to speak to its end; returns its clauses.
    fn hear(&mut self, effects: &[Effect]) -> Vec<String> {
        let mut heard = Vec::new();
        for (speak, clauses) in spoken(effects) {
            for clause in 0..u16::try_from(clauses.len()).unwrap() {
                let ready = VoiceEvent::ClauseReady { speak, clause, chars: 10, samples: 100 };
                self.step(Input::Voice(ready));
            }
            self.step(Input::Playback(PlaybackEvent::Drained { speak }));
            heard.extend(clauses);
        }
        heard
    }

    /// What the HUD shows instead of Eileen saying it.
    fn hud_line(&self) -> Option<&str> {
        self.hud.as_ref().and_then(|state| state.speaking.as_deref())
    }

    /// The turn and words the HUD shows greyed.
    fn greyed(&self) -> Option<(TurnId, &str)> {
        let line = self.hud.as_ref()?.heard.as_ref()?;
        (line.addressed == Some(false)).then(|| (line.turn, line.text.get().as_str()))
    }

    /// The microphone as the HUD shows it.
    fn mic(&self) -> Option<&MicState> {
        self.hud.as_ref().map(|state| &state.mic)
    }

    fn wait(&mut self, ms: u64) {
        self.now_ms += ms;
    }

    /// A turn of `text` from `source`, for the sources no input makes yet (a scenario, a job
    /// event, the owner's Claude session): taken as `Core::step` takes typed text, without the
    /// HUD's refresh.
    fn turn_from(&mut self, source: &TurnSource, text: &str) -> Vec<Effect> {
        let (now, at) = self.now();
        let mut effects = Vec::new();
        let core = &mut self.core;
        let (seq, minted_ms) = (core.seq, core.minted_ms);
        let rng = &mut self.rng;
        let mut cx = crate::Cx { now, at, rng, effects: &mut effects, seq, minted_ms };
        core.typed(&mut cx, text, source);
        (core.seq, core.minted_ms) = (cx.seq, cx.minted_ms);
        effects.into_iter().map(|e| e.body).filter(|e| !matches!(e, Effect::Hud(_))).collect()
    }

    /// The user says `text` as a whole turn; returns the effects of its end of turn.
    fn say(&mut self, text: &str) -> Vec<Effect> {
        self.turns += 1;
        let turn = TurnId::from_parts(self.turns, u128::from(self.turns) + 77);
        self.step(Input::Voice(VoiceEvent::SpeechStarted {
            turn,
            source: 0,
            replayed: false,
            frame: 0,
        }));
        self.wait(400);
        self.step(Input::Voice(end_of_turn(turn, text)))
    }
}

/// From the speech process's sidecar client.
const fn speech(event: SidecarEvent) -> Input {
    Input::Sidecar(SidecarId::Speech, event)
}

/// The speech process's `Ready`, which serves no tools.
fn ready() -> SidecarEvent {
    SidecarEvent::Ready {
        manifest: Box::new(ConnectorManifest {
            id: ConnectorId::new("pc.speech").unwrap(),
            version: "0.1.0".to_owned(),
            runs: RunsIn::Sidecar { binary: "eileen-speech".to_owned() },
            platforms: vec![Platform::Windows],
            tools: Vec::new(),
            events: Vec::new(),
            checks: Vec::new(),
            senses_room: false,
            requires_opt_in: false,
        }),
    }
}

fn end_of_turn(turn: TurnId, text: &str) -> VoiceEvent {
    VoiceEvent::EndOfTurn {
        turn,
        text: Personal::new(text.to_owned()),
        smart_turn_pct: 90,
        silence_ms: 300,
        asr_confidence_pct: 95,
        reason: TurnEndReason::SmartTurn,
        source: 0,
        level_db: -30,
        frame: 0,
    }
}

fn events(effects: &[Effect]) -> Vec<&BusEvent> {
    effects
        .iter()
        .filter_map(|e| if let Effect::Emit(event) = e { Some(event) } else { None })
        .collect()
}

fn spoken(effects: &[Effect]) -> Vec<(SpeakId, Vec<String>)> {
    effects
        .iter()
        .filter_map(|e| {
            if let Effect::Speech(SpeechCmd::Speak { speak, clauses, .. }) = e {
                Some((*speak, clauses.clone()))
            } else {
                None
            }
        })
        .collect()
}

fn brain_turn(effects: &[Effect]) -> Option<(TurnId, String)> {
    effects.iter().find_map(|e| {
        if let Effect::Brain(BrainCmd::Turn { turn, message, slot: BrainSlot::Primary, .. }) = e {
            Some((*turn, message.clone()))
        } else {
            None
        }
    })
}

fn timer_set(effects: &[Effect]) -> Option<(TimerId, MonoTime)> {
    effects
        .iter()
        .rev()
        .find_map(|e| if let Effect::SetTimer { id, at } = e { Some((*id, *at)) } else { None })
}

fn delta(turn: TurnId, text: &str) -> Input {
    Input::Brain(BrainEvent::TextDelta { instance: 1, turn, text: Untrusted::new(text.to_owned()) })
}

fn done(turn: TurnId) -> Input {
    Input::Brain(BrainEvent::TurnDone {
        instance: 1,
        turn,
        cost: Cost::default(),
        context_tokens: 0,
        is_error: false,
    })
}

/// `eileen say <text>`.
fn cli(text: &str) -> Input {
    Input::User(UserInput::Cli { text: Personal::new(text.to_owned()) })
}

/// Text typed in Eileen's own UI.
fn typed(text: &str) -> Input {
    Input::User(UserInput::Typed { text: Personal::new(text.to_owned()) })
}

/// Starts a brain turn for `text` and returns it.
fn ask_brain(h: &mut Harness, text: &str) -> TurnId {
    let effects = h.say(text);
    brain_turn(&effects).expect("routed to the brain").0
}

#[test]
fn a_new_core_reports_a_fresh_snapshot_with_its_counters() {
    let core = Core::new(CoreConfig::default(), ports(Vec::new()), None);
    let snapshot = core.snapshot();
    assert_eq!(snapshot.v, 1, "version 1");
    assert!(!snapshot.muted, "not muted");
    assert_eq!(snapshot.counters.get("effect_seq"), Some(&0), "no effect yet");
    assert_eq!(fresh_snapshot().jobs.len(), 0, "a fresh snapshot holds no jobs");
}

#[test]
fn a_core_resumes_muted_with_its_counters() {
    let saved = CoreSnapshotV1 {
        muted: true,
        counters: [("effect_seq".to_owned(), 40), ("timer_ids".to_owned(), 7)]
            .into_iter()
            .collect(),
        ..fresh_snapshot()
    };
    let mut h = Harness::new();
    h.core = Core::new(CoreConfig::default(), ports(Vec::new()), Some(saved));
    assert!(h.core.turns().muted(), "resumed muted");
    let effects = h.step(Input::User(UserInput::SetMute(false)));
    assert!(
        effects.contains(&Effect::Audio(AudioCmd::SetCapture(true))),
        "unmuting starts capture"
    );
    // The first step also turns capture off, for the mute the snapshot held, and starts speech:
    // `Start`, its load deadline and the HUD's state.
    assert_eq!(h.core.snapshot().counters.get("effect_seq"), Some(&47), "seq continues from 40");
}

#[test]
fn what_time_is_answered_by_the_core_with_no_brain_turn() {
    let mut h = Harness::new();
    let effects = h.say("Eileen, what time is it?");
    let routes: Vec<&BusEvent> = events(&effects);
    assert!(
        matches!(
            routes.first(),
            Some(BusEvent::TurnStarted { authority: TurnAuthority::Addressed, .. })
        ),
        "{routes:?}"
    );
    assert!(
        matches!(routes.get(1), Some(BusEvent::TurnRouted { route: TurnRoute::FastPath, .. })),
        "routed before it is heard: {routes:?}"
    );
    assert!(
        matches!(routes.get(2), Some(BusEvent::Heard { text }) if text.get() == "Eileen, what time is it?"),
        "{routes:?}"
    );
    assert_eq!(
        spoken(&effects).first().map(|s| s.1.clone()),
        Some(vec!["It's 3:05 pm.".to_owned()]),
        "spoken"
    );
    assert_eq!(brain_turn(&effects), None, "no brain turn");
}

#[test]
fn room_talk_outside_the_window_is_greyed_and_never_a_bus_event() {
    let mut h = Harness::new();
    let effects = h.say("want coffee?");
    let turn = TurnId::from_parts(h.turns, u128::from(h.turns) + 77);
    let Some((timer, at)) = timer_set(&effects) else { panic!("greyed for a while: {effects:?}") };
    assert_eq!(effects.len(), 1, "and nothing else: {effects:?}");
    assert_eq!(at.0, (h.now_ms + 30_000) * 1_000_000, "for 30 s");
    assert_eq!(h.greyed(), Some((turn, "want coffee?")), "whole, on the HUD only");
    h.wait(30_000);
    assert_eq!(h.step(Input::Timer(timer)), Vec::<Effect>::new());
    assert_eq!(h.greyed(), None, "gone again");
}

#[test]
fn hey_and_the_name_address_a_request() {
    let mut h = Harness::new();
    let (_, message) = brain_turn(&h.say("Hey Eileen, tell me about rivers")).expect("addressed");
    assert!(message.contains("[heard] Hey Eileen, tell me about rivers"), "{message}");
}

#[test]
fn a_built_in_command_is_addressed_without_the_name() {
    let mut h = Harness::new();
    let effects = h.say("what time is it");
    assert!(!spoken(&effects).is_empty(), "rule 4 addresses a full built-in command");
}

#[test]
fn a_follow_up_inside_the_window_is_addressed_and_room_talk_is_not() {
    let mut h = Harness::with(CoreConfig::default(), vec!["and how long will it take"]);
    let effects = h.say("Eileen, what time is it?");
    let (speak, _) = spoken(&effects)[0].clone();
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 13, samples: 1_000 }));
    let effects = h.step(Input::Playback(PlaybackEvent::Drained { speak }));
    assert!(
        events(&effects)
            .iter()
            .any(|e| matches!(e, BusEvent::ConversationWindow { open: true, .. })),
        "the window opens when Eileen stops: {effects:?}"
    );
    h.wait(1_000);
    assert!(events(&h.say("want coffee?")).is_empty(), "inside the window, room talk stays greyed");
    assert_eq!(h.greyed().map(|(_, words)| words), Some("want coffee?"));
    let effects = h.say("and how long will it take?");
    assert!(brain_turn(&effects).is_some(), "a follow-up that resolves passes to the brain");
}

#[test]
fn the_window_closes_on_its_timer() {
    let mut h = Harness::new();
    let effects = h.say("Eileen, what time is it?");
    let (speak, _) = spoken(&effects)[0].clone();
    h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 13, samples: 1_000 }));
    let effects = h.step(Input::Playback(PlaybackEvent::Drained { speak }));
    let (timer, at) = timer_set(&effects).expect("the window timer");
    h.now_ms = at.0 / 1_000_000;
    let effects = h.step(Input::Timer(timer));
    assert!(
        events(&effects)
            .iter()
            .any(|e| matches!(e, BusEvent::ConversationWindow { open: false, .. })),
        "closed: {effects:?}"
    );
    assert!(events(&h.say("and the other one")).is_empty(), "outside the window again");
    assert_eq!(h.greyed().map(|(_, words)| words), Some("and the other one"));
}

#[test]
fn a_brain_turn_starts_with_the_earcon_and_is_spoken_clause_by_clause() {
    let mut h = Harness::new();
    let effects = h.say("Eileen, tell me about rivers");
    let earcon = effects.iter().position(|e| *e == Effect::Audio(AudioCmd::Earcon(Earcon::Routed)));
    let turn_at = effects.iter().position(|e| matches!(e, Effect::Brain(BrainCmd::Turn { .. })));
    assert!(earcon.is_some() && earcon < turn_at, "the earcon comes first, in the same step");
    let (turn, message) = brain_turn(&effects).unwrap();
    assert!(message.contains("[heard] Eileen, tell me about rivers"), "{message}");
    assert!(message.starts_with("[assistant] name Eileen;"), "{message}");
    let effects = h.step(delta(turn, "Rivers carry water to the sea. They also"));
    let first = spoken(&effects);
    assert_eq!(first.len(), 1, "one clause so far: {effects:?}");
    assert_eq!(first[0].1, ["Rivers carry water to the sea."], "the first clause");
    let speak = first[0].0;
    h.step(delta(turn, " shape valleys."));
    let effects = h.step(done(turn));
    assert_eq!(
        spoken(&effects),
        [(speak, vec!["They also shape valleys.".to_owned()])],
        "same utterance"
    );
    for clause in 0..2 {
        h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause, chars: 20, samples: 1_000 }));
    }
    let effects = h.step(Input::Playback(PlaybackEvent::Drained { speak }));
    assert!(
        events(&effects).iter().any(|e| matches!(
            e,
            BusEvent::SpeakingStopped { interrupted: false, heard_chars: 55, .. }
        )),
        "the whole answer was heard: {effects:?}"
    );
}

/// The speech process makes no sound for a clause it has nothing to say for, or no room for.
#[test]
fn a_reply_whose_last_clause_has_no_sound_still_ends() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let speak =
        spoken(&h.step(delta(turn, "Rivers carry water to the sea. And so on."))).remove(0).0;
    let ready = |clause, samples| {
        Input::Voice(VoiceEvent::ClauseReady { speak, clause, chars: 20, samples })
    };
    h.step(ready(0, 1_000));
    h.step(done(turn));
    h.step(Input::Playback(PlaybackEvent::Drained { speak }));
    assert_eq!(h.core.turns().speaking(), Some(speak), "the second clause is not ready yet");
    let effects = h.step(ready(1, 0));
    assert_eq!(h.core.turns().speaking(), None, "nothing is left to play: {effects:?}");
}

#[test]
fn text_from_another_instance_or_turn_is_dropped() {
    let mut h = Harness::new();
    h.step(Input::Brain(BrainEvent::Ready {
        which: BrainSlot::Primary,
        instance: 2,
        route: eileen_contracts::jobs::Route::CLAUDE,
        model: "fast-model".to_owned(),
    }));
    let turn = ask_brain(&mut h, "Eileen, tell me something");
    assert!(
        spoken(&h.step(delta(turn, "Late text from the old process. "))).is_empty(),
        "instance 1"
    );
    let other = TurnId::from_parts(99, 99);
    let late = Input::Brain(BrainEvent::TextDelta {
        instance: 2,
        turn: other,
        text: Untrusted::new("Another turn. ".to_owned()),
    });
    assert!(spoken(&h.step(late)).is_empty(), "another turn");
    let ours = Input::Brain(BrainEvent::TextDelta {
        instance: 2,
        turn,
        text: Untrusted::new("Here it is. ".to_owned()),
    });
    assert_eq!(spoken(&h.step(ours)).len(), 1, "the instance it was sent to");
}

#[test]
fn mute_stops_capture_and_nothing_is_spoken_while_muted() {
    let mut h = Harness::new();
    let effects = h.step(Input::User(UserInput::SetMute(true)));
    assert_eq!(
        effects,
        [
            Effect::Audio(AudioCmd::Earcon(Earcon::Muted)),
            Effect::Audio(AudioCmd::SetCapture(false)),
            Effect::Emit(BusEvent::MuteChanged { muted: true }),
        ],
        "the earcon at the change, then capture stops"
    );
    assert!(h.say("Eileen, what time is it?").is_empty(), "no speech is heard while muted");
    let effects =
        h.step(Input::User(UserInput::Typed { text: Personal::new("what time is it".to_owned()) }));
    assert!(spoken(&effects).is_empty(), "a typed command is answered, but not aloud: {effects:?}");
    let effects = h.step(Input::User(UserInput::ToggleMute));
    assert!(
        effects.contains(&Effect::Emit(BusEvent::MuteChanged { muted: false })),
        "toggled back"
    );
}

#[test]
fn a_core_restarted_muted_turns_capture_off_on_its_first_step() {
    let mut h = Harness::new();
    h.step(Input::User(UserInput::SetMute(true)));
    let snapshot = h.core.snapshot();
    assert!(snapshot.muted, "the snapshot holds the mute");
    // A new process, whose audio component is told on the core's first step to keep capture off.
    let mut h = Harness::booting(CoreConfig::default(), Vec::new());
    h.core = Core::new(CoreConfig::default(), ports(Vec::new()), Some(snapshot));
    let first = h.step(Input::Playback(PlaybackEvent::DeviceChanged));
    assert!(first.contains(&Effect::Audio(AudioCmd::SetCapture(false))), "{first:?}");
    assert!(
        !first.iter().any(|effect| matches!(
            effect,
            Effect::Emit(BusEvent::MuteChanged { .. }) | Effect::Audio(AudioCmd::Earcon(_))
        )),
        "the mute did not change, so nothing announces it: {first:?}"
    );
    let later = h.step(Input::Playback(PlaybackEvent::DeviceChanged));
    assert!(!later.contains(&Effect::Audio(AudioCmd::SetCapture(false))), "once: {later:?}");
    assert!(h.core.turns().muted(), "still muted");

    let (_, first) = Harness::resumed(Harness::new().core.snapshot());
    assert!(
        !first.contains(&Effect::Audio(AudioCmd::SetCapture(false))),
        "a core restarted unmuted leaves capture on: {first:?}"
    );
}

#[test]
fn saying_mute_mutes() {
    let mut h = Harness::new();
    let effects = h.say("Eileen, mute");
    assert!(effects.contains(&Effect::Audio(AudioCmd::SetCapture(false))), "{effects:?}");
    assert!(h.core.snapshot().muted, "the snapshot says so");
}

#[test]
fn other_resolutions_go_to_the_brain() {
    let mut h = Harness::new();
    let effects = h.say("Eileen, how's it going");
    assert!(brain_turn(&effects).is_some(), "a core command the minimal core does not answer");
    assert!(
        events(&effects)
            .iter()
            .any(|e| matches!(e, BusEvent::TurnRouted { route: TurnRoute::Brain, .. })),
        "routed to the brain"
    );
}

#[test]
fn eileen_say_cannot_unmute() {
    let mut h = Harness::new();
    h.step(Input::User(UserInput::SetMute(true)));
    let effects = h.step(cli("unmute"));
    assert!(
        !effects.contains(&Effect::Audio(AudioCmd::SetCapture(true))),
        "capture stays off: {effects:?}"
    );
    assert!(
        !effects.iter().any(|e| matches!(e, Effect::Emit(BusEvent::MuteChanged { .. }))),
        "no mute change: {effects:?}"
    );
    assert!(
        events(&effects).iter().any(|e| matches!(
            e,
            BusEvent::TurnRouted { route: TurnRoute::FastPath, reason } if reason == "unmute_by_hand"
        )),
        "the bus says why: {effects:?}"
    );
    assert!(h.core.turns().muted(), "still muted");
    assert!(spoken(&effects).is_empty(), "nothing is spoken while muted");
    let effects =
        h.step(Input::User(UserInput::Typed { text: Personal::new("unmute".to_owned()) }));
    assert!(
        effects.contains(&Effect::Audio(AudioCmd::SetCapture(true))),
        "text typed in Eileen's own UI is the user's: {effects:?}"
    );
    let effects = h.step(cli("mute"));
    assert!(
        effects.contains(&Effect::Audio(AudioCmd::SetCapture(false))),
        "eileen say may still mute: {effects:?}"
    );
}

#[test]
fn a_repeated_end_of_turn_is_routed_once() {
    let mut h = Harness::new();
    let turn = TurnId::from_parts(40, 40);
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    h.wait(400);
    let first = h.step(Input::Voice(end_of_turn(turn, "what time is it")));
    let again = h.step(Input::Voice(end_of_turn(turn, "what time is it")));
    let started = |effects: &[Effect]| {
        events(effects).iter().filter(|e| matches!(e, BusEvent::TurnStarted { .. })).count()
    };
    assert_eq!((started(&first), spoken(&first).len()), (1, 1), "the first: {first:?}");
    assert_eq!((started(&again), spoken(&again).len()), (0, 0), "the repeat: {again:?}");
    let asked = ask_brain(&mut h, "Eileen, tell me about rivers");
    h.step(done(asked));
    let again = h.step(Input::Voice(end_of_turn(asked, "Eileen, tell me about rivers")));
    assert_eq!(brain_turn(&again), None, "a finished brain turn is not sent again: {again:?}");
}

#[test]
fn an_ambient_turn_never_rides_on_an_addressed_one() {
    let mut h = Harness::new();
    let ambient = brain_turn(&h.step(cli("dispatch a job to clean my files"))).expect("sent");
    assert!(ambient.1.contains("clean my files"), "{}", ambient.1);
    let effects = h.say("Eileen, tell me about rivers");
    let (_, message) = brain_turn(&effects).expect("a new brain turn");
    assert!(message.contains("clean my files") && message.contains("rivers"), "both: {message}");
    assert!(
        effects.iter().any(|e| matches!(
            e,
            Effect::Brain(BrainCmd::Turn { authority: TurnAuthority::Ambient, .. })
        )),
        "the merged turn has the weaker authority: {effects:?}"
    );
    let effects = h.say("Eileen, tell me about lakes");
    assert!(
        effects.iter().any(|e| matches!(
            e,
            Effect::Brain(BrainCmd::Turn { authority: TurnAuthority::Ambient, .. })
        )),
        "and keeps it when merged again: {effects:?}"
    );
}

#[test]
fn an_unanswered_turn_is_merged_into_the_next_of_the_same_authority() {
    let mut h = Harness::new();
    h.say("Eileen, tell me about rivers");
    let (_, message) = brain_turn(&h.say("Eileen, and lakes")).expect("a new brain turn");
    assert!(
        message.contains("[heard] Eileen, tell me about rivers Eileen, and lakes"),
        "{message}"
    );
}

#[test]
fn safety_commands_not_built_yet_are_answered_and_never_reach_the_brain() {
    for text in ["Eileen, forget that", "Eileen, off the record"] {
        let mut h = Harness::new();
        let effects = h.say(text);
        assert_eq!(brain_turn(&effects), None, "{text}: no brain turn");
        assert_eq!(
            spoken(&effects).first().map(|s| s.1.clone()),
            Some(vec!["I can't do that yet.".to_owned()]),
            "{text}: said so"
        );
        assert!(
            events(&effects).iter().any(|e| matches!(
                e,
                BusEvent::TurnRouted { route: TurnRoute::FastPath, reason } if reason == "not_built"
            )),
            "{text}: {effects:?}"
        );
    }
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let effects = h.say("Eileen, forget that");
    assert!(
        effects.contains(&Effect::Brain(BrainCmd::Interrupt { slot: BrainSlot::Primary })),
        "the brain turn in flight is interrupted: {effects:?}"
    );
    assert!(spoken(&h.step(delta(turn, "Rivers carry water. "))).is_empty(), "its text is dropped");
}

mod apps;
mod barge_in;
mod beside;
mod brain_life;
mod by_frame;
mod calls;
mod cancels;
mod credits;
mod fan_out;
mod folders;
mod hud_life;
mod ignored;
mod job_credits;
mod job_service;
mod jobs;
mod life;
mod mute;
mod no_answer;
mod no_speaker;
mod pauses;
mod refusals;
mod router;
mod screen;
mod scripted;
mod service;
mod starts_over;
mod steering;
mod talk_over;
mod unnamed;

#[test]
fn every_change_of_the_mute_is_numbered_and_kept_in_the_snapshot() {
    let mut h = Harness::new();
    let start = h.core.mute_epoch;
    h.step(Input::User(UserInput::SetMute(true)));
    h.step(Input::User(UserInput::SetMute(true)));
    assert_eq!(h.core.mute_epoch, start.next(), "a mute that changes nothing keeps its number");
    h.step(Input::User(UserInput::ToggleMute));
    assert!(!h.core.turns().muted(), "a toggle still undoes the mute the core holds");
    let two = start.next().next();
    assert_eq!(h.core.mute_epoch, two, "the unmute is a change too");
    let snapshot = h.core.snapshot();
    assert_eq!(snapshot.counters.get("mute_epoch"), Some(&two.0), "kept in the snapshot");
    let (h, _) = Harness::resumed(snapshot);
    assert_eq!(h.core.mute_epoch, two, "a core resumed from it goes on from that number");
}
