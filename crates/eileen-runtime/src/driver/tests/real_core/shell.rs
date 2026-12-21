//! The shell component of every OS (`eileen_platform::shell_component`) behind the driver and
//! the real core, over a shell the test holds: a mute from elsewhere shows in the tray, a
//! physical press undoes it, and what nothing vouches for never does.

use std::sync::{Arc, Mutex};

use eileen_contracts::core_io::{Toast, UserInput};
use eileen_platform::shell_component::{AskSink, MuteControls, ShellParts, component};
use eileen_platform::{
    PlatformError, PowerRequest, ShellHost, ShellInputEvent, Subscription, TrayState, VirtualKey,
};
use eileen_rt::channel::{Receiver, Sender, bounded};

use super::super::PATIENCE;
use super::{CoreConfig, Driver, Input, Limits, Probes, Shutdown, envelope, nz, ports, setup};
use tokio::time::timeout;

/// Hands each drawing of the tray to the test, and answers everything else as not built.
struct Tray(Sender<TrayState>);

const NOT_BUILT: PlatformError = PlatformError::Unavailable { what: "the test's shell" };

impl ShellHost for Tray {
    fn register_hotkey(&self, _: &str, _: u32) -> Result<(), PlatformError> {
        Err(NOT_BUILT)
    }
    fn set_tray(&self, state: TrayState) -> Result<(), PlatformError> {
        self.0.try_send(state).map_err(|_| NOT_BUILT)
    }
    fn toast(&self, _: &Toast) -> Result<(), PlatformError> {
        Err(NOT_BUILT)
    }
    fn watch_input(
        &self,
        _: VirtualKey,
        _: Box<dyn Fn(ShellInputEvent) + Send + Sync>,
    ) -> Result<Subscription, PlatformError> {
        Err(NOT_BUILT)
    }
    fn set_run_at_sign_in(&self, _: bool) -> Result<(), PlatformError> {
        Err(NOT_BUILT)
    }
    fn keep_awake(&self) -> Result<PowerRequest, PlatformError> {
        Err(NOT_BUILT)
    }
    fn lock_workstation(&self) -> Result<(), PlatformError> {
        Err(NOT_BUILT)
    }
    fn session_locked(&self) -> Result<bool, PlatformError> {
        Err(NOT_BUILT)
    }
}

async fn next(drawn: &mut Receiver<TrayState>) -> Option<String> {
    let state = timeout(PATIENCE, drawn.recv()).await.expect("a drawing")?;
    assert_eq!(state.menu[0].checked, Some(state.muted), "the mark and the icon agree");
    Some(state.tooltip)
}

/// On real time, since the shell's thread is real: the paused clock would run past it.
#[tokio::test]
async fn a_mute_from_elsewhere_shows_in_the_tray_and_only_a_physical_press_undoes_it() {
    let (draw, mut drawn) = bounded("test.drawn", nz(16));
    let presses: Arc<Mutex<Option<AskSink>>> = Arc::default();
    let hold = Arc::clone(&presses);
    let shell = component(ShellParts {
        open: Box::new(move |ask| {
            *hold.lock().unwrap() = Some(ask);
            Ok(Tray(draw.clone()))
        }),
        spawn: |name, work| eileen_stdx::thread::spawn_named(name, work),
        report: Arc::new(|_report| {}),
        mute: MuteControls { chord: Some("ctrl+alt+m".to_owned()), hotkey: 1, item: "mute" },
    });
    let press = |asked| presses.lock().unwrap().as_ref().expect("the shell is open")(asked);
    let (probes, _seen) = Probes::new();
    let (elsewhere, sink) = probes.feeder("elsewhere", &[]);
    let driver = Driver::new(CoreConfig::default(), ports(), setup(Limits::default()));
    let shutdown = Shutdown::new();
    let run = driver.run(vec![shell, elsewhere], shutdown.clone());
    let run = eileen_rt::task::spawn("test.driver", run);

    assert_eq!(next(&mut drawn).await.as_deref(), Some("Eileen is starting"));
    let muted = envelope(Input::User(UserInput::SetMute(true)));
    sink.await.unwrap().send(muted).unwrap();
    press(UserInput::ToggleMute);
    assert_eq!(next(&mut drawn).await.as_deref(), Some("Eileen: muted"), "both meant to mute");
    press(UserInput::ToggleMute);
    assert_eq!(next(&mut drawn).await.as_deref(), Some("Eileen: not muted"), "a physical press");
    press(UserInput::SetMute(true));
    assert_eq!(next(&mut drawn).await.as_deref(), Some("Eileen: muted"), "a program's press");
    press(UserInput::SetMute(true));

    shutdown.trigger();
    assert_eq!(run.await.unwrap(), Ok(()), "the run ends well");
    assert_eq!(next(&mut drawn).await, None, "and its second press drew nothing");
}
