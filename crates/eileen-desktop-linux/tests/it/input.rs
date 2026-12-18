//! `Input` on Linux: `LinuxInput` on two private buses, against a fake GNOME idle
//! monitor, and the methods this phase answers `Unavailable`. The test's thread calls the adapter
//! as the desktop process does, blocking; the fake runs on a runtime of its own, whose workers
//! serve it meanwhile. The bridge waits for its answer on the caller's thread in real time, where
//! tokio's paused time does not reach, so the case that passes a deadline gives a short one.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use eileen_contracts::desktop::Point;
use eileen_dbus_linux::Bridge;
use eileen_dbus_linux::testing::{PrivateBus, serve};
use eileen_desktop_linux::LinuxInput;
use eileen_platform::{Deadline, ForegroundGuard, Input, InputEvent, PlatformError, RestoreToken};

/// The idle monitor's bus name, which is also its interface's.
const MONITOR: &str = "org.gnome.Mutter.IdleMonitor";
/// The core monitor, which counts every device's input.
const CORE: &str = "/org/gnome/Mutter/IdleMonitor/Core";

/// The deadline of a call whose monitor never answers: it passes whatever its length, and a
/// short one keeps the test short.
const SHORT: Deadline = Deadline::after(Duration::from_millis(100));

/// What the fake's `GetIdletime` does.
#[derive(Debug, Clone, Copy)]
enum Answer {
    /// Answers the idle time the test last set.
    Idle,
    /// Never answers.
    Silent,
    /// Refuses the caller, as a GNOME Shell that keeps the monitor to the callers it allows would.
    Denied,
}

/// A fake core monitor: `GetIdletime` answers the idle time the test sets, in milliseconds, never
/// answers, or refuses.
struct FakeMonitor {
    answer: Answer,
    idle_ms: Arc<AtomicU64>,
}

#[zbus::interface(name = "org.gnome.Mutter.IdleMonitor")]
impl FakeMonitor {
    async fn get_idletime(&self) -> zbus::fdo::Result<u64> {
        match self.answer {
            Answer::Idle => Ok(self.idle_ms.load(Ordering::SeqCst)),
            Answer::Silent => std::future::pending().await,
            Answer::Denied => {
                Err(zbus::fdo::Error::AccessDenied("not an allowed caller".to_owned()))
            }
        }
    }
}

/// The fake monitor, on a multi-thread runtime of its own, and the idle time it answers.
struct Monitor {
    runtime: tokio::runtime::Runtime,
    service: Option<zbus::Connection>,
    idle_ms: Arc<AtomicU64>,
}

impl Monitor {
    /// Serves a fake core monitor that answers as `answer` says, under the monitor's name.
    fn serve(bus: &PrivateBus, answer: Answer) -> Self {
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
        let runtime = runtime.unwrap();
        let idle_ms = Arc::new(AtomicU64::new(0));
        let fake = FakeMonitor { answer, idle_ms: Arc::clone(&idle_ms) };
        let service = runtime.block_on(serve(bus, MONITOR, CORE, fake));
        Self { runtime, service: Some(service), idle_ms }
    }

    /// Makes the monitor answer `idle_ms` from now on.
    fn set(&self, idle_ms: u64) {
        self.idle_ms.store(idle_ms, Ordering::SeqCst);
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // The connection ends inside its runtime's context, a panicking test's included.
        let _context = self.runtime.enter();
        self.service = None;
    }
}

/// A session bus and a system bus of their own, as on a desktop: only the session bus can serve
/// the monitor, so a call that asked the system bus would find none.
struct Buses {
    session: PrivateBus,
    system: PrivateBus,
}

impl Buses {
    fn start() -> Self {
        Self { session: PrivateBus::start(), system: PrivateBus::start() }
    }

    /// A bridge whose session bus and system bus are these.
    fn bridge(&self) -> Bridge {
        Bridge::on_addresses(self.session.address(), self.system.address()).unwrap()
    }

    /// `LinuxInput` on a bridge to these buses, waiting the default deadline.
    fn input(&self) -> LinuxInput {
        LinuxInput::new(self.bridge())
    }
}

#[test]
fn the_idle_time_is_the_monitors() {
    let buses = Buses::start();
    let monitor = Monitor::serve(&buses.session, Answer::Idle);
    let input = buses.input();
    monitor.set(1_234);
    assert_eq!(input.user_idle_ms(), Ok(1_234), "the core monitor's idle time");
    monitor.set(56_789);
    assert_eq!(input.user_idle_ms(), Ok(56_789), "asked afresh on every call");
}

#[test]
fn an_idle_time_past_u32_max_saturates() {
    let buses = Buses::start();
    let monitor = Monitor::serve(&buses.session, Answer::Idle);
    let input = buses.input();
    monitor.set(u64::from(u32::MAX));
    assert_eq!(input.user_idle_ms(), Ok(u32::MAX), "the largest that fits is kept");
    monitor.set(u64::from(u32::MAX) + 1);
    assert_eq!(input.user_idle_ms(), Ok(u32::MAX), "one past it saturates");
    monitor.set(u64::MAX);
    assert_eq!(input.user_idle_ms(), Ok(u32::MAX), "and so does the most a u64 holds");
}

#[test]
fn without_gnomes_idle_monitor_the_idle_time_is_unavailable() {
    // As on KDE Plasma, wlroots compositors and weston: nothing owns the monitor's name.
    let buses = Buses::start();
    let input = buses.input();
    assert_eq!(
        input.user_idle_ms(),
        Err(PlatformError::Unavailable { what: "GNOME's idle monitor" }),
        "an error that names the monitor"
    );
}

#[test]
fn a_monitor_that_refuses_the_caller_is_refused() {
    let buses = Buses::start();
    let _monitor = Monitor::serve(&buses.session, Answer::Denied);
    let input = buses.input();
    assert_eq!(
        input.user_idle_ms(),
        Err(PlatformError::Refused { what: "GNOME's idle monitor", reason: "not authorized" }),
        "the monitor's own AccessDenied, not an idle time it cannot read"
    );
}

#[test]
fn a_monitor_that_never_answers_passes_the_deadline() {
    let buses = Buses::start();
    let _monitor = Monitor::serve(&buses.session, Answer::Silent);
    let input = LinuxInput::new_within(buses.bridge(), SHORT);
    assert_eq!(
        input.user_idle_ms(),
        Err(PlatformError::DeadlineExceeded { call: "user idle time" }),
        "the bridge's deadline ends the wait, long before the session bus's method timeout"
    );
}

#[test]
fn the_foreground_and_synthetic_input_are_unavailable() {
    // No call reaches a bus: the bridge connects nothing until a job asks for one.
    let buses = Buses::start();
    let input = buses.input();
    assert_eq!(
        input.take_foreground(7),
        Err(PlatformError::Unavailable { what: "taking the foreground" }),
    );
    let guard = ForegroundGuard { hwnd: 7, stop_on_physical_input: true };
    assert_eq!(
        input.send(7, &[InputEvent::Char('a')], guard),
        Err(PlatformError::Unavailable { what: "synthetic input" }),
    );
    let token = RestoreToken { previous_foreground: Some(3), cursor: Some(Point { x: 1, y: 2 }) };
    assert_eq!(
        input.restore(token, true),
        Err(PlatformError::Unavailable { what: "restoring the foreground" }),
    );
}
