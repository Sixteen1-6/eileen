//! The private bus's `dbus-daemon`: a supervised child, as every child is (BUILD.md section 2.1,
//! rule 1), held by a named thread of its own.
//!
//! `eileen_supervisor::spawn` needs a tokio runtime with I/O that keeps running, since it
//! forwards the child's stderr and tells when it has exited. A test may have no runtime, block
//! the one it has, or pause its time, so the daemon's thread runs one that no test sees.
//!
//! The daemon leads a session and a process group of its own, not the test's. A program the bus
//! starts is in that group, so the drop of the bus kills it with the daemon; one that has left the
//! group dies only where the supervisor's kill of any child reaches so far. A test process that is
//! killed takes the daemon with it, by the supervisor's parent-death signal, which follows the
//! supervisor's own fork thread and never the thread that started the bus. It takes no program
//! the bus started, and nor does nextest, which kills the test's own group.

use std::convert::Infallible;
use std::path::Path;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_supervisor::{Child, ChildClass, ChildSpec};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::sync::oneshot;
use tokio::time::timeout;

/// The thread's name, as dumps show it.
const THREAD: &str = "private-bus";
/// How long the daemon may take to print its address, and to end once killed: long, for a loaded
/// machine, but short of the 30 s at which nextest ends a test, so that one fails with the reason.
const WITHIN: Duration = Duration::from_secs(20);

/// A running daemon, killed and reaped when this drops.
#[derive(Debug)]
pub(super) struct Daemon {
    /// Its process ID, which stays its own until this drops: nothing reaps it before.
    pub(super) id: u32,
    /// The address it listens at.
    pub(super) address: String,
    _thread: Holder,
}

/// What the thread tells once: the daemon's process ID and its address, or why there is none.
type Started = Result<(u32, String), String>;

impl Daemon {
    /// Starts `dbus-daemon` with the configuration `config`. Panics when it is missing or gives
    /// no address.
    pub(super) fn start(config: &Path) -> Self {
        let spec = ChildSpec::new("dbus-daemon", "dbus-daemon")
            .args([format!("--config-file={}", config.display())])
            .args(["--nofork", "--print-address=1"])
            .class(ChildClass::Tool);
        Self::start_as(spec, WITHIN)
    }

    /// Starts `spec`, whose first line of output, due `within` this long, is its address.
    fn start_as(spec: ChildSpec, within: Duration) -> Self {
        let (tell, told) = sync_channel(1);
        let (stop, stopped) = oneshot::channel();
        let thread =
            eileen_stdx::thread::spawn_named(THREAD, move || hold(&spec, within, &tell, stopped))
                .expect("a thread for the private bus's daemon");
        // Held before anything else can panic, so the daemon never outlives the test.
        let held = Holder { stop: Some(stop), thread: Some(thread) };
        let started: Started = told.recv().expect("the private bus's thread answers");
        let (id, address) = started.expect("a private bus");
        Self { id, address, _thread: held }
    }
}

/// The thread that holds the daemon. Dropping it ends both, and waits for them.
#[derive(Debug)]
struct Holder {
    /// Dropped to have the thread kill and reap the daemon; nothing is ever sent.
    stop: Option<oneshot::Sender<Infallible>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Holder {
    fn drop(&mut self) {
        drop(self.stop.take());
        let ended = self.thread.take().map(JoinHandle::join);
        // Not while a panic unwinds: a second one would abort the process.
        if !std::thread::panicking() {
            assert!(!matches!(ended, Some(Err(_))), "the private bus's daemon did not end");
        }
    }
}

/// The thread's work: starts the daemon, tells `tell` of it, and holds it until `stopped`'s
/// sender drops. The daemon is killed however this ends.
fn hold(
    spec: &ChildSpec,
    within: Duration,
    tell: &SyncSender<Started>,
    stopped: oneshot::Receiver<Infallible>,
) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime for the private bus's daemon");
    runtime.block_on(async {
        let mut child = match start(spec, within).await {
            Ok((child, started)) => {
                let _ignored = tell.send(Ok(started));
                child
            }
            Err(why) => {
                let _ignored = tell.send(Err(why));
                return;
            }
        };
        let _dropped = stopped.await;
        // Best effort: the daemon may already be gone.
        let _ignored = child.start_kill();
        let ended = timeout(within, child.wait()).await;
        assert!(matches!(ended, Ok(Ok(_))), "the killed daemon is reaped: {ended:?}");
    });
}

