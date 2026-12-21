//! How `eileen run` stops, which flags it refuses, and the session id it mints.

use std::future::{Future, pending, ready};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use eileen_contracts::core_io::EffectFamily;
use eileen_contracts::ids::{MonoTime, SessionId, WallTime};
use eileen_contracts::ports::ShutdownSignal;
use eileen_stdx::clock::Clock;
#[cfg(unix)]
use eileen_trace::names;
#[cfg(unix)]
use eileen_trace::test_support::{Captured, capture};
use tokio::time::timeout;

#[cfg(unix)]
use super::stop_asked;
use super::{RunArgs, mint_session, not_built_flag, until_stopped};
use crate::cli::CliError;
use crate::driver::{RunError, Shutdown};

/// Ctrl+C pressed `times` times, the last press counted in `presses`.
fn pressed(times: u32, presses: &AtomicU32) -> impl FnMut() -> BoxFuture + '_ {
    move || {
        let n = presses.fetch_add(1, Ordering::Relaxed);
        if n < times { Box::pin(ready(())) } else { Box::pin(pending()) }
    }
}

type BoxFuture = std::pin::Pin<Box<dyn Future<Output = ()> + Send>>;

/// A guard against a test that hangs: paused time reaches it as soon as nothing else can run.
const HANG: Duration = Duration::from_secs(60);

#[tokio::test(start_paused = true)]
async fn the_first_ctrl_c_asks_the_run_to_stop_and_waits_for_it_to_end() {
    let shutdown = Shutdown::new();
    let watched = shutdown.clone();
    // The driver ends once its shutdown is triggered, after its components' grace.
    let run = async move {
        ShutdownSignal::wait(&watched).await;
        tokio::time::sleep(Duration::from_secs(5)).await;
        Err(RunError::Panicked { component: "late" })
    };
    let presses = AtomicU32::new(0);
    let ended = timeout(HANG, until_stopped(run, &shutdown, pressed(1, &presses))).await;
    assert_eq!(
        ended.expect("the run ended"),
        Err(RunError::Panicked { component: "late" }),
        "the run's own end, not one the press made up"
    );
    assert!(shutdown.is_triggered(), "the first press triggers the shutdown");
    assert_eq!(presses.load(Ordering::Relaxed), 2, "a second press is listened for meanwhile");
}

#[tokio::test(start_paused = true)]
async fn a_second_ctrl_c_drops_a_run_that_will_not_end() {
    let shutdown = Shutdown::new();
    let presses = AtomicU32::new(0);
    let ended = timeout(
        HANG,
        until_stopped(pending::<Result<(), RunError>>(), &shutdown, pressed(2, &presses)),
    )
    .await;
    assert_eq!(ended.expect("the run ended"), Ok(()), "the second press ends it");
    assert!(shutdown.is_triggered());
    assert_eq!(presses.load(Ordering::Relaxed), 2);
}

/// Sends this process `signal`, as Ctrl+C (SIGINT), a log out (SIGTERM) or a closed terminal
/// (SIGHUP) would. Only one test sends any, so no other test's listener can hear it.
#[cfg(unix)]
fn send(signal: rustix::process::Signal) {
    rustix::process::kill_process(rustix::process::getpid(), signal).unwrap();
}

