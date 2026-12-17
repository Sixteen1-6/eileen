//! The display changes `MachineProbe::watch` reports, through `LinuxMachineProbe` on a bridge to
//! the private bus, where the fake power daemons of the `upower` module serve its power half,
//! over the `intel-hybrid-laptop` fixture's tree, whose connectors the test plugs in and out. No
//! test can make the kernel announce a monitor, so the probe hears its uevents on sockets the
//! test gives (`LinuxMachineProbe::hearing_uevents_from`), each one end of a socket pair whose
//! other end the test's [`Kernel`] sends on, as the kernel sends to every uevent socket. The
//! bridge runs in real time on its own thread, so each wait for a change the test caused is at
//! most `WAIT`, and none waits for a change not to come.

use std::io;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use eileen_dbus_linux::Bridge;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_platform::{Deadline, MachineChange, MachineProbe};
use eileen_shell_linux::{LinuxMachineProbe, SysRoot};
use rustix::net::{AddressFamily, SendFlags, SocketFlags, SocketType};

use crate::machine_probe::{Daemons, data_dir};
use crate::tree;

/// A deadline no read of a fixture tree comes near.
const LONG: Deadline = Deadline::after(Duration::from_secs(30));
/// How long a test waits for a change it caused, far longer than one takes.
const WAIT: Duration = Duration::from_secs(10);
/// The laptop's connector the tests plug a monitor into, disconnected in the fixture.
pub(super) const PORT: &str = "card1-DP-1";

/// The test's kernel: it sends a uevent to every socket it gave a watch, as the kernel sends one
/// to every socket on its uevent group.
#[derive(Debug, Clone, Default)]
pub(super) struct Kernel {
    /// The test's end of each socket pair.
    ends: Arc<Mutex<Vec<OwnedFd>>>,
}

impl Kernel {
    /// What the probe opens a socket with: one end of a new socket pair that keeps each message
    /// whole, whose other end this keeps.
    pub(super) fn open(&self) -> impl Fn() -> io::Result<OwnedFd> + Send + Sync + 'static {
        let ends = Arc::clone(&self.ends);
        move || {
            let (kind, flags) = (SocketType::SEQPACKET, SocketFlags::CLOEXEC);
            let (ours, theirs) = rustix::net::socketpair(AddressFamily::UNIX, kind, flags, None)?;
            ends.lock().unwrap().push(ours);
            Ok(theirs)
        }
    }

    /// Announces that a monitor on the laptop's card was plugged in or out, as i915 does.
    pub(super) fn hotplug(&self) {
        let message = b"change@/devices/pci0000:00/0000:00:02.0/drm/card1\0ACTION=change\0\
            DEVPATH=/devices/pci0000:00/0000:00:02.0/drm/card1\0SUBSYSTEM=drm\0HOTPLUG=1\0\
            DEVNAME=dri/card1\0DEVTYPE=drm_minor\0SEQNUM=5122\0MAJOR=226\0MINOR=1\0";
        for end in self.ends.lock().unwrap().iter() {
            // A dropped watch's socket has closed.
            let _ignored = rustix::net::send(end, message, SendFlags::NOSIGNAL);
        }
    }
}

/// Writes the status of the tree's connector `name`: `connected` or `disconnected`.
pub(super) fn set_status(root: &Path, name: &str, status: &str) {
    std::fs::write(root.join("sys/class/drm").join(name).join("status"), format!("{status}\n"))
        .unwrap();
}

#[test]
fn watch_reports_a_monitor_plugged_in_and_out_once_the_kernel_announces_it() {
    let root = tree::build("intel-hybrid-laptop", "displays_plugged");
    let bus = PrivateBus::start();
    let _daemons = Daemons::start(&bus);
    let kernel = Kernel::default();
    let probe = LinuxMachineProbe::new(SysRoot::at(&root), data_dir("displays_plugged"))
        .with_bridge(Bridge::on_private_bus(&bus).unwrap())
        .hearing_uevents_from(kernel.open());
    assert_eq!(probe.facts(LONG).unwrap().monitors, 1, "the built-in panel");
    let (heard, hear) = mpsc::sync_channel(8);
    let watch = probe
        .watch(Box::new(move |change| {
            let _ignored = heard.try_send(change);
        }))
        .unwrap();

    set_status(&root, PORT, "connected");
    kernel.hotplug();
    assert_eq!(hear.recv_timeout(WAIT), Ok(MachineChange::Displays), "a monitor plugged in");
    assert_eq!(probe.facts(LONG).unwrap().monitors, 2, "which the facts count too");
    set_status(&root, PORT, "disconnected");
    kernel.hotplug();
    assert_eq!(hear.recv_timeout(WAIT), Ok(MachineChange::Displays), "and out");
    assert_eq!(probe.facts(LONG).unwrap().monitors, 1, "the panel alone again");

    drop(watch);
    assert_eq!(
        hear.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "the bridge dropped the sink with the subscription"
    );
}

#[test]
fn a_uevent_socket_that_does_not_open_leaves_the_power_changes_and_is_logged_once() {
    let bus = PrivateBus::start();
    let daemons = Daemons::start(&bus);
    let probe = LinuxMachineProbe::new(SysRoot::system(), data_dir("displays_refused"))
        .with_bridge(Bridge::on_private_bus(&bus).unwrap())
        .hearing_uevents_from(|| Err(io::Error::from(io::ErrorKind::PermissionDenied)));
    let (heard, hear) = mpsc::sync_channel(8);
    let ((first, second), captured) = eileen_trace::test_support::capture(|| {
        let heard = heard.clone();
        let first = probe.watch(Box::new(move |change| {
            let _ignored = heard.try_send(change);
        }));
        (first, probe.watch(Box::new(|_change| {})))
    });
    let (_first, _second) = (first.unwrap(), second.unwrap());
    let logged: Vec<_> = captured
        .events
        .iter()
        .filter(|event| event.fields["message"].as_str().is_some_and(|m| m.contains("display")))
        .collect();
    assert_eq!(logged.len(), 1, "once for both watches: {logged:?}");
    let reason = logged[0].fields["reason"].as_str().unwrap();
    assert!(reason.contains("permission denied"), "with the reason: {reason}");

    daemons.set_on_battery(true);
    assert_eq!(hear.recv_timeout(WAIT), Ok(MachineChange::PowerSource), "the power changes stay");
}
