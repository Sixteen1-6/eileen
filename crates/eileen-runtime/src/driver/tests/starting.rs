//! How a run begins: the core takes its first step with no input sent, before any component
//! starts, and only once.

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{AudioCmd, Earcon, Effect, EffectFamily, Input, UserInput};
use eileen_contracts::ids::Envelope;
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError};
use eileen_contracts::record::CoreSnapshotV1;
use eileen_core::{Core, CoreConfig};
use tokio::time::{sleep, timeout};

use super::real_core::ports;
use super::stopping::Breaks;
use super::{
    Act, Driver, Limits, PATIENCE, Probes, RUN_STARTED, Setup, Shutdown, VOICE, envelope,
    next_seen, nz, physical, recorded, scripted, secs, setup, started, steps_of, toggle,
};

const START: Effect = Effect::Sidecar(SidecarId::Speech, SidecarCmd::Start);
const RESTART: Effect = Effect::Sidecar(SidecarId::Speech, SidecarCmd::Restart);
const MUTE: Effect = Effect::Audio(AudioCmd::SetCapture(false));

/// Looks into its effect queue the moment it is started, before its task has run, and keeps what
/// it found.
struct Early(Arc<OnceLock<Option<Effect>>>);

impl Component for Early {
    fn name(&self) -> &'static str {
        "early"
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        VOICE
    }

    fn start(
        self: Box<Self>,
        mut ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        let found = match pin!(ctx.effects.recv()).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(effect) => effect.map(|effect| effect.body),
            Poll::Pending => None,
        };
        self.0.set(found).unwrap();
        Box::pin(async move {
            ctx.shutdown.wait().await;
            Ok(())
        })
    }
}

/// Nothing here sends an input: not the brain's `Ready`, not a memory sample.
#[tokio::test(start_paused = true)]
async fn the_speech_process_starts_with_the_run_though_nothing_sends_an_input() {
    let (probes, mut seen) = Probes::new();
    let components = vec![
        probes.boxed("audio", VOICE, Act::Serve),
        probes.boxed("sidecars", &[EffectFamily::Sidecar], Act::Serve),
    ];
    let driver = Driver::new(CoreConfig::default(), ports(), setup(Limits::default()));
    let shutdown = Shutdown::new();
    let run = eileen_rt::task::spawn("test.driver", driver.run(components, shutdown.clone()));

    let (_, start) = next_seen(&mut seen).await.expect("the core's first effect");
    assert_eq!(start.body, START);
    assert_eq!(start.mono, secs(0), "at the run's start");

    shutdown.trigger();
    assert_eq!(run.await.unwrap(), Ok(()), "the run ends well");
}

#[tokio::test(start_paused = true)]
async fn a_mute_waits_for_the_audio_component_before_it_starts() {
    let found = Arc::new(OnceLock::new());
    let muted = CoreSnapshotV1 { v: 1, muted: true, ..CoreSnapshotV1::default() };
    let setup = Setup { snapshot: Some(muted), ..setup(Limits::default()) };
    let driver = Driver::new(CoreConfig::default(), ports(), setup);
    let shutdown = Shutdown::new();
    let components: Vec<Box<dyn Component>> = vec![Box::new(Early(Arc::clone(&found)))];
    let run = eileen_rt::task::spawn("test.driver", driver.run(components, shutdown.clone()));
    tokio::task::yield_now().await;
    shutdown.trigger();
    assert_eq!(run.await.unwrap(), Ok(()), "the run ends well");
    assert_eq!(found.get(), Some(&Some(MUTE)), "before it could open the microphone");
}

#[tokio::test(start_paused = true)]
async fn a_first_step_with_more_effects_than_a_queue_holds_does_not_hold_up_the_start() {
    let (probes, mut seen) = Probes::new();
    let limits = Limits { effects: nz(1), ..Limits::default() };
    let (driver, _steps) = scripted(limits, |_| vec![Effect::Audio(AudioCmd::Unduck); 3]);
    let shutdown = Shutdown::new();
    let voice = probes.boxed("voice", VOICE, Act::Serve);
    let run = eileen_rt::task::spawn("test.driver", driver.run(vec![voice], shutdown.clone()));
    for seq in 1..=3 {
        let (_, effect) = next_seen(&mut seen).await.expect("the component never started");
        assert_eq!(effect.seq, seq, "each effect, in order");
    }
    shutdown.trigger();
    assert_eq!(run.await.unwrap(), Ok(()), "the run ends well");
}

/// The room made for the first step is never less than [`Limits::effects`], for the whole run.
#[tokio::test(start_paused = true)]
async fn a_first_step_with_few_effects_leaves_each_queue_its_usual_room() {
    let (probes, _seen) = Probes::new();
    let (feeder, sink) = probes.feeder("feeder", &[]);
    let components = vec![feeder, probes.boxed("stubborn", VOICE, Act::Stubborn)];
    let limits =
        Limits { effects: nz(4), stop_within: Duration::from_secs(2), ..Limits::default() };
    let unduck = Effect::Audio(AudioCmd::Unduck);
    let (driver, steps) = scripted(limits, move |input| {
        vec![unduck.clone(); if matches!(input, Input::Timer(_)) { 2 } else { 1 }]
    });
    let shutdown = Shutdown::new();
    let run = eileen_rt::task::spawn("test.driver", driver.run(components, shutdown.clone()));
    let sink = sink.await.unwrap();
    for _ in 0..4 {
        sink.send(envelope(toggle())).unwrap();
    }
    sleep(Duration::from_secs(1)).await;
    let taken = steps_of(&steps).len() - 1;
    assert_eq!(taken, 3, "two more fit beside the first two, and the third waits for room");

    shutdown.trigger();
    let outcome = timeout(PATIENCE, run).await.expect("the run ends").unwrap();
    assert_eq!(outcome, Ok(()), "a run asked to stop ends well");
}

