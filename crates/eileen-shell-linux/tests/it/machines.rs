//! The probe over each fixture machine: every fact, and which facts it names as degraded.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use eileen_contracts::connectors::Platform;
use eileen_contracts::ids::{Personal, Untrusted, WallTime};
use eileen_contracts::machine::{
    AdapterFacts, AdapterKind, AudioFacts, CoreClass, CpuFacts, CpuFeature, CpuVendor, DiskFacts,
    DiskMedia, MachineFacts, PowerState,
};
use eileen_platform::{MachineProbe, PlatformError};
use eileen_shell_linux::{LinuxMachineProbe, ReadError, SysRoot, Volume};

use crate::tree;

/// The data folder every fixture measures: under a home folder, as on a real install.
const DATA: &str = "/home/sam/.local/share/eileen";

/// The degraded entry of a data folder whose mount or disk is not found.
const DISK_NOT_FOUND: &str = "disk media: the data folder's block device was not found";

fn volume(at: impl Into<PathBuf>, major: u32, minor: u32) -> Volume {
    Volume { at: Personal::new(at.into()), major, minor, free_mb: 200_000, total_mb: 950_000 }
}

fn facts(fixture: &str, test: &str, volume: Volume) -> MachineFacts {
    let root = tree::build(fixture, test);
    LinuxMachineProbe::new(SysRoot::at(root), "/unused").facts_on(Ok(volume)).unwrap()
}

/// What each degraded entry is about: its text before the first ": ".
fn degraded(facts: &MachineFacts) -> Vec<&str> {
    facts
        .degraded
        .iter()
        .map(|note| note.split_once(": ").map_or(note.as_str(), |(what, _)| what))
        .collect()
}

fn adapter(
    name: &str,
    kind: AdapterKind,
    dedicated_mb: u32,
    shared_mb: u32,
    driver: &str,
) -> AdapterFacts {
    AdapterFacts {
        name: Untrusted::new(name.to_owned()),
        kind,
        dedicated_mb,
        shared_mb,
        driver: driver.to_owned(),
    }
}

fn class(efficiency_class: u8, physical: u16, logical: u16) -> CoreClass {
    CoreClass { efficiency_class, physical, logical }
}

fn disk(media: DiskMedia) -> DiskFacts {
    DiskFacts { data_free_mb: 200_000, data_total_mb: 950_000, media }
}

#[test]
fn wsl_reads_the_cpu_and_memory_and_names_what_the_host_keeps() {
    let facts = facts("wsl-ryzen-5600x", "wsl", volume(DATA, 8, 48));
    let expected = MachineFacts {
        // The caller stamps these, and other components report the audio and the providers.
        read_at: WallTime(0),
        probe_ms: 0,
        execution_providers: vec![],
        audio: AudioFacts::default(),
        os: Platform::Linux,
        os_build: "ubuntu 24.04, kernel 6.18.33.2-microsoft-standard-WSL2".to_owned(),
        memory_total_mb: 15_954,
        commit_limit_mb: 12_073,
        cpu: CpuFacts {
            name: Untrusted::new("AMD Ryzen 5 5600X 6-Core Processor".to_owned()),
            vendor: CpuVendor::Amd,
            logical: 12,
            physical: 6,
            classes: vec![class(0, 6, 12)],
            features: BTreeSet::from([CpuFeature::Avx2]),
        },
        adapters: vec![],
        disk: disk(DiskMedia::Unknown),
        power: PowerState::default(),
        monitors: 0,
        degraded: facts.degraded.clone(),
    };
    assert_eq!(facts, expected, "the facts");
    assert_eq!(degraded(&facts), ["gpu", "disk media", "power", "monitors"], "what WSL hides");
    assert_eq!(facts.cpu.performance_cores(), 6, "one class: every core");
}

