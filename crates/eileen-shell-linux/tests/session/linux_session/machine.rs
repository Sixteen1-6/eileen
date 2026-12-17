//! `MachineProbe` through `LinuxMachineProbe` on the runner's own machine and the session's real
//! power daemons.
//!
//! - The facts are timed against BUILD.md section 2.16's budget of 200 ms, on the trait's call as
//!   the runtime makes it at every start: the first in the process, its thread included. The
//!   runner is a virtual machine on the hosted `ubuntu-26.04` image, not the real Ubuntu desktop
//!   WP10's acceptance 1 names, so a pass shows the probe's reads fit the budget there, and a
//!   real desktop is still to measure. The time goes to the test's output and, in CI, to the
//!   run's summary.
//! - `watch` follows `UPower` and power-profiles-daemon through a bridge to the real system bus,
//!   as the core will, while the test switches the profile to `power-saver` and back; and it
//!   opens the kernel's uevent socket, whose display changes count the connectors that
//!   `/sys/class/drm` says are connected, as the facts do. The lane cannot plug a monitor in.

use std::io::Write as _;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use eileen_dbus_linux::Bridge;
use eileen_platform::{Deadline, MachineChange, MachineProbe};
use eileen_shell_linux::LinuxMachineProbe;
use eileen_stdx::clock::{Clock as _, system};

use super::{ProfileBack, Session, active_profile, set_profile};

/// BUILD.md section 2.16: reading the machine's facts takes under 200 ms.
const BUDGET: Duration = Duration::from_millis(200);
/// The deadline of the timed read: far past the budget, so a slow read is timed, not cut short.
const DEADLINE: Deadline = Deadline::after(Duration::from_secs(5));
/// The profile that is battery saver.
const POWER_SAVER: &str = "power-saver";

/// A probe of the runner's machine. Its data folder does not exist, so the volume is measured at
/// its nearest existing parent, on the disk the runner builds on.
fn probe() -> LinuxMachineProbe {
    let data_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("session").join("eileen");
    LinuxMachineProbe::system(data_dir)
}

/// Appends `line` to the run's summary when CI names one (`.github/linux-desktop/session.sh`
/// passes `GITHUB_STEP_SUMMARY` into the session), so a passing run keeps its time too.
fn summary(line: &str) {
    let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") else {
        return;
    };
    let file = std::fs::OpenOptions::new().append(true).open(path);
    let _ignored = file.and_then(|mut file| writeln!(file, "\n{line}"));
}

#[test]
fn the_machine_facts_are_read_within_200_ms() {
    let probe = probe();
    let clock = system();
    let start = clock.mono();
    let facts = probe.facts(DEADLINE);
    let took = Duration::from_nanos(clock.mono().0.saturating_sub(start.0));
    let line = format!(
        "MachineProbe::facts read this machine in {} us, against a budget of {} ms",
        took.as_micros(),
        BUDGET.as_millis()
    );
    println!("{line}");
    summary(&line);
    let facts = facts.unwrap();
    assert!(took < BUDGET, "{line}; degraded: {:?}", facts.degraded);
}

#[test]
fn watch_reports_battery_saver_as_the_profile_switches() {
    let session = Session::new();
    let back = ProfileBack::new(&session);
    let system = session.system();
    let probe = probe().with_bridge(Bridge::start().unwrap());
    let (heard, hear) = mpsc::sync_channel(8);
    let watch = probe
        .watch(Box::new(move |change| {
            let _ignored = heard.try_send(change);
        }))
        .unwrap();
    let found = session.block_on(active_profile(system)).unwrap();
    assert_ne!(found, POWER_SAVER, "battery saver starts off");

    session.block_on(set_profile(system, POWER_SAVER)).unwrap();
    back.arm(&found);
    assert_eq!(hear.recv(), Ok(MachineChange::BatterySaver), "battery saver on");
    session.block_on(set_profile(system, &found)).unwrap();
    back.disarm();
    assert_eq!(hear.recv(), Ok(MachineChange::BatterySaver), "and off again");
    drop(watch);
}

/// How many of the DRM connectors under `/sys/class/drm` (`card<N>-<port>`) read `connected`,
/// as the test reads them itself.
fn connected_connectors() -> usize {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else { return 0 };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_str().is_some_and(|name| name.contains('-')))
        .filter(|entry| {
            let status = std::fs::read_to_string(entry.path().join("status"));
            status.is_ok_and(|status| status.trim() == "connected")
        })
        .count()
}

#[test]
fn watch_opens_the_kernels_uevent_socket_and_counts_the_connected_connectors() {
    let probe = probe().with_bridge(Bridge::start().unwrap());
    let (watch, captured) =
        eileen_trace::test_support::capture(|| probe.watch(Box::new(|_change| {})));
    let watch = watch.unwrap();
    let refused: Vec<_> = captured
        .events
        .iter()
        .filter(|event| event.fields["message"].as_str().is_some_and(|m| m.contains("display")))
        .collect();
    assert!(refused.is_empty(), "the kernel's uevent socket opened: {refused:?}");
    let monitors = probe.facts(DEADLINE).unwrap().monitors;
    let line = format!(
        "{monitors} monitors counted; /sys/class/drm lists {} connected",
        connected_connectors()
    );
    println!("{line}");
    assert_eq!(usize::from(monitors), connected_connectors(), "{line}");
    drop(watch);
}
