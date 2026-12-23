//! The memory sample over the laptop fixture and a tree recorded under WSL2, and once over the
//! machine the tests run on, by explicit times and through `SystemMemory` at a manual clock's.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::ids::Personal;
use eileen_contracts::jobs::MemoryPressure;
use eileen_platform::{PlatformError, SystemMemory};
use eileen_shell_linux::{LinuxSystemMemory, MIN_RATE_INTERVAL_MS, ReadError, SysRoot};
use eileen_stdx::clock::{Clock, ManualClock};

use crate::tree;

/// The fixture's Eileen process: the root of the tree the largest process is never taken from.
const EILEEN: u32 = 5_000;

/// The shell that recorded `wsl-ryzen-5600x-memory`, which its tests take as Eileen's process.
const RECORDING_SHELL: u32 = 1_156_229;

/// A clock that stays at monotonic zero, for the tests that pass their times to `sample_at`.
fn at_zero() -> Arc<dyn Clock> {
    Arc::new(ManualClock::default())
}

#[test]
fn the_trait_samples_at_the_clocks_time() {
    let root = tree::build("intel-hybrid-laptop", "memory_trait");
    let clock = Arc::new(ManualClock::default());
    let memory =
        LinuxSystemMemory::open(SysRoot::at(&root), EILEEN, Arc::<ManualClock>::clone(&clock))
            .unwrap();
    fs::write(root.join("proc/vmstat"), "pgmajfault 48463\n").unwrap();
    let half = Duration::from_millis(MIN_RATE_INTERVAL_MS / 2);
    clock.advance(half);
    let soon = SystemMemory::sample(&memory).unwrap();
    assert_eq!(soon.paging_kb_s, 0, "half a second after opening, by the clock: no rate yet");
    clock.advance(Duration::from_secs(5).checked_sub(half).unwrap());
    let sample = SystemMemory::sample(&memory).unwrap();
    assert_eq!(sample.paging_kb_s, 200, "250 faults in the clock's 5 s since opening");
    assert_eq!(sample.available_mb, 9_631, "the fixture's figures, as sample_at reads them");
}

#[test]
fn the_trait_answers_a_file_it_cannot_use_as_an_io_error_naming_it() {
    let root = tree::build("intel-hybrid-laptop", "memory_trait_errors");
    let memory = LinuxSystemMemory::open(SysRoot::at(&root), EILEEN, at_zero()).unwrap();
    fs::write(root.join("proc/meminfo"), "MemTotal: 1 kB\n").unwrap();
    assert_eq!(
        SystemMemory::sample(&memory),
        Err(PlatformError::Io { what: "/proc/meminfo", detail: "no MemAvailable line".to_owned() }),
        "a missing line"
    );
    fs::remove_file(root.join("proc/meminfo")).unwrap();
    assert_eq!(
        SystemMemory::sample(&memory),
        Err(PlatformError::Io { what: "/proc/meminfo", detail: "entity not found".to_owned() }),
        "an unreadable file, by the error's kind alone"
    );
}

#[test]
fn a_sample_reads_available_memory_headroom_paging_and_the_largest_other_process() {
    let root = tree::build("intel-hybrid-laptop", "memory_sample");
    let memory = LinuxSystemMemory::open(SysRoot::at(&root), EILEEN, at_zero()).unwrap();
    // 250 major faults in the 5 s since the sampler opened.
    fs::write(root.join("proc/vmstat"), "pgpgin 812345\npgmajfault 48463\n").unwrap();
    let sample = memory.sample_at(5_000).unwrap();
    let expected = MemoryPressure {
        available_mb: 9_631,
        commit_headroom_mb: 13_727,
        paging_kb_s: 200,
        paging_limit_kb_s: 0,
        largest_process: Some((Personal::new("firefox".to_owned()), 1_224)),
    };
    assert_eq!(sample, expected, "node (1.9 GB) is under Eileen, so the browser is the largest");
}

/// A `/proc/<pid>/status` whose name, "Проводник игры", the kernel cut at its 15th byte, inside the
/// eighth letter.
fn cut_name_status(parent: u32, rss_kb: u32) -> Vec<u8> {
    let name = "Проводник игры".as_bytes().get(..15).unwrap();
    [b"Name:\t", name, format!("\nPPid:\t{parent}\nVmRSS:\t{rss_kb} kB\n").as_bytes()].concat()
}

