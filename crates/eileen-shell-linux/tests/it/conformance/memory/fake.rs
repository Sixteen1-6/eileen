//! The suite on `FakeSystemMemory`, which reads no OS: it gives back the samples a test queues.
//! So the stage stands in for an OS that enforces its commit limit, and queues the sample its
//! state gives under `MemoryPressure`'s docs each time the state changes. A case here shows that
//! the fake carries what a rule asks and that the suite passes an implementation that keeps it;
//! the rules' own substance is the backend's run (`linux`).

use std::time::Duration;

use eileen_contracts::ids::Personal;
use eileen_contracts::jobs::MemoryPressure;
use eileen_platform::{FakeSystemMemory, SystemMemory};

use super::suite::{self, Counted, MemoryStage, Program};
use super::verdict::{Lacks, Verdict};

/// The stage's OS: its memory, MB, the paging rate since the last change, KB/s, and its programs.
#[derive(Debug)]
struct Os {
    counted: Counted,
    commit_limit_mb: u32,
    committed_mb: u32,
    paging_kb_s: u32,
    programs: Vec<Program>,
}

/// `FakeSystemMemory`, with the OS the stage stands in for.
#[derive(Debug)]
struct OnTheFake {
    memory: FakeSystemMemory,
    os: Os,
}

impl OnTheFake {
    fn new() -> Self {
        let os = Os {
            counted: Counted { total_mb: 16_384, available_mb: 9_630 },
            commit_limit_mb: 12_288,
            committed_mb: 11_264,
            paging_kb_s: 0,
            programs: vec![Program { name: "gnome-shell", resident_mb: 400, eileens: false }],
        };
        let stage = Self { memory: FakeSystemMemory::default(), os };
        stage.show();
        stage
    }

    /// Queues the sample the OS's state gives, which the fake repeats until the next. An OS
    /// gives its state now, so a sample queued before and still unread is taken off first: the
    /// stage keeps at most one queued, so one read takes it, or repeats the last if none is.
    fn show(&self) {
        let _unread = self.memory.sample();
        let largest = self.os.programs.iter().filter(|program| !program.eileens);
        let largest = largest.max_by_key(|program| program.resident_mb);
        self.memory.push(MemoryPressure {
            available_mb: self.os.counted.available_mb,
            commit_headroom_mb: self.os.commit_limit_mb - self.os.committed_mb,
            paging_kb_s: self.os.paging_kb_s,
            paging_limit_kb_s: 0,
            largest_process: largest
                .map(|program| (Personal::new(program.name.to_owned()), program.resident_mb)),
        });
    }
}

impl MemoryStage for OnTheFake {
    type Memory = FakeSystemMemory;

    fn memory(&self) -> &FakeSystemMemory {
        &self.memory
    }

    fn slack_mb(&self) -> u32 {
        0
    }

    fn counted(&mut self) -> Result<Counted, Lacks> {
        Ok(self.os.counted)
    }

    fn commit(&mut self) -> Result<(u32, u32), Lacks> {
        Ok((self.os.commit_limit_mb, self.os.committed_mb))
    }

    fn pages_in(&mut self, kb: u32, over: Duration) -> Result<(), Lacks> {
        let over_s = u32::try_from(over.as_secs()).unwrap();
        self.os.paging_kb_s = kb / over_s;
        self.show();
        Ok(())
    }

    fn start(&mut self, programs: &[Program]) -> Result<(), Lacks> {
        self.os.programs.extend_from_slice(programs);
        self.show();
        Ok(())
    }
}

#[test]
fn sample_gives_the_available_memory_the_os_counts() {
    let verdict = suite::sample_gives_the_available_memory_the_os_counts(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the queued sample's available memory");
}

#[test]
fn sample_gives_the_commit_limit_minus_the_commit_charge() {
    let mut stage = OnTheFake::new();
    let verdict = suite::sample_gives_the_commit_limit_minus_the_commit_charge(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the queued sample's headroom");
}

#[test]
fn sample_gives_the_hard_fault_paging_rate() {
    let verdict = suite::sample_gives_the_hard_fault_paging_rate(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "each window's sample, in the order queued");
}

#[test]
fn sample_names_the_biggest_process_that_is_not_eileens() {
    let mut stage = OnTheFake::new();
    let verdict = suite::sample_names_the_biggest_process_that_is_not_eileens(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the last queued sample, repeated");
}
