//! The conformance suite of `SystemMemory` (BUILD.md sections 2.5 and 3.4; docs/LINUX.md section
//! 6): one case per field of the sample that its docs define (`MemoryPressure` in
//! `eileen-contracts`), each named after its rule and citing its source, generic over the trait and
//! run on a [`MemoryStage`], the place it runs in. It names no type of any one OS and takes and
//! gives plain data, so it moves to `eileen-platform` unchanged, for every implementation to run.
//!
//! A case ends at the first step that breaks its rule or that its stage lacks. Two of the
//! sample's rules have no case of their own, since the docs leave them open (finding CS7 in
//! docs/wp/WP10-linux.md): what a sample taken sooner than 30 s after the one before covers, which
//! the paging case leaves aside by sampling 30 s apart, and who fills `paging_limit_kb_s`, which
//! the runtime's sampler sets over whatever the implementation gave.

use std::time::Duration;

use eileen_platform::SystemMemory;

use super::verdict::{Lacks, Verdict, check, failed, verdict};

/// A program that runs on the stage's machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Program {
    /// Its name, as the OS gives it.
    pub name: &'static str,
    /// Its working set (its resident memory), MB.
    pub resident_mb: u32,
    /// Whether it is Eileen's own: the process that samples, or one it started.
    pub eileens: bool,
}

/// The machine's memory as the OS counts it, MB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counted {
    /// Total physical memory.
    pub total_mb: u32,
    /// The memory available to new work without paging: Windows' free and standby lists, Linux's
    /// `MemAvailable`.
    pub available_mb: u32,
}

/// Where a case runs: the implementation, and the machine around it, which the stage counts as
/// its OS does, and drives as its programs would.
pub trait MemoryStage {
    /// The implementation under test.
    type Memory: SystemMemory;

    /// The implementation.
    fn memory(&self) -> &Self::Memory;

    /// How far a figure of a sample may be from the stage's count taken beside it, MB: 0 where
    /// the stage holds the machine still, more on a live machine, whose memory moves between the
    /// two.
    fn slack_mb(&self) -> u32;

    /// The machine's memory as the OS counts it now.
    fn counted(&mut self) -> Result<Counted, Lacks>;

    /// The commit limit the OS enforces, past which allocations fail, and the commit charge now,
    /// MB. A stage whose OS enforces no commit limit lacks it.
    fn commit(&mut self) -> Result<(u32, u32), Lacks>;

    /// The OS reads `kb` KB from disk on hard faults while the stage's time moves on by `over`,
    /// and nothing else pages meanwhile.
    fn pages_in(&mut self, kb: u32, over: Duration) -> Result<(), Lacks>;

    /// The programs start, beside what runs already, each bigger than anything there.
    fn start(&mut self, programs: &[Program]) -> Result<(), Lacks>;
}

/// What the paging case has the OS read in each window, KB.
const PAGED_KB: u32 = 6_000;

/// The window the paging case samples across: the 30 s of `paging_kb_s`'s doc.
const WINDOW: Duration = Duration::from_secs(30);

/// The biggest program that is not Eileen's, of those the largest-process case starts.
const BIGGEST: Program = Program { name: "resolve", resident_mb: 5_000, eileens: false };

/// The programs the largest-process case starts: one of Eileen's, the biggest of all, and two
/// others, the biggest of them [`BIGGEST`].
const PROGRAMS: [Program; 3] = [
    Program { name: "eileen-worker", resident_mb: 6_000, eileens: true },
    BIGGEST,
    Program { name: "notes", resident_mb: 300, eileens: false },
];

/// `available_mb`: "available physical memory (free plus standby), MB". The sample gives the
/// memory the OS counts as available, within the stage's slack, and no more than the machine has.
pub fn sample_gives_the_available_memory_the_os_counts<S: MemoryStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let sample = stage.memory().sample().map_err(failed("sample"))?;
        let counted = stage.counted()?;
        let (available, slack) = (sample.available_mb, stage.slack_mb());
        check(available <= counted.total_mb, || {
            format!("{available} MB available of {} MB in all", counted.total_mb)
        })?;
        check(available.abs_diff(counted.available_mb) <= slack, || {
            format!("{available} MB available where the OS counts {counted:?}, slack {slack} MB")
        })
    })
}

/// `commit_headroom_mb`: "The commit limit minus the commit charge, MB", on an OS that enforces
/// its commit limit (Linux enforces it only under strict overcommit: the proposed record "Linux
/// commit headroom follows `vm.overcommit_memory`" in docs/wp/WP10-linux.md).
pub fn sample_gives_the_commit_limit_minus_the_commit_charge<S: MemoryStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let sample = stage.memory().sample().map_err(failed("sample"))?;
        let (limit, charge) = stage.commit()?;
        let (headroom, slack) = (sample.commit_headroom_mb, stage.slack_mb());
        let expected = limit.saturating_sub(charge);
        check(headroom.abs_diff(expected) <= slack, || {
            format!("{headroom} MB of headroom under a {limit} MB limit and {charge} MB charged")
        })
    })
}

/// `paging_kb_s`: "The hard-fault paging rate over the last 30 s", in KB/s. What the OS read on
/// hard faults over a 30 s window, over the window's seconds; and a window with none gives 0, so
/// it is a rate, not a count. The samples are 30 s apart, where "the last 30 s" and "since the
/// sample before" agree (CS7).
pub fn sample_gives_the_hard_fault_paging_rate<S: MemoryStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        // The sample the first window starts from.
        stage.memory().sample().map_err(failed("sample"))?;
        let window_s = u32::try_from(WINDOW.as_secs()).unwrap_or(u32::MAX);
        for (kb, what) in [(PAGED_KB, "a window that paged"), (0, "a window with no paging")] {
            stage.pages_in(kb, WINDOW)?;
            let paging = stage.memory().sample().map_err(failed("sample"))?.paging_kb_s;
            let rate = kb / window_s;
            check(paging == rate, || {
                format!("{what} ({kb} KB in {window_s} s) gave {paging} KB/s, not {rate}")
            })?;
        }
        Ok(())
    })
}

/// `largest_process`: "The biggest process that is not Eileen's, and its working set in MB".
/// With a program of Eileen's the biggest of all, the sample names the biggest of the others,
/// with its working set within the stage's slack.
pub fn sample_names_the_biggest_process_that_is_not_eileens<S: MemoryStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        stage.start(&PROGRAMS)?;
        let sample = stage.memory().sample().map_err(failed("sample"))?;
        let named = sample.largest_process.as_ref().map(|(name, mb)| (name.get().as_str(), *mb));
        let slack = stage.slack_mb();
        let kept = named.is_some_and(|(name, mb)| {
            name == BIGGEST.name && mb.abs_diff(BIGGEST.resident_mb) <= slack
        });
        check(kept, || format!("the sample named {named:?}, not {BIGGEST:?}"))
    })
}