/// Starts `spec` and reads the address it prints, waiting at most `within` for it.
async fn start(spec: &ChildSpec, within: Duration) -> Result<(Child, (u32, String)), String> {
    let mut child = eileen_supervisor::spawn(spec).map_err(|error| {
        format!("the D-Bus tests need dbus-daemon, from the dbus package: {error}")
    })?;
    // Closed at once, so a read of it ends, as one of the null device does.
    drop(child.take_stdin());
    let id = child.id().ok_or("dbus-daemon has no process ID")?;
    let stdout = child.take_stdout().ok_or("dbus-daemon's output is not piped")?;
    let mut line = String::new();
    timeout(within, BufReader::new(stdout).read_line(&mut line))
        .await
        .map_err(|_late| format!("dbus-daemon printed no address within {within:?}"))?
        .map_err(|error| format!("dbus-daemon's address: {error}"))?;
    match line.trim() {
        "" => Err("dbus-daemon printed no address".to_owned()),
        address => Ok((child, (id, address.to_owned()))),
    }
}

/// The daemon's life, watched through pidfds, each of which names one process for good. One test
/// has this test binary run itself again as a helper that starts a bus, and kills it.
#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Read as _;
    use std::os::fd::OwnedFd;
    use std::panic::catch_unwind;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use eileen_supervisor::ChildSpec;
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::fs::{CWD, Mode, mkfifoat};
    use rustix::process::{
        Pid, PidfdFlags, Signal, getpgid, getsid, kill_process, pidfd_open, pidfd_send_signal,
    };
    use tokio::io::{AsyncBufReadExt as _, BufReader};
    use zbus::message::Flags;

    use super::super::{PrivateBus, TempDir, round_trip};
    use super::Daemon;

    /// The longest a test waits for a kill to land, in seconds.
    const KILL_LANDS: i64 = 10;
    /// Set for the helper, to what it does.
    const HELPER: &str = "EILEEN_PRIVATE_BUS_HELPER";

    fn pid(id: u32) -> Pid {
        Pid::from_raw(i32::try_from(id).unwrap()).unwrap()
    }

    /// A process the test may not have started itself, killed when this drops, so that a failing
    /// test leaves nothing running. Sending to a process that has ended does nothing.
    struct Watched(OwnedFd);

    impl Watched {
        fn open(id: u32) -> Self {
            Self(pidfd_open(pid(id), PidfdFlags::empty()).unwrap())
        }

        /// Whether it ends within [`KILL_LANDS`]: a pidfd turns readable once its process exits.
        fn ends(&self) -> bool {
            let within = Timespec { tv_sec: KILL_LANDS, tv_nsec: 0 };
            poll(&mut [PollFd::new(&self.0, PollFlags::IN)], Some(&within)).unwrap() == 1
        }
    }

    impl Drop for Watched {
        fn drop(&mut self) {
            let _ignored = pidfd_send_signal(&self.0, Signal::KILL);
        }
    }

    #[test]
    fn the_daemon_leads_a_session_of_its_own_as_every_supervised_child() {
        let bus = PrivateBus::start();
        let daemon = pid(bus.daemon_id());
        assert_eq!(getsid(Some(daemon)), Ok(daemon), "it leads a session");
        assert_eq!(getpgid(Some(daemon)), Ok(daemon), "and a process group");
        assert_ne!(getsid(None), Ok(daemon), "which are not the test's");
    }

    #[test]
    fn a_panicking_test_ends_its_daemon_and_removes_its_folder() {
        let (tell, told) = std::sync::mpsc::sync_channel(1);
        let panicked = catch_unwind(move || {
            let bus = PrivateBus::start();
            let proc = PathBuf::from(format!("/proc/{}", bus.daemon_id()));
            tell.send((proc.exists(), proc, bus.dir().to_owned())).unwrap();
            panic!("the test fails on purpose");
        });
        assert!(panicked.is_err(), "it panicked");
        let (ran, proc, dir) = told.recv().unwrap();
        assert!(ran, "the daemon ran");
        assert!(!proc.exists(), "the daemon is killed and reaped");
        assert!(!dir.exists(), "its folder is removed");
    }

    /// The parent-death signal comes when the thread that forked a child ends, so a daemon forked
    /// on the thread that started its bus would die with it.
    #[tokio::test]
    async fn a_bus_outlives_the_thread_that_started_it() {
        let started = eileen_stdx::thread::spawn_named("short-lived", || {
            let thread = std::fs::read_link("/proc/thread-self").unwrap();
            (PrivateBus::start(), Path::new("/proc").join(thread))
        });
        let (bus, thread) = started.unwrap().join().unwrap();
        // The join returns before the kernel is done with the thread. It has sent every
        // parent-death signal by the time the thread leaves `/proc`.
        while thread.exists() {
            std::thread::yield_now();
        }
        let client = bus.connect().await;
        round_trip(&client, None).await;
    }

    /// What the test below runs as another process: a test process that starts a bus and tells
    /// of its daemon, and is killed while it reads its stdin. Without its variable it does nothing.
    #[test]
    fn helper_entry() {
        if std::env::var_os(HELPER).is_none() {
            return;
        }
        let bus = PrivateBus::start();
        println!("\ndaemon {} {}", bus.daemon_id(), bus.dir().display());
        let _ignored = std::io::stdin().read(&mut [0]);
    }

    #[tokio::test]
    async fn the_daemon_dies_with_a_test_process_that_is_killed() {
        let spec = ChildSpec::new("test.helper", std::env::current_exe().unwrap())
            .args(["testing::daemon::tests::helper_entry", "--exact", "--nocapture", "--quiet"])
            .envs([(HELPER, "1")]);
        let mut helper = eileen_supervisor::spawn(&spec).unwrap();
        let _stdin = helper.take_stdin().unwrap();
        let mut said = BufReader::new(helper.take_stdout().unwrap()).lines();
        let (daemon, _folder) = loop {
            let line = said.next_line().await.unwrap().expect("the helper tells of its daemon");
            if let Some(told) = line.strip_prefix("daemon ") {
                let (id, folder) = told.split_once(' ').unwrap();
                // Nothing in the killed helper runs, so the test removes its folder.
                break (Watched::open(id.parse().unwrap()), TempDir(PathBuf::from(folder)));
            }
        };
        // The helper alone, not through the supervisor, whose kill may reach what is below it.
        kill_process(pid(helper.id().unwrap()), Signal::KILL).unwrap();
        assert!(daemon.ends(), "the parent-death signal killed the daemon");
    }

    #[tokio::test]
    async fn a_program_the_bus_started_dies_with_the_bus() {
        const NAME: &str = "org.eileen.Started";
        let folder = TempDir::new();
        let fifo = folder.path().join("started");
        mkfifoat(CWD, &fifo, Mode::RUSR | Mode::WUSR).unwrap();
        // It tells its process ID, which `exec` keeps, and then stays for longer than the test
        // waits, but not for long should the test be killed.
        let command = format!("/bin/sh -c \"echo $$ > '{}'; exec sleep 60\"", fifo.display());
        let bus = PrivateBus::start_activating(NAME, &command);
        let client = bus.connect().await;
        let call = zbus::Message::method_call("/", "Start")
            .destination(NAME)
            .with_flags(Flags::NO_REPLY_EXPECTED)
            .build(&())
            .unwrap();
        client.send(&call).await.unwrap();
        let mut id = String::new();
        File::open(&fifo).unwrap().read_to_string(&mut id).unwrap();
        let program = Watched::open(id.trim().parse().unwrap());
        drop(bus);
        assert!(program.ends(), "it was killed with the daemon's process group");
    }

    #[test]
    fn a_bus_that_cannot_start_fails_its_test_with_the_reason() {
        let fails = |program: &str, argument: &str, within| {
            let spec = ChildSpec::new("dbus-daemon", program).args([argument]);
            let panic = catch_unwind(|| Daemon::start_as(spec, within)).unwrap_err();
            *panic.downcast::<String>().unwrap()
        };
        let missing = fails("/nonexistent/dbus-daemon", "", super::WITHIN);
        assert!(missing.contains("need dbus-daemon, from the dbus package"), "{missing}");
        let ended = fails("/bin/true", "", super::WITHIN);
        assert!(ended.contains("printed no address\""), "{ended}");
        // In real time: the thread's clock is its own, which no test pauses.
        let silent = fails("/bin/sleep", "600", Duration::from_millis(100));
        assert!(silent.contains("printed no address within 100ms"), "{silent}");
    }
}
