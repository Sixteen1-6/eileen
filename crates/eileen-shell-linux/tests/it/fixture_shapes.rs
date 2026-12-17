//! WP0's three fixture machines, which `FakeMachineProbe` holds and WP1's plan tests read, as
//! shapes the Linux probe can express. Each has a tree, `tests/fixtures/wp0-<name>.tree`, that
//! describes a Linux PC with the same hardware, and the probe's reading of it is the fixture's
//! facts field for field, apart from what Linux gives in a form of its own or cannot read:
//!
//! - on every fixture, the OS and its build are Linux's (`ubuntu 26.04, kernel ...`, where
//!   Windows gives `26200.6899`), and each adapter's driver is the driver's name with the
//!   kernel's release (where Windows gives the driver's version); the fields
//!   `MachineProbe::facts` leaves to other components or to its caller are empty or 0, as the
//!   fake's own `facts` leaves them;
//! - on the owner's shape, Intel's integrated GPU and its NPU report no memory in sysfs, so both
//!   read 0 MB where `DXCore` gives the fixture's figures, and the GPU is named in `degraded`.
//!
//! The rest is the fixture's: the processor's name, vendor, core classes (two Intel hybrid
//! classes, or one), counts and features, the memory and commit limit, the adapters' names,
//! kinds and amdgpu's memory (an APU's carve-out and a discrete card's VRAM), the disk's space
//! and media, the power state and the monitor count.

use std::path::PathBuf;

use eileen_contracts::connectors::Platform;
use eileen_contracts::ids::{Personal, WallTime};
use eileen_contracts::machine::{AudioFacts, MachineFacts};
use eileen_platform::FixtureMachine;
use eileen_shell_linux::{LinuxMachineProbe, SysRoot, Volume};

use crate::tree;

/// The kernel release every tree gives.
const KERNEL: &str = "7.0.0-14-generic";

/// The probe's reading of the tree that describes `fixture` on Linux, with its data folder on
/// the disk's second partition (`nvme0n1p2`) and the fixture's free and total space, as a
/// fixture tree has no volume of its own to measure. The tree is built in a folder named for
/// `test` as well as the fixture, since nextest runs the two tests here at once and each
/// removes its folder before it builds the tree.
fn read(fixture: &FixtureMachine, test: &str) -> MachineFacts {
    let root =
        tree::build(&format!("wp0-{}", fixture.name), &format!("wp0_{}_{test}", fixture.name));
    let volume = Volume {
        at: Personal::new(PathBuf::from("/home/sam/.local/share/eileen")),
        major: 259,
        minor: 2,
        free_mb: fixture.facts.disk.data_free_mb,
        total_mb: fixture.facts.disk.data_total_mb,
    };
    LinuxMachineProbe::new(SysRoot::at(root), "/unused").facts_on(Ok(volume)).unwrap()
}

/// `fixture`'s facts as the Linux probe gives them: Linux's OS and build, the adapters' drivers
/// named by `drivers` in order, and the fields others or the caller fill left empty or 0.
fn on_linux(fixture: &FixtureMachine, drivers: &[&str]) -> MachineFacts {
    let mut facts = fixture.facts.clone();
    (facts.read_at, facts.probe_ms) = (WallTime(0), 0);
    facts.audio = AudioFacts::default();
    facts.execution_providers.clear();
    facts.os = Platform::Linux;
    facts.os_build = format!("ubuntu 26.04, kernel {KERNEL}");
    assert_eq!(facts.adapters.len(), drivers.len(), "{}: a driver for each adapter", fixture.name);
    for (adapter, driver) in facts.adapters.iter_mut().zip(drivers) {
        adapter.driver = format!("{driver}, kernel {KERNEL}");
    }
    facts
}

#[test]
fn each_fixture_machine_is_a_shape_the_linux_probe_expresses() {
    for fixture in FixtureMachine::all() {
        let expected = match fixture.name {
            "owners-shape" => {
                let mut facts = on_linux(&fixture, &["i915", "intel_vpu"]);
                for adapter in &mut facts.adapters {
                    (adapter.dedicated_mb, adapter.shared_mb) = (0, 0);
                }
                facts.degraded = vec![
                    "gpu 0000:00:02.0: the i915 driver does not report memory in sysfs".to_owned(),
                ];
                facts
            }
            "one-class-laptop" | "desktop" => on_linux(&fixture, &["amdgpu"]),
            other => panic!("the fixture machine {other} has no Linux tree in tests/fixtures"),
        };
        assert_eq!(read(&fixture, "shape"), expected, "{}", fixture.name);
    }
}

#[test]
fn the_plans_core_figures_read_the_same_on_linux() {
    for fixture in FixtureMachine::all() {
        let facts = read(&fixture, "core_figures");
        assert_eq!(
            facts.cpu.performance_cores(),
            fixture.facts.cpu.performance_cores(),
            "{}: the performance cores, which set the speech threads and the workers",
            fixture.name
        );
        assert_eq!(facts.memory_total_mb, fixture.facts.memory_total_mb, "{}", fixture.name);
        assert_eq!(facts.power, fixture.facts.power, "{}: the power state", fixture.name);
    }
}
