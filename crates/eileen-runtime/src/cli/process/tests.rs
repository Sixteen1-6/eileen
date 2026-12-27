//! How a process that starts others stops, what its work ends with, and the session id it mints.

use std::future::{Future, pending, ready};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use eileen_contracts::core_io::EffectFamily;
use eileen_contracts::ids::{MonoTime, SessionId, WallTime};
use eileen_contracts::ports::ShutdownSignal;
use eileen_rt::task::{spawn, spawn_blocking};
use eileen_stdx::clock::Clock;
use eileen_supervisor::ipc::IpcError;
use eileen_supervisor::qos::is_opted_out;
use eileen_trace::names;
#[cfg(unix)]
use eileen_trace::test_support::{Captured, capture};
use tokio::sync::Semaphore;
#[cfg(unix)]
use tokio::time::error::Elapsed;
use tokio::time::timeout;

#[cfg(target_os = "linux")]
use super::ignored_in;
use super::{Process, mint_session, until_stopped};
#[cfg(unix)]
use super::{Stop, stop_asked};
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
/// (SIGHUP) would. Each test has a process of its own, so no other test's listener can hear it.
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

/// A data folder of a test's own, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        // Each test has a process of its own.
        let folder = std::env::temp_dir().join(format!("e-process-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// Every line the process logged there.
    fn logged(&self) -> String {
        let files = std::fs::read_dir(self.0.join("logs")).unwrap();
        files.map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap()).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _best_effort = std::fs::remove_dir_all(&self.0);
    }
}

/// Listens for each stop signal, as above, so that none is ignored while this is held.
#[cfg(unix)]
fn heeded() -> impl Sized {
    use tokio::signal::unix::{SignalKind, signal};

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let listeners = runtime.block_on(async {
        [SignalKind::interrupt(), SignalKind::terminate(), SignalKind::hangup()]
            .map(|kind| signal(kind).unwrap())
    });
    (listeners, runtime)
}

/// Real signals again, and all of a process: one that comes while its parts are made is heard once
/// the work runs, and once the work stops only a second Ctrl+C drops it.
#[cfg(unix)]
#[test]
fn a_signal_while_its_parts_are_made_stops_the_work_once_it_runs() {
    use rustix::process::Signal;
    use tokio::signal::unix::{SignalKind, signal};

    let _heeded = heeded();
    let folder = Folder::new();
    let mut outlived = false;
    let goes_on = &mut outlived;
    let done = Process::scope(&folder.0, |process| {
        process.block_on(async {
            let mut terminate = signal(SignalKind::terminate()).unwrap();
            send(Signal::TERM);
            // Delivered by now, so nobody who listens from the run's start on hears it.
            terminate.recv().await;
        });
        process.run("the work", |shutdown| async move {
            timeout(HANG, ShutdownSignal::wait(&shutdown)).await.expect("the first was heard");
            let mut hangup = signal(SignalKind::hangup()).unwrap();
            send(Signal::HUP);
            hangup.recv().await;
            // The process has heard it too, and gets its turn now.
            tokio::task::yield_now().await;
            *goes_on = true;
            send(Signal::INT);
            pending::<Result<(), CliError>>().await
        })
    });
    assert_eq!(done, Ok(()), "the second Ctrl+C drops work that will not end");
    assert!(outlived, "SIGHUP leaves work that is stopping to end by itself");
}

/// What the first run did not need of its listening is not what the second one goes by.
#[cfg(unix)]
#[test]
fn any_stop_signal_stops_a_second_run_too() {
    let _heeded = heeded();
    let folder = Folder::new();
    let done = Process::scope(&folder.0, |process| {
        process.run("the first", |_shutdown| ready(Ok::<(), CliError>(())))?;
        process.run("the second", |shutdown| async move {
            send(rustix::process::Signal::TERM);
            ShutdownSignal::wait(&shutdown).await;
            Ok::<(), CliError>(())
        })
    });
    assert_eq!(done, Ok(()));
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

#[test]
fn work_that_panics_fails_and_what_is_left_to_do_is_still_done() {
    let folder = Folder::new();
    let done = Process::scope(&folder.0, |process| {
        let session = process.enter(|root| {
            assert_eq!(root.data_dir, folder.0, "its parts are made for its own folder");
            tokio::runtime::Handle::try_current().expect("they can bind ports and pipes");
            root.session
        });
        let ran = process.run("the work", |_shutdown| async {
            panic!("as a part of it may");
            #[expect(unreachable_code, reason = "gives the block its type")]
            Ok::<(), CliError>(())
        });
        assert_eq!(process.block_on(ready(session)), session, "the runtime still runs");
        ran
    });
    assert_eq!(done, Err(CliError::Stopped("the work panicked".to_owned())));
    assert!(folder.0.join("logs").is_dir(), "its logs are in its folder");
}

/// A thread cannot be told to stop. One that ends soon after the work still logs how, and one that
/// never ends holds the process up for [`super::RUNTIME_STOP_WITHIN`] and no longer.
#[test]
fn a_thread_has_a_moment_to_end_after_the_work_and_to_say_so() {
    let folder = Folder::new();
    let (never, waits) = mpsc::channel::<()>();
    let done = Process::scope(&folder.0, |process| {
        process.run("the work", |_shutdown| async move {
            let begun = Arc::new(Semaphore::new(0));
            let (held, let_go) = mpsc::channel::<()>();
            // Ends with the runtime, and lets go of `held` then.
            drop(spawn("test.held", async move {
                let _held = held;
                pending::<()>().await;
            }));
            for (name, ends) in [("test.soon", let_go), ("test.never", waits)] {
                let begun = Arc::clone(&begun);
                drop(spawn_blocking(name, move || {
                    begun.add_permits(1);
                    let _none = ends.recv();
                    tracing::info!(name: names::SIGNAL_RECEIVED, signal = name);
                }));
            }
            drop(begun.acquire_many(2).await.unwrap());
            Ok::<(), CliError>(())
        })
    });
    assert_eq!(done, Ok(()));
    let logged = folder.logged();
    assert!(logged.contains("test.soon") && !logged.contains("test.never"), "{logged}");
    drop(never);
}

/// Windows slows a process in the background down until it opts out, which made speech ten times
/// slower.
#[test]
fn a_process_is_not_slowed_down_while_it_works() {
    let folder = Folder::new();
    let during =
        Process::scope(&folder.0, |_process| Ok::<_, CliError>(is_opted_out(std::process::id())));
    assert_eq!(during, Ok(Ok(true)));
}

/// macOS gives a program 256, too few for all that its servers and its children may take.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_process_lets_itself_have_enough_files_open() {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

    let folder = Folder::new();
    let before = getrlimit(Resource::Nofile);
    setrlimit(Resource::Nofile, Rlimit { current: Some(256), ..before }).unwrap();
    let during = Process::scope(&folder.0, |_process| {
        Ok::<_, CliError>(getrlimit(Resource::Nofile).current)
    });
    let most = before.maximum.map_or(1024, |maximum| maximum.min(1024));
    assert_eq!(during, Ok(Some(most)));
}

/// Neither its own caller checks nor a later run's could tell what it starts without that.
#[test]
fn a_process_that_cannot_keep_track_of_what_it_starts_does_no_work() {
    let folder = Folder::new();
    let mut worked = false;
    let ended = Process::until_ended(
        &folder.0,
        || Err(IpcError::Unsupported),
        |_process| {
            worked = true;
            Ok::<(), CliError>(())
        },
    );
    assert!(!worked, "the work can start the first child");
    assert!(matches!(ended, Err(CliError::Wiring(_))), "{ended:?}");
}
