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
use eileen_supervisor::ipc::{IpcError, Jobs};
use eileen_trace::Redactor;
#[cfg(unix)]
use eileen_trace::names;
#[cfg(unix)]
use eileen_trace::test_support::{Captured, capture};
#[cfg(unix)]
use tokio::time::error::Elapsed;
use tokio::time::timeout;

#[cfg(target_os = "linux")]
use super::ignored_in;
use super::{Root, RunArgs, mint_session, not_built_flag, resumed, until_stopped};
#[cfg(unix)]
use super::{Stop, stop_asked};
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

/// Sends this process `signal`, as Ctrl+C (SIGINT), a log out (SIGTERM) or a closed terminal
/// (SIGHUP) would. Only one test sends any, so no other test's listener can hear it.
#[cfg(unix)]
fn send(signal: rustix::process::Signal) {
    rustix::process::kill_process(rustix::process::getpid(), signal).unwrap();
}

/// Real signals, so real time: the OS delivers them through tokio's I/O driver, and paused
/// time would reach the guard the moment the runtime waited on it. Each signal heard is a
/// `signal.received` that names it. The first of any kind stops the run. Then SIGTERM and
/// SIGHUP, which the OS often sends in a burst for one stop, leave it stopping, and only a
/// second Ctrl+C drops it.
#[cfg(unix)]
#[test]
fn sigterm_and_sighup_stop_the_run_as_ctrl_c_does() {
    use rustix::process::Signal;
    use tokio::signal::unix::{SignalKind, signal};

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    // Listening here first gives each signal a handler, so the run listens even where the
    // test's process started with one ignored, which `ignored` would otherwise respect.
    let _held = runtime.block_on(async {
        [SignalKind::interrupt(), SignalKind::terminate(), SignalKind::hangup()]
            .map(|kind| signal(kind).unwrap())
    });
    let signals = [(Signal::INT, "sigint"), (Signal::TERM, "sigterm"), (Signal::HUP, "sighup")];
    for (first, first_name) in signals {
        // The run sends each signal once it is polled, after `stop_asked` listened.
        let shutdown = Shutdown::new();
        let watched = shutdown.clone();
        let run = async move {
            send(first);
            ShutdownSignal::wait(&watched).await;
            Err(RunError::Panicked { component: "late" })
        };
        let (ended, captured) = capture(|| runtime.block_on(stopped(run, &shutdown)));
        let ended = ended.unwrap_or_else(|_| panic!("{first_name} was not heard"));
        assert_eq!(ended, Err(RunError::Panicked { component: "late" }), "the run's own end");
        assert!(shutdown.is_triggered(), "{first_name} triggers the shutdown");
        assert_eq!(received(&captured), [first_name]);

        // Each later signal is sent once the run's own listener heard the one before, so the
        // stop's listeners have heard it too.
        let shutdown = Shutdown::new();
        let watched = shutdown.clone();
        let run = async move {
            send(first);
            ShutdownSignal::wait(&watched).await;
            let mut terminate = signal(SignalKind::terminate()).unwrap();
            let mut hangup = signal(SignalKind::hangup()).unwrap();
            send(Signal::TERM);
            terminate.recv().await;
            send(Signal::HUP);
            hangup.recv().await;
            send(Signal::INT);
            pending::<Result<(), RunError>>().await
        };
        let (ended, captured) = capture(|| runtime.block_on(stopped(run, &shutdown)));
        let ended = ended.unwrap_or_else(|_| panic!("Ctrl+C after {first_name} was not heard"));
        assert_eq!(ended, Ok(()), "the second Ctrl+C drops a run that will not end");
        assert_eq!(
            received(&captured),
            [first_name, "sigterm", "sighup", "sigint"],
            "SIGTERM and SIGHUP leave a stopping run to the driver"
        );
    }
}

/// `run` until it is stopped as `eileen run` stops it, within the guard.
#[cfg(unix)]
async fn stopped<R>(run: R, shutdown: &Shutdown) -> Result<Result<(), RunError>, Elapsed>
where
    R: Future<Output = Result<(), RunError>>,
{
    let mut stops = [Stop::First].into_iter();
    let stop = move || stop_asked(stops.next().unwrap_or(Stop::Again));
    timeout(HANG, until_stopped(run, shutdown, stop)).await
}

/// `nohup` leaves SIGHUP ignored, and `/proc/self/status`'s `SigIgn` mask says so.
#[cfg(target_os = "linux")]
#[test]
fn a_signal_the_process_started_with_ignored_is_read_from_its_mask() {
    let status = "Name:\teileen\nSigBlk:\t0000000000000000\nSigIgn:\t0000000000000001\n";
    assert!(ignored_in(status, 1), "SIGHUP");
    assert!(!ignored_in(status, 2), "SIGINT");
    assert!(!ignored_in(status, 15), "SIGTERM");
    assert!(ignored_in("SigIgn:\t8000000000000000\n", 64), "the highest bit");
    assert!(!ignored_in(status, 0) && !ignored_in(status, 65), "no such signal");
    assert!(!ignored_in("SigIgn:\tnot a mask\n", 1), "a mask that does not read");
    assert!(!ignored_in("Name:\teileen\n", 1), "no mask");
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

/// Neither its own caller checks nor a later run's could tell what it starts without that.
#[test]
fn a_run_that_cannot_keep_track_of_what_it_starts_ends_before_its_wiring() {
    let data_dir = std::env::temp_dir().join(format!("e-run-track-{}", std::process::id()));
    let args = RunArgs { data_dir: Some(data_dir.clone()), ..RunArgs::default() };
    let mut wired = false;
    let ended = super::until_ended(
        &args,
        || Err(IpcError::Unsupported),
        |_args, _root| {
            wired = true;
            Err(CliError::NotBuilt { command: "what this test does not start" })
        },
    );
    let _best_effort = std::fs::remove_dir_all(data_dir);
    assert!(!wired, "the wiring can start the first child");
    assert!(matches!(ended, Err(CliError::Wiring(_))), "{ended:?}");
}

/// On macOS a run that has left no mark takes nobody from outside, and one that is over starts no
/// child. What each does is the supervisor's to test (`tests::jobs::macos::runs` there).
#[cfg(target_os = "macos")]
#[test]
fn a_run_leaves_its_mark_before_its_wiring_and_is_over_when_it_returns() {
    use eileen_supervisor::ipc::{Moment, Peer};

    let data_dir = std::env::temp_dir().join(format!("e-run-mark-{}", std::process::id()));
    let args = RunArgs { data_dir: Some(data_dir.clone()), ..RunArgs::default() };
    let refused = CliError::NotBuilt { command: "what this test does not start" };
    let ended = super::run(&args, |_args, root| {
        let parent = Peer::open(std::os::unix::process::parent_id(), Moment::now()).unwrap();
        let facts = parent.facts(root.jobs);
        // Another run may have started this test, for all this one can say. That is no failure.
        let unmarked = matches!(facts, Err(IpcError::Os { call: "openat" | "readdir", .. }));
        assert!(!unmarked, "the marks are read, and this run's is among them: {facts:?}");
        Err(refused.clone())
    });
    let _best_effort = std::fs::remove_dir_all(data_dir);
    assert_eq!(ended.unwrap_err(), refused);

    let runtime = eileen_rt::runtime::build("test", None, 1).unwrap();
    let late = eileen_supervisor::ChildSpec::new("test.late", "/usr/bin/true");
    let started = runtime.block_on(async { eileen_supervisor::spawn(&late).map(drop) });
    assert!(started.is_err(), "a child that starts now would be in no mark");
}
