//! The shell component of every OS (`eileen_platform::shell_component`) behind the driver and
//! the real core, over a shell the test holds: a mute from elsewhere shows in the tray, a
//! physical press undoes it once the tray has shown it, and what nothing vouches for never does.
//! That the presses within the second only mute is the component's own tests' to show, on no
//! real clock.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
struct Tray {
    drawn: Sender<TrayState>,
    /// The user reaches for the mute, and presses while the tray turns to muted by itself.
    reaching: Arc<AtomicBool>,
    presses: Presses,
}

/// Where the shell's presses go, once it is open.
type Presses = Arc<Mutex<Option<AskSink>>>;

fn press(presses: &Presses, asked: UserInput) {
    presses.lock().unwrap().as_ref().expect("the shell is open")(asked);
}

const NOT_BUILT: PlatformError = PlatformError::Unavailable { what: "the test's shell" };

impl ShellHost for Tray {
    fn register_hotkey(&self, _: &str, _: u32) -> Result<(), PlatformError> {
        Err(NOT_BUILT)
    }
    fn set_tray(&self, state: TrayState) -> Result<(), PlatformError> {
        if state.muted && self.reaching.swap(false, Ordering::SeqCst) {
            press(&self.presses, UserInput::ToggleMute);
        }
        self.drawn.try_send(state).map_err(|_| NOT_BUILT)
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

/// How long the first press waits for the drawing it may bring. Each later one waits twice as long.
const TRY: Duration = Duration::from_millis(100);

/// Presses until the tray says that the core is not muted, as a user does who sees no answer. A
/// press within the second after a drawing only mutes, so nothing changes. On a machine too busy to
/// draw within one wait, the next press comes before the tray has shown that the last one unmuted:
/// by the same rule it mutes again, and the tray may then show only that. So a drawing of a mute is
/// no answer yet, and the longer wait after the next press gives that one's drawing time to come.
async fn press_until_unmuted(presses: &Presses, drawn: &mut Receiver<TrayState>) -> Option<String> {
    for tries in 0..7 {
        press(presses, UserInput::ToggleMute);
        if let Ok(state) = timeout(TRY * 2_u32.pow(tries), drawn.recv()).await {
            let state = state?;
            assert_eq!(state.menu[0].checked, Some(state.muted), "the mark and the icon agree");
            if !state.muted {
                return Some(state.tooltip);
            }
        }
    }
    None
}

/// On real time, since the shell's thread is real: the paused clock would run past it.
#[tokio::test]
async fn a_mute_from_elsewhere_shows_in_the_tray_and_only_a_physical_press_undoes_it() {
    let (draw, mut drawn) = bounded("test.drawn", nz(16));
    let (presses, reaching) = (Presses::default(), Arc::new(AtomicBool::new(false)));
    let (hold, reaches) = (Arc::clone(&presses), Arc::clone(&reaching));
    let shell = component(ShellParts {
        open: Box::new(move |ask| {
            *hold.lock().unwrap() = Some(ask);
            let (drawn, reaching) = (draw.clone(), Arc::clone(&reaches));
            Ok(Tray { drawn, reaching, presses: Arc::clone(&hold) })
        }),
        spawn: |name, work| eileen_stdx::thread::spawn_named(name, work),
        report: Arc::new(|_report| {}),
        mute: MuteControls { chord: Some("ctrl+alt+m".to_owned()), hotkey: 1, item: "mute" },
    });
    let press = |asked| press(&presses, asked);
    let (probes, _seen) = Probes::new();
    let (elsewhere, sink) = probes.feeder("elsewhere", &[]);
    let driver = Driver::new(CoreConfig::default(), ports(), setup(Limits::default()));
    let shutdown = Shutdown::new();
    let run = driver.run(vec![shell, elsewhere], shutdown.clone());
    let run = eileen_rt::task::spawn("test.driver", run);

    // The core's first step needs no input, so its first snapshot may reach the shell before the
    // shell's thread first draws the tray, or just after it.
    let mut first = next(&mut drawn).await;
    if first.as_deref() == Some("Eileen is starting") {
        first = next(&mut drawn).await;
    }
    assert_eq!(first.as_deref(), Some("Eileen: not muted"), "the core's first step");
    let sink = sink.await.unwrap();
    let mute = || sink.send(envelope(Input::User(UserInput::SetMute(true)))).unwrap();
    mute();
    press(UserInput::ToggleMute);
    assert_eq!(next(&mut drawn).await.as_deref(), Some("Eileen: muted"), "both meant to mute");
    let unmuted = press_until_unmuted(&presses, &mut drawn).await;
    assert_eq!(unmuted.as_deref(), Some("Eileen: not muted"), "a physical press");
    reaching.store(true, Ordering::SeqCst);
    mute();
    assert_eq!(next(&mut drawn).await.as_deref(), Some("Eileen: muted"), "and a press with it");
    let unmuted = press_until_unmuted(&presses, &mut drawn).await;
    assert_eq!(unmuted.as_deref(), Some("Eileen: not muted"), "the presses after");
    press(UserInput::SetMute(true));
    assert_eq!(next(&mut drawn).await.as_deref(), Some("Eileen: muted"), "a program's press");
    press(UserInput::SetMute(true));

    shutdown.trigger();
    assert_eq!(run.await.unwrap(), Ok(()), "the run ends well");
    assert_eq!(next(&mut drawn).await, None, "and its second press drew nothing");
}
