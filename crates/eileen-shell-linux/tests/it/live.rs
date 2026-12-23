//! The probe and the machine id on the machine the tests run on: whatever the PC, its facts hold
//! together and carry nothing that names the user or the machine, its id reads the same each time
//! and never shows, and each backend serves its trait as the runtime holds it.

use std::io::ErrorKind;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::connectors::Platform;
use eileen_platform::machine::{FileMachineIdentity, normalise_os_id};
use eileen_platform::{Deadline, MachineIdentity, MachineProbe, SystemMemory};
use eileen_shell_linux::{LinuxMachineProbe, LinuxSystemMemory};

#[test]
fn this_machine_reads_facts_that_hold_together() {
    // A folder that does not exist yet: the volume is measured at its nearest existing parent.
    let data_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("live").join("not-created");
    let probe = LinuxMachineProbe::system(&data_dir);
    // Far past BUILD.md 2.16's 200 ms: a loaded CI runner is not the PC that budget is for.
    let facts = probe.facts(Deadline::after(Duration::from_secs(30))).unwrap();
    let (busy_pct, _) = probe.load().unwrap();
    assert!(busy_pct <= 100, "a share: {busy_pct}");
    assert_eq!(facts.os, Platform::Linux, "Linux");
    assert!(facts.os_build.contains(", kernel "), "the build names the kernel: {}", facts.os_build);
    assert!(facts.memory_total_mb > 0, "memory");

    let cpu = &facts.cpu;
    assert!(cpu.logical >= 1 && cpu.physical >= 1 && cpu.physical <= cpu.logical, "{cpu:?}");
    assert_eq!(
        cpu.classes.iter().map(|class| class.logical).sum::<u16>(),
        cpu.logical,
        "each CPU in one class"
    );
    assert_eq!(
        cpu.classes.iter().map(|class| class.physical).sum::<u16>(),
        cpu.physical,
        "each core in one class"
    );
    assert!(
        cpu.classes.windows(2).all(|pair| pair[0].efficiency_class > pair[1].efficiency_class),
        "the highest class first: {:?}",
        cpu.classes
    );

    assert!(facts.disk.data_total_mb > 0, "the volume has a size");
    assert!(facts.disk.data_free_mb <= facts.disk.data_total_mb, "free fits in the size");

    let text = format!("{facts:?}");
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let user = std::env::var("USER").unwrap_or_default();
    for private in [host.trim(), user.as_str()] {
        if private.len() >= 4 && !facts.os_build.contains(private) {
            assert!(!text.contains(private), "the facts name the host or the user");
        }
    }
    if let Ok(home) = std::env::var("HOME")
        && home.len() > 1
    {
        assert!(!text.contains(&home), "the facts hold the home folder's path");
    }
}

/// This machine's id through `FileMachineIdentity::system()`, read only: an id in
/// `normalise_os_id`'s form, and the same on a second read, so the hash it gives the machine holds
/// from one start to the next. The id is the machine's own, which only its hash with the install
/// id may carry off the PC (as `eileen-shell-mac`'s trap has it for the platform UUID), so nothing
/// here prints it, logs it or puts it in an assertion's message: a failure says what was wrong,
/// never what the id is. A machine with neither file, as a container may be, has no id to read;
/// the test says so and passes.
#[test]
fn this_machine_has_one_id_in_normalised_form() {
    let identity = FileMachineIdentity::system();
    let missing = |rel: &str| {
        let found = std::fs::metadata(identity.root.join(rel));
        found.is_err_and(|error| error.kind() == ErrorKind::NotFound)
    };
    if missing(FileMachineIdentity::PRIMARY) && missing(FileMachineIdentity::FALLBACK) {
        eprintln!("no machine id: neither /etc/machine-id nor /var/lib/dbus/machine-id is here");
        assert!(matches!(identity.os_machine_id(), Ok(None)), "no file answers None");
        return;
    }
    // An error holds no id, so an unwrap may show it.
    let Some(id) = identity.os_machine_id().unwrap() else {
        panic!("a machine-id file is here and the read found no usable id in either");
    };
    let normalised = normalise_os_id(&id);
    assert!(normalised.as_deref() == Some(id.as_str()), "the id is not in normalise_os_id's form");
    let again = identity.os_machine_id().unwrap();
    assert!(again.as_deref() == Some(id.as_str()), "a second read gave another id, or none");
}

/// The runtime holds each backend as an `Arc<dyn Trait>` (`eileen-runtime`'s memory sampler and
/// machine component hold `SystemMemory` and `MachineProbe` so), so each must go into one, as
/// `eileen-shell-mac`'s `each_serves_its_trait` checks on macOS: that this builds is the check.
/// One call through each trait reads this machine; the identity's says nothing of its id.
#[test]
fn each_serves_its_trait() {
    let data_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("live").join("not-created");
    let identity: Arc<dyn MachineIdentity> = Arc::new(FileMachineIdentity::system());
    let memory: Arc<dyn SystemMemory> = Arc::new(LinuxSystemMemory::system().unwrap());
    let probe: Arc<dyn MachineProbe> = Arc::new(LinuxMachineProbe::system(&data_dir));
    assert!(identity.os_machine_id().is_ok(), "a read of the id through the trait");
    assert!(memory.sample().is_ok(), "a sample through the trait");
    assert!(probe.load().is_ok(), "a load through the trait");
}
