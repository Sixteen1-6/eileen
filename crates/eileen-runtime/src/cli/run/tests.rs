//! How `eileen run` stops, what it resumes, which flags it refuses, and the session id it mints.

use std::future::{Future, pending, ready};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use eileen_contracts::core_io::EffectFamily;
use eileen_contracts::ids::{MonoTime, SessionId, WallTime};
use eileen_contracts::ports::ShutdownSignal;
use eileen_contracts::record::CoreSnapshotV1;
use eileen_stdx::clock::{Clock, SystemClock};
use eileen_supervisor::ipc::Jobs;
use eileen_trace::Redactor;
use tokio::time::timeout;

use super::{Root, RunArgs, mint_session, not_built_flag, resumed, until_stopped};
use crate::cli::CliError;
use crate::driver::{RunError, Shutdown};

/// Gives `use_root` the root of a run whose session is `session`.
pub(super) fn with_root<T>(session: SessionId, use_root: impl FnOnce(&Root<'_>) -> T) -> T {
    let redactor = Arc::new(Redactor::new());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let jobs = Jobs::new();
    let root = Root {
        data_dir: Path::new("data"),
        session,
        redactor: &redactor,
        clock: &clock,
        jobs: &jobs,
    };
    use_root(&root)
}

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
    let ok = RunArgs {
        data_dir: Some(PathBuf::from("data")),
        audio_source: Some("wav:a.wav".into()),
        audio_sink: Some("capture:b.wav".into()),
        stub_speech: Some("said.txt".into()),
        stub_harness: Some("s.ndjson".into()),
        muted: true,
        no_hud: true,
        console: true,
        ..RunArgs::default()
    };
    assert_eq!(not_built_flag(&ok), Ok(()), "flags the run honours");
    let cases = [
        (RunArgs { replay_models: Some("models".into()), ..RunArgs::default() }, "--replay-models"),
        (RunArgs { test_harness: true, ..RunArgs::default() }, "--test-harness"),
    ];
    for (args, flag) in cases {
        let Err(CliError::NotBuilt { command }) = not_built_flag(&args) else {
            panic!("{flag} is refused");
        };
        assert_eq!(command, format!("eileen run {flag}"));
    }
}

#[test]
fn only_a_run_asked_to_start_muted_resumes_a_mute() {
    let muted = resumed(&RunArgs { muted: true, ..RunArgs::default() });
    assert_eq!(
        muted,
        Some(CoreSnapshotV1 { v: 1, muted: true, ..CoreSnapshotV1::default() }),
        "the mute and nothing else"
    );
    assert_eq!(resumed(&RunArgs::default()), None, "a normal run starts afresh");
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
