//! How `eileen run` stops, which flags it refuses, and the session id it mints.

use std::future::{Future, pending, ready};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use eileen_contracts::ids::{MonoTime, SessionId, WallTime};
use eileen_contracts::ports::ShutdownSignal;
use eileen_stdx::clock::Clock;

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

#[tokio::test]
async fn the_first_ctrl_c_asks_the_run_to_stop_and_the_run_ends_by_itself() {
    let shutdown = Shutdown::new();
    let watched = shutdown.clone();
    // The driver ends once its shutdown is triggered.
    let run = async move {
        ShutdownSignal::wait(&watched).await;
        Ok(())
    };
    let presses = AtomicU32::new(0);
    let ended = until_stopped(run, &shutdown, pressed(1, &presses)).await;
    assert_eq!(ended, Ok(()));
    assert!(shutdown.is_triggered(), "the first press triggers the shutdown");
}

#[tokio::test]
async fn a_second_ctrl_c_drops_a_run_that_will_not_end() {
    let shutdown = Shutdown::new();
    let presses = AtomicU32::new(0);
    let ended =
        until_stopped(pending::<Result<(), RunError>>(), &shutdown, pressed(2, &presses)).await;
    assert_eq!(ended, Ok(()), "the second press ends it");
    assert!(shutdown.is_triggered());
    assert_eq!(presses.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn a_component_that_fails_ends_the_run_with_its_name_and_no_press() {
    let shutdown = Shutdown::new();
    let failed = RunError::Panicked { component: "audio" };
    let ended = until_stopped(ready(Err(failed.clone())), &shutdown, pending).await;
    assert_eq!(ended, Err(failed.clone()));
    assert!(!shutdown.is_triggered(), "the driver stopped the components itself");
    assert_eq!(CliError::from(failed).to_string(), "Eileen stopped: the audio component panicked");
}

#[test]
fn a_flag_whose_part_is_not_built_is_refused_not_ignored() {
    assert_eq!(not_built_flag(&RunArgs::default()), Ok(()));
    let ok = RunArgs {
        data_dir: Some(PathBuf::from("data")),
        replay_models: Some(PathBuf::from("recordings")),
        muted: true,
        no_hud: true,
        ..RunArgs::default()
    };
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
    assert_eq!(mint_session(&At(-5), 7), SessionId::from_parts(0, 7), "before 1970 reads as 0");
}