/// Real signals, so real time: the OS delivers them through tokio's I/O driver, and paused
/// time would reach the guard the moment the runtime waited on it. Each signal heard is a
/// `signal.received` that names it.
#[cfg(unix)]
#[test]
fn sigterm_and_sighup_stop_the_run_as_ctrl_c_does() {
    use rustix::process::Signal;

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let signals = [(Signal::INT, "sigint"), (Signal::TERM, "sigterm"), (Signal::HUP, "sighup")];
    for (i, &(first, first_name)) in signals.iter().enumerate() {
        let (second, second_name) = signals[(i + 1) % signals.len()];
        // The run sends each signal once it is polled, after `stop_asked` listened.
        let shutdown = Shutdown::new();
        let watched = shutdown.clone();
        let run = async move {
            send(first);
            ShutdownSignal::wait(&watched).await;
            Err(RunError::Panicked { component: "late" })
        };
        let (ended, captured) = capture(|| {
            runtime
                .block_on(async { timeout(HANG, until_stopped(run, &shutdown, stop_asked)).await })
        });
        let ended = ended.unwrap_or_else(|_| panic!("{first_name} was not heard"));
        assert_eq!(ended, Err(RunError::Panicked { component: "late" }), "the run's own end");
        assert!(shutdown.is_triggered(), "{first_name} triggers the shutdown");
        assert_eq!(received(&captured), [first_name]);

        let shutdown = Shutdown::new();
        let watched = shutdown.clone();
        let run = async move {
            send(first);
            ShutdownSignal::wait(&watched).await;
            send(second);
            pending::<Result<(), RunError>>().await
        };
        let (ended, captured) = capture(|| {
            runtime
                .block_on(async { timeout(HANG, until_stopped(run, &shutdown, stop_asked)).await })
        });
        let ended =
            ended.unwrap_or_else(|_| panic!("{second_name} after {first_name} was not heard"));
        assert_eq!(ended, Ok(()), "{second_name} drops a run that will not end");
        assert_eq!(received(&captured), [first_name, second_name]);
    }
}

/// The signals each `signal.received` names, in order.
#[cfg(unix)]
fn received(captured: &Captured) -> Vec<&str> {
    captured
        .events_named(names::SIGNAL_RECEIVED)
        .into_iter()
        .map(|event| event.fields["signal"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn a_component_that_fails_ends_the_run_with_its_name_and_no_press() {
    let shutdown = Shutdown::new();
    let failed = RunError::Panicked { component: "audio" };
    let ended = until_stopped(ready(Err(failed.clone())), &shutdown, pending).await;
    assert_eq!(ended, Err(failed.clone()));
    assert!(!shutdown.is_triggered(), "no press, so the run is not asked to stop");
    assert_eq!(CliError::from(failed).to_string(), "Eileen stopped: the audio component panicked.");
    let wiring = RunError::FamilyClaimedTwice {
        family: EffectFamily::Hook,
        first: "loopback",
        second: "audio",
    };
    assert!(
        CliError::from(wiring).to_string().starts_with("Eileen could not start: "),
        "found before any component started"
    );
}

#[test]
fn a_flag_whose_part_is_not_built_is_refused_not_ignored() {
    assert_eq!(not_built_flag(&RunArgs::default()), Ok(()));
    let ok = RunArgs { data_dir: Some(PathBuf::from("data")), no_hud: true, ..RunArgs::default() };
    assert_eq!(not_built_flag(&ok), Ok(()), "flags the run honours");
    let cases = [
        (
            RunArgs { audio_source: Some("wav:a.wav".into()), ..RunArgs::default() },
            "--audio-source",
        ),
        (
            RunArgs { audio_sink: Some("capture:b.wav".into()), ..RunArgs::default() },
            "--audio-sink",
        ),
        (RunArgs { stub_harness: Some("s.ndjson".into()), ..RunArgs::default() }, "--stub-harness"),
        (RunArgs { muted: true, ..RunArgs::default() }, "--muted"),
        (RunArgs { replay_models: Some("models".into()), ..RunArgs::default() }, "--replay-models"),
        (RunArgs { console: true, ..RunArgs::default() }, "--console"),
        (RunArgs { test_harness: true, ..RunArgs::default() }, "--test-harness"),
    ];
    for (args, flag) in cases {
        let Err(CliError::NotBuilt { command }) = not_built_flag(&args) else {
            panic!("{flag} is refused");
        };
        assert_eq!(command, format!("eileen run {flag}"));
    }
}

struct At(i64);

impl Clock for At {
    fn mono(&self) -> MonoTime {
        MonoTime(0)
    }

    fn wall(&self) -> WallTime {
        WallTime(self.0)
    }
}

#[test]
fn the_session_id_carries_the_wall_clock_and_the_random_bits() {
    let id = mint_session(&At(1_790_000_000_123_456), 42);
    assert_eq!(id, SessionId::from_parts(1_790_000_000_123, 42));
    assert_ne!(mint_session(&At(1_790_000_000_123_456), 43), id, "the random bits tell two apart");
    assert_eq!(mint_session(&At(-5_000), 7), SessionId::from_parts(0, 7), "before 1970 reads as 0");
}
