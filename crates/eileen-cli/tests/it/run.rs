//! `eileen run` from its flags to what its components are told.

use std::fs;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use eileen_cli::wiring;
use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Effect, EffectFamily, Input};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError};
use eileen_runtime::cli::{RunArgs, Wired, run};
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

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
            let body = Input::Activity(ActivityEvent::MicInUseElsewhere(false));
            let (at, mono) = (WallTime(0), MonoTime(0));
            let wakes = Envelope { seq: 0, at, mono, ctx: TraceCtx::default(), body };
            ctx.inputs.send(wakes).unwrap();
            let told = timeout(HANG, ctx.effects.recv()).await.expect("told nothing").unwrap();
            self.0.set(told.body).unwrap();
            Err(ComponentError { component: "first_audio", message: "told".to_owned() })
        })
    }
}

#[test]
fn a_run_started_muted_first_tells_the_microphone_to_stop() {
    let data_dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("muted-{}", std::process::id()));
    let args = RunArgs { muted: true, data_dir: Some(data_dir.clone()), ..RunArgs::default() };
    let first = Arc::new(OnceLock::new());
    let ended = run(&args, |_, _| {
        let components: Vec<Box<dyn Component>> = vec![Box::new(FirstAudio(Arc::clone(&first)))];
        Ok(Wired { config: wiring::core_config(), ports: wiring::ports(), components })
    });
    let _best_effort = fs::remove_dir_all(data_dir);
    assert!(ended.is_err(), "the stand-in ended the run");
    assert_eq!(first.get(), Some(&Effect::Audio(AudioCmd::SetCapture(false))));
}

mod e2e;