#[tokio::test(start_paused = true)]
async fn a_run_asked_to_stop_before_it_starts_takes_no_step_and_starts_nothing() {
    let found = Arc::new(OnceLock::new());
    let (driver, steps) = scripted(Limits::default(), |_| Vec::new());
    let shutdown = Shutdown::new();
    shutdown.trigger();
    let components: Vec<Box<dyn Component>> = vec![Box::new(Early(Arc::clone(&found)))];
    let outcome = timeout(PATIENCE, driver.run(components, shutdown)).await;
    assert_eq!(outcome, Ok(Ok(())), "it ends well");
    assert!(steps_of(&steps).is_empty(), "the core was never stepped");
    assert_eq!(found.get(), None, "no component started");
}

#[tokio::test(start_paused = true)]
async fn a_core_that_panics_on_its_first_step_starts_nothing() {
    let found = Arc::new(OnceLock::new());
    let driver = Driver::with_machine(Box::new(Breaks(started())), setup(Limits::default()));
    let shutdown = Shutdown::new();
    let components: Vec<Box<dyn Component>> = vec![Box::new(Early(Arc::clone(&found)))];
    let run = eileen_rt::task::spawn("test.driver", driver.run(components, shutdown.clone()));
    let joined = timeout(PATIENCE, run).await.expect("the driver's task ends");
    assert!(joined.is_err_and(|error| error.is_panic()), "the core's panic ends it");
    assert!(shutdown.is_triggered(), "whoever waits on the run is told");
    assert_eq!(found.get(), None, "no component started");
}

/// The first step asks for what any first step does and nothing for its input, and no timer the
/// core sets has its number, so a timer of the core's own is never taken for it.
#[test]
fn the_core_does_nothing_for_the_first_step_s_input_itself() {
    let step = |core: &mut Core, input| {
        let mut effects = Vec::new();
        core.step(secs(1), &mut setup(Limits::default()).rng, envelope(input), &mut effects);
        effects
    };
    let mut core = Core::new(CoreConfig::default(), ports(), None);
    let first = step(&mut core, started());
    let mut other = Core::new(CoreConfig::default(), ports(), None);
    assert_eq!(first, step(&mut other, physical()), "as with any other input");
    let set = |effect: &Envelope<Effect>| {
        if let Effect::SetTimer { id, .. } = effect.body { Some(id) } else { None }
    };
    let timers: Vec<_> = first.iter().filter_map(set).collect();
    assert!(!timers.is_empty() && !timers.contains(&RUN_STARTED), "{timers:?}");
    assert_eq!(step(&mut core, started()), [], "and nothing again");
}

/// A run from `snapshot` in which the user mutes and the speech process exits and is started
/// again: what the microphone and the speech process were told, and the snapshot the core left.
async fn a_run_with_a_restart(snapshot: Option<CoreSnapshotV1>) -> (Vec<Effect>, CoreSnapshotV1) {
    const FAMILIES: &[EffectFamily] = &[EffectFamily::Audio, EffectFamily::Sidecar];
    let resumed = Setup { snapshot: snapshot.clone(), ..setup(Limits::default()) };
    let mut driver = Driver::new(CoreConfig::default(), ports(), resumed);
    let lane = driver.record_inputs(nz(8));
    let (probes, mut seen) = Probes::new();
    let (feeder, sink) = probes.feeder("voice", FAMILIES);
    let shutdown = Shutdown::new();
    let run = eileen_rt::task::spawn("test.driver", driver.run(vec![feeder], shutdown.clone()));
    let sink = sink.await.unwrap();
    sink.send(envelope(Input::User(UserInput::SetMute(true)))).unwrap();
    let exited = SidecarEvent::Exited { code: Some(1) };
    sink.send(envelope(Input::Sidecar(SidecarId::Speech, exited))).unwrap();
    let mut told = Vec::new();
    while told.last().is_none_or(|last: &Envelope<Effect>| last.body != RESTART) {
        told.push(next_seen(&mut seen).await.expect("the restart").1);
    }
    shutdown.trigger();
    assert_eq!(run.await.unwrap(), Ok(()), "the run ends well");

    let steps = recorded(&lane);
    let firsts: Vec<u64> =
        steps.iter().filter(|s| s.input.body == started()).map(|s| s.input.seq).collect();
    assert_eq!(firsts, [1], "one first step, before every input");
    // The recording alone, from the state the run began with, gives the same effects.
    let mut core = Core::new(CoreConfig::default(), ports(), snapshot);
    let mut rng = setup(Limits::default()).rng;
    let mut again = Vec::new();
    for step in steps {
        core.step(step.now, &mut rng, step.input, &mut again);
    }
    again.retain(|effect| FAMILIES.contains(&effect.body.family()));
    assert_eq!(again, told, "a replay matches the run");
    (told.into_iter().map(|effect| effect.body).collect(), core.snapshot())
}

#[tokio::test(start_paused = true)]
async fn each_run_takes_one_first_step_and_its_recording_repeats_it() {
    let (told, snapshot) = a_run_with_a_restart(None).await;
    let earcon = Effect::Audio(AudioCmd::Earcon(Earcon::Muted));
    assert_eq!(told, [START, earcon, MUTE, RESTART], "the restart is no second start");
    assert!(snapshot.muted, "the core left a mute");

    // The next core, from what the last one left, begins once too, its microphone off first.
    let (told, _) = a_run_with_a_restart(Some(snapshot)).await;
    assert_eq!(told, [MUTE, START, RESTART], "muted before anything else, and only once");
}