#[test]
fn the_owners_laptop_shape_reads_six_performance_cores_its_npu_and_battery_saver() {
    let facts = facts("intel-hybrid-laptop", "intel_hybrid", volume(DATA, 259, 2));
    let kernel = "kernel 7.0.0-14-generic";
    let expected = MachineFacts {
        // The caller stamps these, and other components report the audio and the providers.
        read_at: WallTime(0),
        probe_ms: 0,
        execution_providers: vec![],
        audio: AudioFacts::default(),
        os: Platform::Linux,
        os_build: format!("ubuntu 26.04, {kernel}"),
        memory_total_mb: 15_737,
        commit_limit_mb: 11_964,
        cpu: CpuFacts {
            name: Untrusted::new("Intel(R) Core(TM) Ultra 7 155H".to_owned()),
            vendor: CpuVendor::Intel,
            logical: 22,
            physical: 16,
            classes: vec![class(1, 6, 12), class(0, 10, 10)],
            features: BTreeSet::from([CpuFeature::Avx2, CpuFeature::AvxVnni]),
        },
        adapters: vec![
            adapter(
                "Intel Corporation Meteor Lake-P [Intel Arc Graphics]",
                AdapterKind::IntegratedGpu,
                0,
                0,
                &format!("i915, {kernel}"),
            ),
            adapter(
                "Intel Corporation Meteor Lake NPU",
                AdapterKind::Npu,
                0,
                0,
                &format!("intel_vpu, {kernel}"),
            ),
        ],
        disk: disk(DiskMedia::Ssd),
        power: PowerState { has_battery: true, on_battery: true, battery_saver: true },
        monitors: 1,
        degraded: facts.degraded.clone(),
    };
    assert_eq!(facts, expected, "the facts");
    assert_eq!(facts.cpu.performance_cores(), 6, "BUILD.md 2.16: the owner's shape reads 6");
    assert_eq!(degraded(&facts), ["gpu 0000:00:02.0"], "i915 reports no memory");
}

#[test]
fn an_amd_desktop_tells_its_apu_from_its_discrete_gpu_and_finds_btrfs_on_nvme() {
    let facts = facts("amd-desktop-btrfs", "amd_btrfs", volume(DATA, 0, 41));
    let driver = "amdgpu, kernel 6.17.4-300.fc43.x86_64";
    let expected = MachineFacts {
        // The caller stamps these, and other components report the audio and the providers.
        read_at: WallTime(0),
        probe_ms: 0,
        execution_providers: vec![],
        audio: AudioFacts::default(),
        os: Platform::Linux,
        os_build: "fedora 43, kernel 6.17.4-300.fc43.x86_64".to_owned(),
        memory_total_mb: 62_481,
        commit_limit_mb: 39_432,
        cpu: CpuFacts {
            name: Untrusted::new("AMD Ryzen 7 7700X 8-Core Processor".to_owned()),
            vendor: CpuVendor::Amd,
            logical: 16,
            physical: 8,
            classes: vec![class(0, 8, 16)],
            features: BTreeSet::from([CpuFeature::Avx2, CpuFeature::Avx512, CpuFeature::AvxVnni]),
        },
        adapters: vec![
            adapter(
                "Advanced Micro Devices, Inc. [AMD/ATI] Raphael",
                AdapterKind::IntegratedGpu,
                512,
                31_241,
                driver,
            ),
            adapter(
                "Advanced Micro Devices, Inc. [AMD/ATI] Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M]",
                AdapterKind::DiscreteGpu,
                24_560,
                31_241,
                driver,
            ),
        ],
        disk: disk(DiskMedia::Ssd),
        power: PowerState::default(),
        // The one the user turned off is connected, which is what the kernel announces.
        monitors: 3,
        degraded: vec![],
    };
    assert_eq!(facts, expected, "the facts; the mouse's battery is not the PC's");
    assert!(!format!("{facts:?}").contains("/home/sam"), "the data folder's path stays out");
}

