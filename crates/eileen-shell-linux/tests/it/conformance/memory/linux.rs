//! The suite on `LinuxSystemMemory` over the `intel-hybrid-laptop` fixture's tree, whose memory,
//! paging counter and programs the stage writes, at a manual clock's time: a machine that holds
//! still, so the slack is 0. It enforces its commit limit (strict overcommit,
//! `vm.overcommit_memory` 2), so the headroom case has the limit it needs; under the default
//! heuristic mode the headroom is the memory that can still be backed (the proposed record "Linux
//! commit headroom follows `vm.overcommit_memory`"), which `it::memory` covers.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eileen_shell_linux::{LinuxSystemMemory, SysRoot};
use eileen_stdx::clock::ManualClock;

use super::suite::{self, Counted, MemoryStage, Program};
use super::verdict::{Lacks, Verdict};
use crate::tree;

/// The fixture's Eileen process, the root of the tree the largest process is never taken from,
/// and the session manager the stage's other programs run under.
const EILEEN: u32 = 5_000;
const SESSION: u32 = 1_600;

/// The machine's memory, MB, which the stage writes in kB as the kernel does.
const COUNTED: Counted = Counted { total_mb: 16_384, available_mb: 9_630 };
const COMMIT_LIMIT_MB: u32 = 12_288;
const COMMITTED_MB: u32 = 11_264;
const SWAP_MB: u32 = 4_096;

/// What a major fault reads: one page, which is 4 KB on the fixture's kernel.
const KB_PER_FAULT: u32 = 4;

/// The fixture's major faults when the stage starts.
const MAJFAULTS: u64 = 48_213;

/// `LinuxSystemMemory` over a fixture tree of the test's own, and what the stage keeps of it.
struct OnAFixture {
    memory: LinuxSystemMemory,
    root: PathBuf,
    clock: Arc<ManualClock>,
    majfaults: u64,
    next_pid: u32,
}

impl OnAFixture {
    /// The laptop fixture, built afresh for the test `test`, with the stage's memory figures.
    fn new(test: &str) -> Self {
        let root = tree::build("intel-hybrid-laptop", test);
        let mut meminfo = String::new();
        for (field, mb) in [
            ("MemTotal", COUNTED.total_mb),
            ("MemAvailable", COUNTED.available_mb),
            ("SwapTotal", SWAP_MB),
            ("SwapFree", SWAP_MB),
            ("CommitLimit", COMMIT_LIMIT_MB),
            ("Committed_AS", COMMITTED_MB),
        ] {
            writeln!(meminfo, "{field}: {} kB", u64::from(mb) * 1_024).unwrap();
        }
        std::fs::write(root.join("proc/meminfo"), meminfo).unwrap();
        std::fs::write(root.join("proc/sys/vm/overcommit_memory"), "2\n").unwrap();
        write_vmstat(&root, MAJFAULTS);
        let clock = Arc::new(ManualClock::default());
        let memory =
            LinuxSystemMemory::open(SysRoot::at(&root), EILEEN, Arc::<ManualClock>::clone(&clock));
        Self { memory: memory.unwrap(), root, clock, majfaults: MAJFAULTS, next_pid: 7_000 }
    }
}

/// Writes the paging counter, `majfaults` major faults since boot, into the tree at `root`.
fn write_vmstat(root: &Path, majfaults: u64) {
    let vmstat = format!("pgpgin 812345\npgmajfault {majfaults}\n");
    std::fs::write(root.join("proc/vmstat"), vmstat).unwrap();
}

impl MemoryStage for OnAFixture {
    type Memory = LinuxSystemMemory;

    fn memory(&self) -> &LinuxSystemMemory {
        &self.memory
    }

    fn slack_mb(&self) -> u32 {
        0
    }

    fn counted(&mut self) -> Result<Counted, Lacks> {
        Ok(COUNTED)
    }

    fn commit(&mut self) -> Result<(u32, u32), Lacks> {
        Ok((COMMIT_LIMIT_MB, COMMITTED_MB))
    }

    fn pages_in(&mut self, kb: u32, over: Duration) -> Result<(), Lacks> {
        self.majfaults += u64::from(kb / KB_PER_FAULT);
        write_vmstat(&self.root, self.majfaults);
        self.clock.advance(over);
        Ok(())
    }

    fn start(&mut self, programs: &[Program]) -> Result<(), Lacks> {
        for program in programs {
            let (pid, parent) = (self.next_pid, if program.eileens { EILEEN } else { SESSION });
            self.next_pid += 1;
            let rss_kb = u64::from(program.resident_mb) * 1_024;
            let name = program.name;
            let status =
                format!("Name:\t{name}\nPid:\t{pid}\nPPid:\t{parent}\nVmRSS:\t{rss_kb} kB\n");
            let dir = self.root.join("proc").join(pid.to_string());
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("status"), status).unwrap();
        }
        Ok(())
    }
}

#[test]
fn sample_gives_the_available_memory_the_os_counts() {
    let mut stage = OnAFixture::new("conformance_memory_available");
    let verdict = suite::sample_gives_the_available_memory_the_os_counts(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "MemAvailable");
}

#[test]
fn sample_gives_the_commit_limit_minus_the_commit_charge() {
    let mut stage = OnAFixture::new("conformance_memory_commit");
    let verdict = suite::sample_gives_the_commit_limit_minus_the_commit_charge(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "CommitLimit less Committed_AS, under strict overcommit");
}

#[test]
fn sample_gives_the_hard_fault_paging_rate() {
    let mut stage = OnAFixture::new("conformance_memory_paging");
    let verdict = suite::sample_gives_the_hard_fault_paging_rate(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "pgmajfault's growth, 4 KB a fault, over the clock's time");
}

#[test]
fn sample_names_the_biggest_process_that_is_not_eileens() {
    let mut stage = OnAFixture::new("conformance_memory_largest");
    let verdict = suite::sample_names_the_biggest_process_that_is_not_eileens(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the biggest VmRSS outside the tree under pid 5000");
}
