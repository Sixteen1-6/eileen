//! The `SystemMemory` suite (`tests/conformance/system_memory.rs`) on `LinuxSystemMemory` over the
//! runner's own machine, with this process as the root of Eileen's tree. The stage counts the
//! machine's memory from `/proc/meminfo` beside each sample, within 512 MB, since a live machine's
//! memory moves between the two reads, and changes nothing. What it lacks the machine lacks: hard
//! faults and programs of the stage's own making, and on a kernel that overcommits (the default),
//! a commit limit it enforces.

use std::time::Duration;

use eileen_shell_linux::LinuxSystemMemory;

use super::judged;
use super::verdict::{self, Lacks, Verdict};
use suite::{Counted, MemoryStage, Program};

#[path = "../../../conformance/system_memory.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;

/// How far a sample's figure may be from the stage's count beside it, MB.
const SLACK_MB: u32 = 512;

/// What the stage lacks, as the cases' verdicts name it.
const OVERCOMMITS: &str = "a commit limit the OS enforces: the kernel overcommits \
                           (vm.overcommit_memory 0 or 1), and enforces CommitLimit only under \
                           strict overcommit";
const NO_FAULTS: &str = "hard faults of the stage's making: the machine pages as its programs do";
const NO_PROGRAMS: &str = "programs of the stage's making: the machine runs what it runs";

/// `LinuxSystemMemory` on the runner's machine.
struct ThisMachine {
    memory: LinuxSystemMemory,
}

impl ThisMachine {
    fn new() -> Self {
        Self { memory: LinuxSystemMemory::system().unwrap() }
    }
}

/// The `/proc/meminfo` field `name`, MB.
fn meminfo_mb(name: &str) -> u32 {
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap();
    let kb: u64 = meminfo
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(':')?.split_whitespace().next())
        .unwrap()
        .parse()
        .unwrap();
    u32::try_from(kb / 1_024).unwrap()
}

/// Whether the kernel enforces `CommitLimit`: strict overcommit.
fn strict_overcommit() -> bool {
    std::fs::read_to_string("/proc/sys/vm/overcommit_memory").unwrap().trim() == "2"
}

impl MemoryStage for ThisMachine {
    type Memory = LinuxSystemMemory;

    fn memory(&self) -> &LinuxSystemMemory {
        &self.memory
    }

    fn slack_mb(&self) -> u32 {
        SLACK_MB
    }

    fn counted(&mut self) -> Result<Counted, Lacks> {
        Ok(Counted { total_mb: meminfo_mb("MemTotal"), available_mb: meminfo_mb("MemAvailable") })
    }

    fn commit(&mut self) -> Result<(u32, u32), Lacks> {
        if !strict_overcommit() {
            return Err(Lacks(OVERCOMMITS));
        }
        Ok((meminfo_mb("CommitLimit"), meminfo_mb("Committed_AS")))
    }

    fn pages_in(&mut self, _kb: u32, _over: Duration) -> Result<(), Lacks> {
        Err(Lacks(NO_FAULTS))
    }

    fn start(&mut self, _programs: &[Program]) -> Result<(), Lacks> {
        Err(Lacks(NO_PROGRAMS))
    }
}

#[test]
fn sample_gives_the_available_memory_the_os_counts() {
    let found = suite::sample_gives_the_available_memory_the_os_counts(&mut ThisMachine::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn sample_gives_the_commit_limit_minus_the_commit_charge() {
    let mut stage = ThisMachine::new();
    let found = suite::sample_gives_the_commit_limit_minus_the_commit_charge(&mut stage);
    let expected =
        if strict_overcommit() { Verdict::Kept } else { Verdict::Unchecked(OVERCOMMITS) };
    judged(&found, &expected);
}

#[test]
fn sample_gives_the_hard_fault_paging_rate() {
    let found = suite::sample_gives_the_hard_fault_paging_rate(&mut ThisMachine::new());
    judged(&found, &Verdict::Unchecked(NO_FAULTS));
}

#[test]
fn sample_names_the_biggest_process_that_is_not_eileens() {
    let mut stage = ThisMachine::new();
    let found = suite::sample_names_the_biggest_process_that_is_not_eileens(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_PROGRAMS));
}
