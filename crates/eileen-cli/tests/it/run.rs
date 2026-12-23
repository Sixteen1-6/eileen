//! `eileen run` from its flags to what its components are told.

use std::fs;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use eileen_audio::{
    AudioError, AudioSink, AudioSource, AudioStream, CaptureCallback, RenderCallback, StreamFormat,
};
use eileen_cli::wiring;
use eileen_cli::wiring::sound::{self, Devices, Sound};
use eileen_cli::wiring::speech::Speech;
use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Effect, EffectFamily, Input, UserInput};
use eileen_contracts::ids::{Envelope, MonoTime, Personal, TraceCtx, WallTime};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError};
use eileen_runtime::cli::{RunArgs, Wired, run};
use eileen_stdx::clock::{Clock, SystemClock};
use tokio::sync::watch;
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

fn input(body: Input) -> Envelope<Input> {
    let (at, mono) = (WallTime(0), MonoTime(0));
    Envelope { seq: 0, at, mono, ctx: TraceCtx::default(), body }
}

/// The arguments of a run that starts muted, over a data folder named `name`, removed after `run`.
fn muted<T>(name: &str, run: impl FnOnce(&RunArgs) -> T) -> T {
    let folder = format!("{name}-{}", std::process::id());
    let data_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    let ran = run(&RunArgs { muted: true, data_dir: Some(data_dir.clone()), ..RunArgs::default() });
    let _best_effort = fs::remove_dir_all(data_dir);
    ran
}

/// Stands in for the audio component: wakes the core, keeps the first thing it is told, and
/// ends the run.
struct FirstAudio(Arc<OnceLock<Effect>>);

impl Component for FirstAudio {
    fn name(&self) -> &'static str {
        "first_audio"
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[EffectFamily::Audio]
    }

    fn start(
        self: Box<Self>,
        mut ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(async move {
            let wakes = input(Input::Activity(ActivityEvent::MicInUseElsewhere(false)));
            ctx.inputs.send(wakes).unwrap();
            let told = timeout(HANG, ctx.effects.recv()).await.expect("told nothing").unwrap();
            self.0.set(told.body).unwrap();
            Err(ComponentError { component: "first_audio", message: "told".to_owned() })
        })
    }
}

#[test]
fn a_run_started_muted_first_tells_the_microphone_to_stop() {
    let first = Arc::new(OnceLock::new());
    let ended = muted("muted", |args| {
        run(args, |_, _| {
            let components: Vec<Box<dyn Component>> =
                vec![Box::new(FirstAudio(Arc::clone(&first)))];
            Ok(Wired { config: wiring::core_config(), ports: wiring::ports(), components })
        })
    });
    assert!(ended.is_err(), "the stand-in ended the run");
    assert_eq!(first.get(), Some(&Effect::Audio(AudioCmd::SetCapture(false))));
}

/// The devices of a machine whose person unmutes Eileen, played by the test.
#[derive(Clone)]
struct Machine {
    /// The person has unmuted her.
    unmuted: Arc<AtomicBool>,
    /// For each time the microphone was opened, whether that was after the unmute.
    opened: watch::Sender<Vec<bool>>,
    /// The speakers play, so the audio component has started.
    plays: watch::Sender<bool>,
}

struct Open;

impl AudioStream for Open {
    fn stop(self: Box<Self>) {}
}

impl AudioSource for Machine {
    fn format(&self) -> StreamFormat {
        StreamFormat { sample_rate_hz: 16_000, channels: 1 }
    }

    fn start(&mut self, _: CaptureCallback) -> Result<Box<dyn AudioStream>, AudioError> {
        self.opened.send_modify(|opened| opened.push(self.unmuted.load(Ordering::SeqCst)));
        Ok(Box::new(Open))
    }
}

impl AudioSink for Machine {
    fn format(&self) -> StreamFormat {
        StreamFormat { sample_rate_hz: 48_000, channels: 2 }
    }

    fn start(&mut self, _: RenderCallback) -> Result<Box<dyn AudioStream>, AudioError> {
        self.plays.send_replace(true);
        Ok(Box::new(Open))
    }
}

/// Waits until what `state` holds `is` so.
async fn until<T>(state: &watch::Sender<T>, is: impl FnMut(&T) -> bool, otherwise: &str) {
    let mut state = state.subscribe();
    let found = timeout(HANG, state.wait_for(is)).await.map(drop);
    found.expect(otherwise);
}

/// Plays the person: asks something, unmutes once that was taken, and ends the run when the
/// microphone is open.
struct Person(Machine);

impl Component for Person {
    fn name(&self) -> &'static str {
        "person"
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[EffectFamily::Emit]
    }

    fn start(
        self: Box<Self>,
        mut ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(async move {
            let Machine { unmuted, opened, plays } = &self.0;
            until(plays, |plays| *plays, "the audio component did not start").await;
            let text = Personal::new("what time is it".to_owned());
            ctx.inputs.send(input(Input::User(UserInput::Typed { text }))).unwrap();
            timeout(HANG, ctx.effects.recv()).await.expect("nothing was said of it").unwrap();
            unmuted.store(true, Ordering::SeqCst);
            ctx.inputs.send(input(Input::User(UserInput::SetMute(false)))).unwrap();
            until(opened, |all| !all.is_empty(), "the unmute did not open the microphone").await;
            Err(ComponentError { component: "person", message: "left".to_owned() })
        })
    }
}

#[test]
fn a_run_started_muted_opens_the_real_microphone_only_once_it_is_unmuted() {
    let machine = Machine {
        unmuted: Arc::default(),
        opened: watch::Sender::new(Vec::new()),
        plays: watch::Sender::new(false),
    };
    let ended = muted("unmuted", |args| {
        run(args, |args, _| {
            let devices = || Devices {
                sound: Sound {
                    capture: Some(Arc::new(Mutex::new(machine.clone()))),
                    playback: Some(Arc::new(Mutex::new(machine.clone()))),
                },
                privacy: "",
            };
            let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
            let sound = sound::of(args, Sound::default(), true, &clock, devices);
            let platform = wiring::platform(Path::new("data")).unwrap();
            let mut components =
                wiring::components(&platform, eileen_harness::unwired(), Speech::default(), sound);
            // The others read the machine, or have no part in this.
            components.retain(|component| component.name() == "audio");
            assert_eq!(components.len(), 1, "the audio component itself");
            components.push(Box::new(Person(machine.clone())));
            Ok(Wired { config: wiring::core_config(), ports: wiring::ports(), components })
        })
    });
    assert!(ended.unwrap_err().to_string().contains("person"), "the person ended the run");
    assert_eq!(*machine.opened.borrow(), [true], "once, and not before the unmute");
}

mod e2e;