/// Writes process `pid`'s `status` under `root`.
fn write_status(root: &Path, pid: u32, status: &[u8]) {
    let folder = root.join(format!("proc/{pid}"));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("status"), status).unwrap();
}

#[test]
fn a_process_whose_name_the_kernel_cut_inside_a_character_can_be_the_largest() {
    let root = tree::build("intel-hybrid-laptop", "memory_cut_name");
    write_status(&root, 7_000, &cut_name_status(1, 6_000_000));
    let memory = LinuxSystemMemory::open(SysRoot::at(&root), EILEEN, at_zero()).unwrap();
    assert_eq!(
        memory.sample_at(0).unwrap().largest_process,
        Some((Personal::new("Проводн\u{fffd}".to_owned()), 5_859)),
        "6 GB outweighs firefox's 1.2 GB, whatever its name's last byte"
    );
}

#[test]
fn what_a_process_with_a_cut_name_started_stays_in_eileens_tree() {
    let root = tree::build("intel-hybrid-laptop", "memory_cut_name_in_tree");
    write_status(&root, 7_000, &cut_name_status(EILEEN, 40_000));
    write_status(&root, 7_010, b"Name:\trustc\nPPid:\t7000\nVmRSS:\t6000000 kB\n");
    let memory = LinuxSystemMemory::open(SysRoot::at(&root), EILEEN, at_zero()).unwrap();
    assert_eq!(
        memory.sample_at(0).unwrap().largest_process,
        Some((Personal::new("firefox".to_owned()), 1_224)),
        "the build is Eileen's own load, through the process between them"
    );
}

#[test]
fn a_recorded_machine_samples_exactly_what_its_proc_files_say() {
    let root = tree::build("wsl-ryzen-5600x-memory", "memory_recorded");
    let memory = LinuxSystemMemory::open(SysRoot::at(&root), RECORDING_SHELL, at_zero()).unwrap();
    // 250 major faults past the recorded 165503 in the 5 s since the sampler opened.
    fs::write(root.join("proc/vmstat"), "pgmajfault 165753\n").unwrap();
    // From the recorded text, kB to whole MB rounded down, in overcommit mode 0:
    // - available: MemAvailable 15316724 / 1024 = 14957;
    // - headroom: (MemAvailable 15316724 + SwapFree 16777132) / 1024 = 32093856 / 1024 = 31341
    //   (SwapTotal is 84 kB more and gives the same MB: `memory::tests` tells the two apart);
    // - paging: 250 faults * 4 KB * 1000 / 5000 ms = 200 KB/s;
    // - largest: outside the shell and its sh, the server (116) at 8920 kB / 1024 = 8.
    let expected = MemoryPressure {
        available_mb: 14_957,
        commit_headroom_mb: 31_341,
        paging_kb_s: 200,
        paging_limit_kb_s: 0,
        largest_process: Some((Personal::new("server".to_owned()), 8)),
    };
    assert_eq!(memory.sample_at(5_000).unwrap(), expected, "the recorded files, field for field");
    fs::write(root.join("proc/sys/vm/overcommit_memory"), "2\n").unwrap();
    assert_eq!(
        memory.sample_at(10_000).unwrap().commit_headroom_mb,
        23_451,
        "strict: (CommitLimit 24945988 - Committed_AS 931456) / 1024 = 24014532 / 1024"
    );
    // Rooted at the other WSL session's leader (113), its server is left out, and the largest
    // is the shell, which that session did not start: 4020 kB / 1024 = 3.
    let session = LinuxSystemMemory::open(SysRoot::at(&root), 113, at_zero()).unwrap();
    assert_eq!(
        session.sample_at(0).unwrap().largest_process,
        Some((Personal::new("bash".to_owned()), 3)),
        "the server (8920 kB) is under the root"
    );
}