#[test]
fn a_data_folder_on_the_hard_disk_or_on_tmpfs_is_told_apart() {
    let on_hdd = facts("amd-desktop-btrfs", "amd_hdd", volume("/srv/media/eileen", 8, 1));
    assert_eq!(on_hdd.disk.media, DiskMedia::Hdd, "ext4 on sda1");
    let on_tmpfs = facts("amd-desktop-btrfs", "amd_tmpfs", volume("/tmp/eileen", 0, 38));
    assert_eq!(on_tmpfs.disk.media, DiskMedia::Unknown, "tmpfs has no disk");
    assert_eq!(
        on_tmpfs.degraded,
        ["disk media: the data folder is on tmpfs, which has no disk of its own"],
        "named"
    );
}

/// The facts of `amd-desktop-btrfs` for a btrfs data folder at `at`, with a second hard disk
/// mounted at a folder a Latin-1 system named: `/srv/m\xe9dia`, which is not UTF-8.
fn facts_beside_a_latin1_mount(test: &str, at: impl Into<PathBuf>) -> MachineFacts {
    let root = tree::build("amd-desktop-btrfs", test);
    for (file, text) in [("sdb1/dev", "8:17\n"), ("queue/rotational", "1\n")] {
        let file = root.join("sys/block/sdb").join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let mountinfo = root.join("proc/self/mountinfo");
    let mut table = std::fs::read(&mountinfo).unwrap();
    table.extend(b"99 61 0:52 / /srv/m\xe9dia rw,relatime shared:55 - btrfs /dev/sdb1 rw\n");
    std::fs::write(mountinfo, table).unwrap();
    LinuxMachineProbe::new(SysRoot::at(root), "/unused").facts_on(Ok(volume(at, 0, 41))).unwrap()
}

#[test]
fn a_mount_point_that_is_not_utf8_leaves_the_data_folders_disk_known() {
    let facts = facts_beside_a_latin1_mount("amd_latin1_mount", DATA);
    assert_eq!(facts.disk.media, DiskMedia::Ssd, "the NVMe disk that /home is on, as without it");
    assert_eq!(facts.degraded, Vec::<String>::new(), "nothing is unknown");
}

#[test]
fn a_data_folder_on_a_mount_point_that_is_not_utf8_has_no_known_disk() {
    let at = OsStr::from_bytes(b"/srv/m\xe9dia/eileen");
    let facts = facts_beside_a_latin1_mount("amd_latin1_data", at);
    assert_eq!(facts.disk.media, DiskMedia::Unknown, "it is not on the root's NVMe disk");
    assert_eq!(facts.degraded, [DISK_NOT_FOUND], "named");
}

#[test]
fn a_data_folder_whose_own_name_is_not_utf8_keeps_its_known_disk() {
    // The home folder has a Latin-1 name, but the mount above it, /home, is UTF-8.
    let at = || OsStr::from_bytes(b"/home/j\xf6rg/.local/share/eileen");
    let alone = facts("amd-desktop-btrfs", "amd_latin1_home", volume(at(), 0, 41));
    let beside = facts_beside_a_latin1_mount("amd_latin1_home_and_mount", at());
    for (facts, table) in [(alone, "a UTF-8 mount table"), (beside, "one that is not UTF-8")] {
        assert_eq!(facts.disk.media, DiskMedia::Ssd, "the NVMe disk that /home is on, in {table}");
        assert_eq!(facts.degraded, Vec::<String>::new(), "nothing is unknown in {table}");
    }
}

#[test]
fn a_replaced_mount_point_is_not_taken_for_a_folder_named_like_it() {
    // A folder on the root's disk whose name does hold U+FFFD, which replaces the mount's byte.
    let facts = facts_beside_a_latin1_mount("amd_u_fffd_data", "/srv/m\u{fffd}dia/eileen");
    assert_eq!(facts.disk.media, DiskMedia::Unknown, "it is not on the second hard disk");
    assert_eq!(facts.degraded, [DISK_NOT_FOUND], "named");
}

#[test]
fn an_nvidia_desktop_reads_the_proprietary_driver_and_lvm_on_a_hard_disk() {
    let facts = facts("nvidia-desktop-lvm", "nvidia_lvm", volume(DATA, 252, 0));
    let expected = MachineFacts {
        // The caller stamps these, and other components report the audio and the providers.
        read_at: WallTime(0),
        probe_ms: 0,
        execution_providers: vec![],
        audio: AudioFacts::default(),
        os: Platform::Linux,
        os_build: "ubuntu 24.04, kernel 6.8.0-87-generic".to_owned(),
        memory_total_mb: 31_999,
        commit_limit_mb: 18_047,
        cpu: CpuFacts {
            name: Untrusted::new("Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz".to_owned()),
            vendor: CpuVendor::Intel,
            logical: 8,
            physical: 8,
            classes: vec![class(0, 8, 8)],
            features: BTreeSet::from([CpuFeature::Avx2]),
        },
        adapters: vec![
            adapter(
                "Intel Corporation CoffeeLake-S GT2 [UHD Graphics 630]",
                AdapterKind::IntegratedGpu,
                0,
                0,
                "i915, kernel 6.8.0-87-generic",
            ),
            adapter("NVIDIA GeForce RTX 4070", AdapterKind::DiscreteGpu, 0, 0, "nvidia 580.82.07"),
        ],
        disk: disk(DiskMedia::Hdd),
        power: PowerState::default(),
        monitors: 1,
        degraded: facts.degraded.clone(),
    };
    assert_eq!(facts, expected, "the facts");
    assert_eq!(
        degraded(&facts),
        ["gpu 0000:00:02.0", "gpu 0000:01:00.0"],
        "neither driver reports memory"
    );
    assert!(!format!("{facts:?}").contains("GPU-0"), "the GPU's UUID is never kept");
}

#[test]
fn an_arm_board_reads_its_big_and_little_cores_and_its_soc_gpu_and_npu() {
    let facts = facts("arm-rk3588-board", "arm", volume(DATA, 179, 2));
    let kernel = "kernel 6.18.0-1004-rockchip";
    let expected = MachineFacts {
        // The caller stamps these, and other components report the audio and the providers.
        read_at: WallTime(0),
        probe_ms: 0,
        execution_providers: vec![],
        audio: AudioFacts::default(),
        os: Platform::Linux,
        os_build: format!("ubuntu 24.04, {kernel}"),
        memory_total_mb: 15_742,
        commit_limit_mb: 15_742,
        cpu: CpuFacts {
            name: Untrusted::new("rockchip,rk3588".to_owned()),
            vendor: CpuVendor::Arm,
            logical: 8,
            physical: 8,
            classes: vec![class(1, 4, 4), class(0, 4, 4)],
            features: BTreeSet::from([CpuFeature::Neon, CpuFeature::DotProd]),
        },
        adapters: vec![
            adapter(
                "rockchip,rk3588-mali",
                AdapterKind::IntegratedGpu,
                0,
                0,
                &format!("panthor, {kernel}"),
            ),
            adapter(
                "rockchip,rk3588-rknn-core",
                AdapterKind::Npu,
                0,
                0,
                &format!("rocket, {kernel}"),
            ),
        ],
        disk: disk(DiskMedia::Ssd),
        power: PowerState::default(),
        monitors: 1,
        degraded: vec![],
    };
    assert_eq!(facts, expected, "the facts; the display controller is not an adapter");
    assert_eq!(facts.cpu.performance_cores(), 4, "the A76s");
}

#[test]
fn a_virtual_machine_lists_no_gpu_and_does_not_call_its_disk_a_hard_disk() {
    let facts = facts("ubuntu-vm-qemu", "vm", volume(DATA, 252, 0));
    let expected = MachineFacts {
        // The caller stamps these, and other components report the audio and the providers.
        read_at: WallTime(0),
        probe_ms: 0,
        execution_providers: vec![],
        audio: AudioFacts::default(),
        os: Platform::Linux,
        os_build: "ubuntu 26.04, kernel 7.0.0-14-generic".to_owned(),
        memory_total_mb: 7_939,
        commit_limit_mb: 8_065,
        cpu: CpuFacts {
            name: Untrusted::new("Intel(R) Core(TM) Ultra 7 155H".to_owned()),
            vendor: CpuVendor::Intel,
            logical: 4,
            physical: 4,
            classes: vec![class(0, 4, 4)],
            features: BTreeSet::from([CpuFeature::Avx2, CpuFeature::AvxVnni]),
        },
        adapters: vec![],
        disk: disk(DiskMedia::Unknown),
        power: PowerState::default(),
        monitors: 1,
        degraded: facts.degraded.clone(),
    };
    assert_eq!(facts, expected, "the facts");
    assert_eq!(
        degraded(&facts),
        ["disk media"],
        "QEMU's disk under LVM is named, not called rotational"
    );
}

#[test]
fn a_root_without_meminfo_is_an_error_and_an_unreadable_volume_is_degraded() {
    let empty = tree::build("ubuntu-vm-qemu", "errors");
    std::fs::remove_file(empty.join("proc/meminfo")).unwrap();
    let probe = LinuxMachineProbe::new(SysRoot::at(&empty), "/unused");
    let err = probe.facts_on(Ok(volume(DATA, 252, 0))).unwrap_err();
    assert!(matches!(err, ReadError::Io { what: "/proc/meminfo", .. }), "{err}");

    let root = tree::build("intel-hybrid-laptop", "unreadable_volume");
    let probe = LinuxMachineProbe::new(SysRoot::at(root), "/unused");
    let facts = probe.facts_on(Err(io::Error::from(io::ErrorKind::PermissionDenied))).unwrap();
    assert_eq!(
        facts.disk,
        DiskFacts { data_free_mb: 0, data_total_mb: 0, media: DiskMedia::Unknown },
        "unknown"
    );
    assert!(degraded(&facts).contains(&"disk"), "and named: {:?}", facts.degraded);
}

#[test]
fn the_load_is_the_busy_share_since_the_previous_call_with_the_power_state() {
    let root = tree::build("intel-hybrid-laptop", "load");
    let probe = LinuxMachineProbe::new(SysRoot::at(&root), "/unused");
    let on_battery_saver = PowerState { has_battery: true, on_battery: true, battery_saver: true };
    assert_eq!(probe.load().unwrap(), (0, on_battery_saver), "no tick since the probe was made");
    std::fs::write(root.join("proc/stat"), "cpu  5705 356 784 4699 23 0 23 0 0 0\n").unwrap();
    assert_eq!(probe.load().unwrap().0, 55, "1,200 busy of 2,200 ticks since the first call");
    assert_eq!(probe.load().unwrap().0, 55, "no tick since: the previous share");
}

#[test]
fn the_first_load_is_the_busy_share_since_the_probe_was_made() {
    let root = tree::build("intel-hybrid-laptop", "first_load");
    let probe = LinuxMachineProbe::new(SysRoot::at(&root), "/unused");
    // Since boot the CPU has been busy 6,868 of 11,590 ticks, 59%.
    std::fs::write(root.join("proc/stat"), "cpu  5705 356 784 4699 23 0 23 0 0 0\n").unwrap();
    assert_eq!(
        probe.load().unwrap().0,
        55,
        "1,200 busy of 2,200 ticks since the fixture's counters, which the probe primed"
    );
}

#[test]
fn a_probe_made_without_proc_stat_gives_the_share_since_boot_first() {
    let root = tree::build("intel-hybrid-laptop", "unprimed_load");
    let stat = root.join("proc/stat");
    let text = std::fs::read_to_string(&stat).unwrap();
    std::fs::remove_file(&stat).unwrap();
    let probe = LinuxMachineProbe::new(SysRoot::at(&root), "/unused");
    let unread = probe.load();
    assert!(
        matches!(unread, Err(PlatformError::Io { what: "/proc/stat", .. })),
        "the load names the file: {unread:?}"
    );
    std::fs::write(&stat, text).unwrap();
    assert_eq!(probe.load().unwrap().0, 60, "nothing primed: 5,668 of 9,390 ticks since boot");
}

#[test]
fn an_apu_is_told_by_the_processor_as_well_as_by_its_carve_out() {
    // A Strix Halo: the processor's name says Radeon, and its carve-out is 96 GB.
    let root = tree::build("amd-desktop-btrfs", "apu_by_name");
    let cpuinfo = std::fs::read_to_string(root.join("proc/cpuinfo")).unwrap();
    let halo = cpuinfo
        .replace("AMD Ryzen 7 7700X 8-Core Processor", "AMD RYZEN AI MAX+ 395 w/ Radeon 8060S");
    std::fs::write(root.join("proc/cpuinfo"), halo).unwrap();
    std::fs::write(root.join("sys/class/drm/card0/device/mem_info_vram_total"), "103079215104\n")
        .unwrap();
    std::fs::remove_dir_all(root.join("sys/class/drm/card1")).unwrap();
    let facts = LinuxMachineProbe::new(SysRoot::at(&root), "/unused")
        .facts_on(Ok(volume(DATA, 0, 41)))
        .unwrap();
    let kinds: Vec<(AdapterKind, u32)> =
        facts.adapters.iter().map(|a| (a.kind, a.dedicated_mb)).collect();
    assert_eq!(
        kinds,
        [(AdapterKind::IntegratedGpu, 98_304)],
        "integrated, with its carve-out as dedicated"
    );

    // The same two AMD GPUs beside an Intel processor are both discrete.
    let root = tree::build("amd-desktop-btrfs", "apu_needs_amd");
    let cpuinfo = std::fs::read_to_string(root.join("proc/cpuinfo")).unwrap();
    std::fs::write(root.join("proc/cpuinfo"), cpuinfo.replace("AuthenticAMD", "GenuineIntel"))
        .unwrap();
    let facts = LinuxMachineProbe::new(SysRoot::at(&root), "/unused")
        .facts_on(Ok(volume(DATA, 0, 41)))
        .unwrap();
    assert!(
        facts.adapters.iter().all(|a| a.kind == AdapterKind::DiscreteGpu),
        "{:?}",
        facts.adapters
    );
}

#[test]
fn nvidia_gpus_without_a_drm_card_are_still_listed_and_framebuffers_are_not() {
    let root = tree::build("nvidia-desktop-lvm", "nvidia_no_drm");
    std::fs::remove_dir_all(root.join("sys/class/drm/card1")).unwrap();
    std::fs::create_dir_all(root.join("sys/class/drm/card2/device")).unwrap();
    std::fs::write(root.join("sys/class/drm/card2/device/uevent"), "DRIVER=simple-framebuffer\n")
        .unwrap();
    let facts = LinuxMachineProbe::new(SysRoot::at(&root), "/unused")
        .facts_on(Ok(volume(DATA, 252, 0)))
        .unwrap();
    let names: Vec<&str> = facts.adapters.iter().map(|a| a.name.get().as_str()).collect();
    assert_eq!(
        names,
        ["Intel Corporation CoffeeLake-S GT2 [UHD Graphics 630]", "NVIDIA GeForce RTX 4070"],
        "from NVIDIA's listing"
    );
    assert_eq!(facts.adapters[1].driver, "nvidia 580.82.07", "the proprietary driver");
    assert!(
        !facts.degraded.iter().any(|note| note.contains("card2")),
        "a firmware framebuffer is not a GPU: {:?}",
        facts.degraded
    );
}

#[test]
fn a_disk_whose_model_names_a_hypervisor_is_not_a_hard_disk() {
    // An Arm guest has no hypervisor flag; its disk under LVM still names QEMU.
    let root = tree::build("nvidia-desktop-lvm", "vm_disk_model");
    std::fs::write(root.join("sys/block/sda/device/vendor"), "QEMU\n").unwrap();
    std::fs::write(root.join("sys/block/sda/device/model"), "QEMU HARDDISK\n").unwrap();
    let facts = LinuxMachineProbe::new(SysRoot::at(&root), "/unused")
        .facts_on(Ok(volume(DATA, 252, 0)))
        .unwrap();
    assert_eq!(facts.disk.media, DiskMedia::Unknown, "under dm-0, sda is QEMU's");
    assert!(degraded(&facts).contains(&"disk media"), "named: {:?}", facts.degraded);
}
