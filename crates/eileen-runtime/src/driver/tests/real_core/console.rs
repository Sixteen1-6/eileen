//! The console's mute key (`cli::run::view::keys`) against the real core: a press of `m` after the
//! console has printed a spoken mute for a second unmutes it, and a press that saw a mute the core
//! has since left, or saw it for less than the second, changes nothing. And why she has no voice, as
//! the core words it and the console prints it.

use eileen_contracts::connectors::{ConnectorManifest, Platform, RunsIn, SidecarEvent};
use eileen_contracts::core_io::{AudioCmd, Effect, Input, UserInput};
use eileen_contracts::hud::{HudState, MicState};
use eileen_contracts::ids::{
    ConnectorId, Envelope, MonoTime, Personal, TraceCtx, TurnId, WallTime,
};
use eileen_contracts::speech::{TurnEndReason, VoiceEvent, VoiceLoss};
use eileen_core::{Core, CoreConfig, CorePorts};
use eileen_stdx::rng::CoreRng;

use super::super::started;
use super::{Limits, SidecarId, envelope, ports, setup};
use crate::bootstrap::SliceResolver;
use crate::cli::run::view::keys::Presses;
use crate::console::{Console, Printed};

/// The core, a clock the test moves, and the last state the core sent for the screen.
struct Run {
    core: Core,
    rng: CoreRng,
    now: MonoTime,
    turns: u64,
    shown: Option<HudState>,
}

impl Run {
    fn new() -> Self {
        // The resolver `eileen run` uses, which knows "mute".
        let ports = CorePorts { resolver: Box::new(SliceResolver), ..ports() };
        let core = Core::new(CoreConfig::default(), ports, None);
        let rng = setup(Limits::default()).rng;
        let mut run = Self { core, rng, now: MonoTime(0), turns: 0, shown: None };
        run.step(started());
        run.step(Input::Sidecar(SidecarId::Speech, ready()));
        run
    }

    fn step(&mut self, input: Input) -> Vec<Effect> {
        let mut effects = Vec::new();
        self.core.step(self.now, &mut self.rng, envelope(input), &mut effects);
        let effects: Vec<Effect> = effects.into_iter().map(|effect| effect.body).collect();
        for effect in &effects {
            if let Effect::Hud(state) = effect {
                self.shown = Some((**state).clone());
            }
        }
        effects
    }

    fn wait_ms(&mut self, ms: u64) {
        self.now = MonoTime(self.now.0 + ms * 1_000_000);
    }

    /// The person says `text`.
    fn say(&mut self, text: &str) {
        self.turns += 1;
        let turn = TurnId::from_parts(self.turns, u128::from(self.turns) + 77);
        let started = VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 };
        self.step(Input::Voice(started));
        self.wait_ms(400);
        self.step(Input::Voice(VoiceEvent::EndOfTurn {
            turn,
            text: Personal::new(text.to_owned()),
            smart_turn_pct: 90,
            silence_ms: 300,
            asr_confidence_pct: 95,
            reason: TurnEndReason::SmartTurn,
            source: 0,
            level_db: -30,
            frame: 0,
        }));
    }

    /// What the console printed of the core's last state, as its view says after the write.
    fn printed(&self) -> Printed {
        let state = self.shown.as_ref().expect("the core has shown its state");
        let mark = eileen_contracts::hud::MuteSeen {
            muted: state.mic == MicState::Muted,
            epoch: state.mute.epoch,
        };
        Printed { mark, answers: state.mute.answers }
    }

    fn mic(&self) -> Option<&MicState> {
        self.shown.as_ref().map(|state| &state.mic)
    }

    /// A press of the key now, as the component sends it.
    fn press(&mut self, presses: &mut Presses) -> Vec<Effect> {
        let input = presses.press(self.now);
        assert!(matches!(input, UserInput::MutePress { .. }), "a numbered press: {input:?}");
        self.step(Input::User(input))
    }
}

/// The speech process's `Ready`, which serves no tools.
pub(super) fn ready() -> SidecarEvent {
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

fn capture_on(effects: &[Effect]) -> bool {
    effects.contains(&Effect::Audio(AudioCmd::SetCapture(true)))
}

#[test]
fn a_console_key_unmutes_a_spoken_mute_and_a_stale_press_does_nothing() {
    let mut run = Run::new();
    let mut presses = Presses::default();
    run.say("Eileen, mute");
    assert_eq!(run.mic(), Some(&MicState::Muted), "a spoken mute");
    presses.printed(run.printed(), run.now);

    let early = run.press(&mut presses);
    assert!(!capture_on(&early), "within the second the press only mutes: {early:?}");
    assert_eq!(run.mic(), Some(&MicState::Muted));
    presses.printed(run.printed(), run.now);
    run.wait_ms(1_000);
    let unmuted = run.press(&mut presses);
    assert!(capture_on(&unmuted), "the mute the console showed, a second on: {unmuted:?}");
    assert_eq!(run.mic(), Some(&MicState::Listening), "listening again, with no restart");

    // Muted by voice again and printed; then unmuted and muted elsewhere before the console
    // printed either, so the press names a mute the core has left.
    presses.printed(run.printed(), run.now);
    run.say("Eileen, mute");
    presses.printed(run.printed(), run.now);
    run.wait_ms(1_000);
    run.step(Input::User(UserInput::SetMute(false)));
    run.step(Input::User(UserInput::SetMute(true)));
    let stale = run.press(&mut presses);
    assert!(!capture_on(&stale), "a stale press: {stale:?}");
    assert_eq!(run.mic(), Some(&MicState::Muted), "still muted");
}

/// A command that a row's end cuts in two cannot be copied from the terminal.
#[test]
fn why_she_has_no_voice_is_printed_with_the_command_whole() {
    let printed = |why| {
        let mut console = Console::new(Vec::new());
        for effect in Run::new().step(Input::Voice(VoiceEvent::VoiceLost { why })) {
            if let Effect::Emit(body) = effect {
                let (at, mono) = (WallTime(0), MonoTime(0));
                let ctx = TraceCtx::default();
                console.show(&Envelope { seq: 0, at, mono, ctx, body }).unwrap();
            }
        }
        String::from_utf8(console.into_inner()).unwrap()
    };
    assert_eq!(
        printed(VoiceLoss::FilesMissing).lines().collect::<Vec<_>>(),
        [
            "error  Files of my voice are missing, so I only show my answers: run",
            "     | `eileen-speech setup` (the program is beside eileen, and if you gave this",
            "     | run a data folder, set EILEEN_DATA_DIR to it for setup), then start me",
            "     | again.",
        ]
    );
    assert_eq!(
        printed(VoiceLoss::NotLoaded).lines().collect::<Vec<_>>(),
        [
            "error  My voice did not load, so I only show my answers: start me again, and if",
            "     | that does not help, run `eileen-speech setup`, which checks its files",
            "     | (the program is beside eileen, and if you gave this run a data folder,",
            "     | set EILEEN_DATA_DIR to it for setup).",
        ]
    );
    assert_eq!(
        printed(VoiceLoss::Stopped).lines().collect::<Vec<_>>(),
        [
            "error  My voice stopped working, so I only show my answers for now: I load it",
            "     | again by myself once nobody has spoken for a moment.",
        ]
    );
}