#[test]
fn the_paging_rate_never_covers_less_than_a_second() {
    let root = tree::build("intel-hybrid-laptop", "memory_rate");
    let memory = LinuxSystemMemory::open(SysRoot::at(&root), EILEEN, at_zero()).unwrap();
    assert_eq!(memory.sample_at(10).unwrap().paging_kb_s, 0, "straight after opening");
    fs::write(root.join("proc/vmstat"), "pgmajfault 48463\n").unwrap();
    assert_eq!(memory.sample_at(5_000).unwrap().paging_kb_s, 200, "250 faults in 5 s");
    fs::write(root.join("proc/vmstat"), "pgmajfault 99999\n").unwrap();
    let soon = MIN_RATE_INTERVAL_MS / 2;
    assert_eq!(memory.sample_at(5_000 + soon).unwrap().paging_kb_s, 200, "too soon: repeated");
    fs::write(root.join("proc/vmstat"), "pgmajfault 48463\n").unwrap();
    assert_eq!(memory.sample_at(10_000).unwrap().paging_kb_s, 0, "no faults since 5 s");
}

#[test]
fn strict_overcommit_makes_the_commit_limit_binding() {
    let root = tree::build("intel-hybrid-laptop", "memory_strict");
    fs::write(root.join("proc/sys/vm/overcommit_memory"), "2\n").unwrap();
    let memory = LinuxSystemMemory::open(SysRoot::at(&root), EILEEN, at_zero()).unwrap();
    assert_eq!(
        memory.sample_at(0).unwrap().commit_headroom_mb,
        1_023,
        "CommitLimit - Committed_AS"
    );
}

#[test]
fn a_kernel_without_the_counters_is_an_error() {
    let root = tree::build("intel-hybrid-laptop", "memory_errors");
    fs::write(root.join("proc/vmstat"), "pgfault 1\n").unwrap();
    let err = LinuxSystemMemory::open(SysRoot::at(&root), EILEEN, at_zero()).unwrap_err();
    assert!(matches!(err, ReadError::Missing { field: "pgmajfault", .. }), "{err}");
    fs::write(root.join("proc/vmstat"), "pgmajfault 1\n").unwrap();
    let memory = LinuxSystemMemory::open(SysRoot::at(&root), EILEEN, at_zero()).unwrap();
    fs::write(root.join("proc/meminfo"), "MemTotal: 1 kB\n").unwrap();
    let err = memory.sample_at(0).unwrap_err();
    assert!(matches!(err, ReadError::Missing { field: "MemAvailable", .. }), "{err}");
}

#[test]
fn this_machine_samples_within_the_kernels_own_figures() {
    let memory = LinuxSystemMemory::system().unwrap();
    let sample = memory.sample_at(0).unwrap();
    let meminfo = fs::read_to_string("/proc/meminfo").unwrap();
    let kb = |name: &str| -> u64 {
        meminfo
            .lines()
            .find_map(|line| {
                line.strip_prefix(name)?.strip_prefix(':')?.split_whitespace().next()?.parse().ok()
            })
            .unwrap()
    };
    let total_mb = kb("MemTotal") / 1024;
    let available_mb = kb("MemAvailable") / 1024;
    assert!(u64::from(sample.available_mb) <= total_mb, "available fits in memory");
    assert!(
        u64::from(sample.available_mb).abs_diff(available_mb) < 512,
        "the kernel's MemAvailable"
    );
    // The headroom the kernel's mode gives: what can still be backed in modes 0 and 1, the
    // commit limit's rest only under strict overcommit (2).
    let mode = fs::read_to_string("/proc/sys/vm/overcommit_memory").unwrap();
    let strict = mode.trim() == "2";
    let headroom_mb = if strict {
        kb("CommitLimit").saturating_sub(kb("Committed_AS")) / 1024
    } else {
        (kb("MemAvailable") + kb("SwapFree")) / 1024
    };
    assert!(
        u64::from(sample.commit_headroom_mb).abs_diff(headroom_mb) < 512,
        "the headroom of overcommit mode {}",
        mode.trim()
    );
    if !strict {
        assert!(sample.commit_headroom_mb >= sample.available_mb, "SwapFree adds, never takes");
    }
    let Some((_, largest_mb)) = &sample.largest_process else {
        panic!("some process outside this one's tree")
    };
    assert!(u64::from(*largest_mb) <= total_mb, "its resident memory fits in memory");
    assert_eq!(sample.paging_limit_kb_s, 0, "the runtime's to fill");
}
