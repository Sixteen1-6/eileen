//! Admission: the pure rules that decide from memory samples whether a build may start.
//!
//! Section 6.1 rule 1, as functions of samples so tests drive them with fake memory:
//!
//! - **Slot 0's rule** ([`decide_slot0`]), for a build that starts while no other build holds
//!   a slot, admits it when commit headroom, minus the build's own estimated commit (1 GB plus
//!   0.5 GB per compile job of the ticket), stays at or above the floor over the last 30 s, and
//!   the 30 s paging average is at or under the slot-0 limit, whatever the available figure.
//! - **Slot 1's rule**, the second-build rule ([`decide_second_build`]), for a build that
//!   starts while others hold slots (whichever index is free: slot 0's build may finish
//!   while slot 1's runs), admits it only when available memory is at least 1.5 GB plus
//!   0.5 GB per compile job, the same headroom rule holds, and the running builds have been
//!   sampled past their peak (their memory has stopped rising for 30 s).
//! - **The room rule**, on a computer with at least 32 GB ([`Capacity::roomy`]): the wait for
//!   the peak is there because the running build's coming memory is unknown, so there is none
//!   when available memory and commit headroom both cover the whole estimate of every running
//!   build, as if none of it were in use yet, this build's own and the floor.
//! - The ticket's job count is [`jobs_for`]: `min(6, max(2, floor((available_gb - 1.5) /
//!   0.5)))`, ceiling 8 for exclusive work, and from WP0 phase B never above the PC's logical
//!   core count ([`logical_cores`]), which no memory figure changes (sections 2.16 and 6.1);
//!   it never falls as memory rises. A build beside others gets at most the cores they leave,
//!   each counted at the most jobs a build gets, since the holder record names no job count.

use std::fmt;

use crate::capacity::{Capacity, MAX_JOBS};
use crate::disk::MIN_FREE_DISK_GB;
use crate::samples::{Baseline, Sample};

/// The slot-0 paging limit until the baseline exists, KB/s.
pub const DEFAULT_SLOT0_PAGING_KB_S: u32 = 5_000;
/// The re-check paging limit until the baseline exists, KB/s.
pub const DEFAULT_RECHECK_PAGING_KB_S: u32 = 20_000;
/// The headroom floor until the baseline exists, MB.
pub const DEFAULT_HEADROOM_FLOOR_MB: u32 = 2_048;
/// The window the rules look at, ms.
pub const WINDOW_MS: u64 = 30_000;
/// The newest sample of a usable window is younger than this, ms.
pub const FRESH_MS: u64 = 10_000;
/// How often a waiting guard samples, ms.
pub const SAMPLE_EVERY_MS: u64 = 5_000;
/// A window covers 30 s when its oldest sample is at least this old (one sampling interval
/// of slack), ms.
pub const COVERED_MS: u64 = WINDOW_MS - SAMPLE_EVERY_MS;

/// The limits the rules use: the baseline's, or the code defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    /// The slot-0 paging limit, KB/s.
    pub slot0_paging_kb_s: u32,
    /// The re-check paging limit, KB/s.
    pub recheck_paging_kb_s: u32,
    /// The one headroom floor for admission and the re-check, MB.
    pub headroom_floor_mb: u32,
    /// Whether they came from `buildguard.toml`.
    pub from_baseline: bool,
}

impl Thresholds {
    /// The code defaults: 5,000 KB/s for slot 0, 20,000 KB/s for the re-check, a 2 GB floor.
    pub const DEFAULT: Self = Self {
        slot0_paging_kb_s: DEFAULT_SLOT0_PAGING_KB_S,
        recheck_paging_kb_s: DEFAULT_RECHECK_PAGING_KB_S,
        headroom_floor_mb: DEFAULT_HEADROOM_FLOOR_MB,
        from_baseline: false,
    };

    /// The baseline's thresholds when there is one, else the defaults.
    #[must_use]
    pub const fn from_baseline(baseline: Option<&Baseline>) -> Self {
        match baseline {
            Some(b) => Self {
                slot0_paging_kb_s: b.slot0_paging_kb_s,
                recheck_paging_kb_s: b.recheck_paging_kb_s,
                headroom_floor_mb: b.headroom_floor_mb,
                from_baseline: true,
            },
            None => Self::DEFAULT,
        }
    }
}

/// The most compile jobs exclusive work gets.
const MAX_EXCLUSIVE_JOBS: u32 = 8;

/// The builds that run while another asks to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Running {
    /// How many there are, at least one.
    pub builds: u32,
    /// Whether all of them are past their memory peak ([`past_peak`]).
    pub past_peak: bool,
}

/// The compile jobs a ticket gets at `avail_mb` of available memory, never more than
/// `logical_cores` (at least one) when the core count is known.
#[must_use]
pub fn jobs_for(avail_mb: u32, exclusive: bool, logical_cores: Option<u32>) -> u32 {
    let cap = if exclusive { MAX_EXCLUSIVE_JOBS } else { MAX_JOBS };
    let by_memory = (avail_mb.saturating_sub(1_536) / 512).clamp(2, cap);
    cap_jobs(by_memory, logical_cores)
}

/// A nested command can have fewer processors available than its slot holder.
pub(crate) fn cap_jobs(jobs: u32, logical_cores: Option<u32>) -> u32 {
    logical_cores.map_or(jobs, |cores| jobs.min(cores.max(1)))
}

/// The PC's logical processors as this process may use them
/// ([`std::thread::available_parallelism`]); `None` when the OS does not say.
#[must_use]
pub fn logical_cores() -> Option<u32> {
    let cores = std::thread::available_parallelism().ok()?;
    u32::try_from(cores.get()).ok()
}

/// A build's estimated commit, MB: 1 GB plus 0.5 GB per compile job.
#[must_use]
pub const fn estimated_commit_mb(jobs: u32) -> u32 {
    1_024_u32.saturating_add(jobs.saturating_mul(512))
}

/// The available memory a second build needs, MB (slot 1's rule in section 6.1, applied to
/// whichever slot is free): 1.5 GB plus 0.5 GB per compile job.
#[must_use]
pub const fn second_build_needs_mb(jobs: u32) -> u32 {
    1_536_u32.saturating_add(jobs.saturating_mul(512))
}

/// What the last 30 s of samples say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    /// Samples in the window.
    pub count: usize,
    /// The newest sample's age, ms.
    pub newest_age_ms: u64,
    /// The oldest sample's age, ms.
    pub oldest_age_ms: u64,
    /// The average paging rate, KB/s.
    pub avg_paging_kb_s: u32,
    /// The lowest headroom, MB.
    pub min_headroom_mb: u32,
    /// The newest sample's available memory, MB.
    pub latest_avail_mb: u32,
    /// The newest sample's headroom, MB.
    pub latest_headroom_mb: u32,
}

impl View {
    /// The samples of the 30 s before `now_ms`; `None` when there are none.
    #[must_use]
    pub fn of(samples: &[Sample], now_ms: u64) -> Option<Self> {
        let from = now_ms.saturating_sub(WINDOW_MS);
        let mut window: Vec<&Sample> =
            samples.iter().filter(|s| s.at_ms >= from && s.at_ms <= now_ms).collect();
        window.sort_by_key(|s| s.at_ms);
        let newest = *window.last()?;
        let oldest = *window.first()?;
        let count = window.len();
        let total: u64 = window.iter().map(|s| u64::from(s.paging_kb_s)).sum();
        let avg = total / u64::try_from(count).unwrap_or(1).max(1);
        Some(Self {
            count,
            newest_age_ms: now_ms - newest.at_ms,
            oldest_age_ms: now_ms - oldest.at_ms,
            avg_paging_kb_s: u32::try_from(avg).unwrap_or(u32::MAX),
            min_headroom_mb: window.iter().map(|s| s.headroom_mb).min().unwrap_or(0),
            latest_avail_mb: newest.avail_mb,
            latest_headroom_mb: newest.headroom_mb,
        })
    }

    /// True when the samples cover the last 30 s and the newest is under 10 s old, so a
    /// command can decide at once without sampling for itself.
    #[must_use]
    pub const fn covers(&self) -> bool {
        self.newest_age_ms < FRESH_MS && self.oldest_age_ms >= COVERED_MS
    }
}

/// Why a slot was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// Commit headroom minus the build's estimate would fall under the floor.
    Headroom {
        /// The lowest headroom in the window, MB.
        headroom_mb: u32,
        /// The build's estimated commit, MB.
        estimate_mb: u32,
        /// The floor, MB.
        floor_mb: u32,
    },
    /// The 30 s paging average is over the limit.
    Paging {
        /// The average, KB/s.
        avg_kb_s: u32,
        /// The limit, KB/s.
        limit_kb_s: u32,
    },
    /// A second build (slot 1's rule, whichever slot is free) needs more available memory.
    SecondBuildMemory {
        /// Available memory, MB.
        avail_mb: u32,
        /// What it needs, MB.
        needs_mb: u32,
    },
    /// A second build waits until the running build is past its peak.
    SecondBuildBeforePeak,
    /// The running builds may use every logical processor between them.
    CoresTaken {
        /// The PC's logical processors.
        cores: u32,
    },
    /// The running build's lock is held but its holder record is not there (a take in progress
    /// or another command's brief probe), so its start is unknown and the next tick decides.
    HolderUnknown,
    /// Every slot is held (or, for exclusive work, at least one is), or exclusive work runs.
    SlotsTaken,
    /// On a roomy computer, a command that has waited longer is next in line for a slot.
    InLine,
    /// Another desktop test or manual desktop session holds `desktop.lock`.
    DesktopTaken,
    /// The volume has less than 20 GB free.
    Disk {
        /// Free space, GB.
        free_gb: u64,
    },
    /// The samples do not cover 30 s yet.
    Sampling,
    /// A re-check during the build found memory too tight to launch the next cargo.
    Recheck(Box<Self>),
    /// Reading memory failed.
    Unreadable(String),
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Headroom { headroom_mb, estimate_mb, floor_mb } => write!(
                f,
                "commit headroom {headroom_mb} MB minus this build's {estimate_mb} MB is under the {floor_mb} MB floor"
            ),
            Self::Paging { avg_kb_s, limit_kb_s } => {
                write!(
                    f,
                    "paging averaged {avg_kb_s} KB/s over 30 s, over the {limit_kb_s} KB/s limit"
                )
            }
            Self::SecondBuildMemory { avail_mb, needs_mb } => {
                write!(f, "a second build needs {needs_mb} MB available and {avail_mb} MB is")
            }
            Self::SecondBuildBeforePeak => {
                f.write_str("a second build waits until the running build is past its memory peak")
            }
            Self::CoresTaken { cores } => {
                write!(f, "the running builds may use all {cores} logical processors")
            }
            Self::HolderUnknown => f.write_str(
                "the running build's holder record is not written yet, so its start is unknown",
            ),
            Self::SlotsTaken => f.write_str("the build slots are taken"),
            Self::InLine => f.write_str("a command that has waited longer is next in line"),
            Self::DesktopTaken => f.write_str("another desktop session holds desktop.lock"),
            Self::Disk { free_gb } => {
                write!(f, "only {free_gb} GB of disk is free; builds need {MIN_FREE_DISK_GB} GB")
            }
            Self::Sampling => f.write_str("sampling memory for 30 s"),
            Self::Recheck(inner) => write!(f, "re-check before the next cargo: {inner}"),
            Self::Unreadable(why) => write!(f, "memory could not be read: {why}"),
        }
    }
}

/// An admission decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Admitted with this many compile jobs.
    Admit {
        /// The ticket's job count.
        jobs: u32,
    },
    /// Refused.
    Refuse(Reason),
}

/// The headroom rule every build meets, in whichever slot.
const fn headroom_ok(view: &View, jobs: u32, t: &Thresholds) -> Result<(), Reason> {
    let estimate_mb = estimated_commit_mb(jobs);
    if view.min_headroom_mb.saturating_sub(estimate_mb) < t.headroom_floor_mb
        || view.min_headroom_mb < estimate_mb
    {
        return Err(Reason::Headroom {
            headroom_mb: view.min_headroom_mb,
            estimate_mb,
            floor_mb: t.headroom_floor_mb,
        });
    }
    Ok(())
}

/// The paging rule.
const fn paging_ok(view: &View, t: &Thresholds) -> Result<(), Reason> {
    if view.avg_paging_kb_s > t.slot0_paging_kb_s {
        return Err(Reason::Paging {
            avg_kb_s: view.avg_paging_kb_s,
            limit_kb_s: t.slot0_paging_kb_s,
        });
    }
    Ok(())
}

/// Slot 0's rule, for a build that starts while no other build holds a slot, on a PC with
/// `cores` logical processors when known.
#[must_use]
pub fn decide_slot0(view: &View, t: &Thresholds, cores: Option<u32>) -> Decision {
    let jobs = jobs_for(view.latest_avail_mb, false, cores);
    match headroom_ok(view, jobs, t).and_then(|()| paging_ok(view, t)) {
        Ok(()) => Decision::Admit { jobs },
        Err(reason) => Decision::Refuse(reason),
    }
}

/// Whether `view` covers the whole estimate of every running build, this one's and the floor.
/// What the running builds already use is missing from the figures and is counted again here,
/// so the answer errs towards waiting. Both figures must cover it: on Windows commit headroom
/// can be the lower one while standby memory is plentiful.
const fn has_room(view: &View, builds: u32, jobs: u32, t: &Thresholds) -> bool {
    let running = builds.saturating_mul(estimated_commit_mb(MAX_JOBS));
    let needs =
        running.saturating_add(estimated_commit_mb(jobs)).saturating_add(t.headroom_floor_mb);
    view.latest_avail_mb >= needs && view.min_headroom_mb >= needs
}

/// The second-build rule (slot 1's rule in section 6.1), for a build that starts while others
/// hold slots, whichever slot is free, with the room rule on a computer that has it. The jobs
/// of all builds together never exceed the logical processors: the running ones are counted at
/// [`MAX_JOBS`] each, and a build none are left for waits.
#[must_use]
pub fn decide_second_build(
    view: &View,
    running: Running,
    t: &Thresholds,
    capacity: &Capacity,
) -> Decision {
    let taken = running.builds.saturating_mul(MAX_JOBS);
    let left = capacity.logical_cores().map(|cores| cores.saturating_sub(taken));
    if let (Some(0), Some(cores)) = (left, capacity.logical_cores()) {
        return Decision::Refuse(Reason::CoresTaken { cores });
    }
    let jobs = jobs_for(view.latest_avail_mb, false, left);
    let needs_mb = second_build_needs_mb(jobs);
    if view.latest_avail_mb < needs_mb {
        let avail_mb = view.latest_avail_mb;
        return Decision::Refuse(Reason::SecondBuildMemory { avail_mb, needs_mb });
    }
    if let Err(reason) = headroom_ok(view, jobs, t) {
        return Decision::Refuse(reason);
    }
    let room = capacity.roomy() && has_room(view, running.builds, jobs, t);
    if !room && !running.past_peak {
        return Decision::Refuse(Reason::SecondBuildBeforePeak);
    }
    Decision::Admit { jobs }
}

/// Exclusive work's rule (every slot free): slot 0's rule and slot 1's memory requirement,
/// with the job ceiling at 8, on a PC with `cores` logical processors when known.
#[must_use]
pub fn decide_exclusive(view: &View, t: &Thresholds, cores: Option<u32>) -> Decision {
    let jobs = jobs_for(view.latest_avail_mb, true, cores);
    let needs_mb = second_build_needs_mb(jobs);
    if view.latest_avail_mb < needs_mb {
        let avail_mb = view.latest_avail_mb;
        return Decision::Refuse(Reason::SecondBuildMemory { avail_mb, needs_mb });
    }
    match headroom_ok(view, jobs, t).and_then(|()| paging_ok(view, t)) {
        Ok(()) => Decision::Admit { jobs },
        Err(reason) => Decision::Refuse(reason),
    }
}

/// The re-check while a build runs: too tight while the 30 s paging average is over the
/// re-check limit or headroom is under the floor.
#[must_use]
pub const fn recheck(view: &View, t: &Thresholds) -> Option<Reason> {
    if view.avg_paging_kb_s > t.recheck_paging_kb_s {
        return Some(Reason::Paging {
            avg_kb_s: view.avg_paging_kb_s,
            limit_kb_s: t.recheck_paging_kb_s,
        });
    }
    if view.latest_headroom_mb < t.headroom_floor_mb {
        return Some(Reason::Headroom {
            headroom_mb: view.latest_headroom_mb,
            estimate_mb: 0,
            floor_mb: t.headroom_floor_mb,
        });
    }
    None
}

/// Whether the build that started at `started_ms` is past its memory peak at `now_ms`: it
/// has been sampled for more than 30 s, and no sample in the last 30 s set a new low of
/// available memory.
#[must_use]
pub fn past_peak(samples: &[Sample], started_ms: u64, now_ms: u64) -> bool {
    let split = now_ms.saturating_sub(WINDOW_MS);
    let during: Vec<&Sample> =
        samples.iter().filter(|s| s.at_ms >= started_ms && s.at_ms <= now_ms).collect();
    let before = during.iter().filter(|s| s.at_ms < split).map(|s| s.avail_mb).min();
    let recent = during.iter().filter(|s| s.at_ms >= split).map(|s| s.avail_mb).min();
    match (before, recent) {
        (Some(before), Some(recent)) => recent >= before,
        (Some(_), None) | (None, _) => false,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use proptest::prelude::*;

    use super::{
        Decision, Reason, Running, Thresholds, View, decide_second_build, decide_slot0, jobs_for,
        past_peak,
    };
    use crate::capacity::Capacity;
    use crate::memory::MacPages;
    use crate::samples::{Sample, Source};

    fn sample(at_ms: u64, avail_mb: u32, headroom_mb: u32, paging_kb_s: u32) -> Sample {
        Sample { at_ms, avail_mb, headroom_mb, paging_kb_s, slot_held: false, src: Source::Guard }
    }

    fn view(avail_mb: u32, headroom_mb: u32, paging_kb_s: u32) -> View {
        let samples: Vec<Sample> = (0..7)
            .map(|i| sample(100_000 + i * 5_000, avail_mb, headroom_mb, paging_kb_s))
            .collect();
        View::of(&samples, 130_001).unwrap()
    }

    fn macos_slot0(pages: &MacPages, seconds: u64, free_swap: u64) -> Decision {
        let swap = [4 << 30, free_swap, (4 << 30) - free_swap, 16_384];
        let s = pages
            .sample(&MacPages::default(), Duration::from_secs(seconds), 16_384, 64 << 30, Ok(swap))
            .unwrap();
        decide_slot0(&view(s.avail_mb, s.headroom_mb, s.paging_kb_s), &Thresholds::DEFAULT, None)
    }

    #[test]
    fn macos_slot0_refuses_swapins_with_no_pageouts() {
        let pages = MacPages { free: 524_288, swapins: 654_235, ..MacPages::default() };
        assert_eq!(
            macos_slot0(&pages, 30, 0),
            Decision::Refuse(Reason::Paging { avg_kb_s: 348_925, limit_kb_s: 5_000 }),
            "swap reads alone can exceed the paging limit"
        );
    }

    #[test]
    fn macos_slot0_counts_purgeable_pages_once_at_the_headroom_floor() {
        // Of 1,536 MiB inactive, 1,280 MiB are file-backed and 256 MiB are purgeable.
        let pages =
            MacPages { free: 16_384, external: 81_920, purgeable: 16_384, ..MacPages::default() };
        assert_eq!(
            macos_slot0(&pages, 5, 2 << 30),
            Decision::Refuse(Reason::Headroom {
                headroom_mb: 3_840,
                estimate_mb: 2_048,
                floor_mb: 2_048,
            }),
            "counting the purgeable 256 MiB twice would admit two jobs"
        );
    }

    #[test]
    fn macos_slot0_checks_both_free_swap_and_swapins() {
        let decide = |free_swap, swapins| {
            let pages = MacPages { free: 131_072, swapins, ..MacPages::default() };
            macos_slot0(&pages, 5, free_swap)
        };
        assert_eq!(decide(2 << 30, 1_562), Decision::Admit { jobs: 2 }, "at the headroom floor");
        assert!(
            matches!(decide(2 << 30, 1_563), Decision::Refuse(Reason::Paging { .. })),
            "one more swapin puts the average over 5,000 KB/s"
        );
        assert!(
            matches!(decide((2 << 30) - 1, 0), Decision::Refuse(Reason::Headroom { .. })),
            "one byte less would leave less than 2 GB after the build"
        );
    }

    #[test]
    fn jobs_are_two_up_to_two_and_a_half_gigabytes() {
        let gb = |tenths: u32| tenths * 1024 / 10;
        assert_eq!(jobs_for(gb(20), false, None), 2, "2.0 GB");
        assert_eq!(jobs_for(gb(24), false, None), 2, "2.4 GB");
        assert_eq!(jobs_for(gb(25), false, None), 2, "2.5 GB");
        assert_eq!(jobs_for(gb(30), false, None), 3, "3.0 GB");
        assert_eq!(jobs_for(gb(45), false, None), 6, "4.5 GB");
        assert_eq!(jobs_for(gb(90), false, None), 6, "capped at 6");
        assert_eq!(jobs_for(gb(90), true, None), 8, "8 when exclusive");
        assert_eq!(jobs_for(0, false, None), 2, "never under 2");
    }

    proptest! {
        #[test]
        fn jobs_never_fall_as_memory_rises(a: u32, b: u32, exclusive: bool) {
            let (low, high) = if a <= b { (a, b) } else { (b, a) };
            let (fewer, more) = (jobs_for(low, exclusive, None), jobs_for(high, exclusive, None));
            prop_assert!(fewer <= more, "monotonic: {fewer} then {more}");
        }

        #[test]
        fn jobs_never_exceed_logical_cores_and_never_fall_as_memory_rises(
            a in any::<u32>(),
            b in any::<u32>(),
            exclusive in any::<bool>(),
        ) {
            let (low, high) = if a <= b { (a, b) } else { (b, a) };
            for cores in [2, 4, 8, 22] {
                let fewer = jobs_for(low, exclusive, Some(cores));
                let more = jobs_for(high, exclusive, Some(cores));
                prop_assert!(more <= cores, "{more} jobs on {cores} logical processors");
                prop_assert!(fewer <= more, "monotonic on {cores} cores: {fewer} then {more}");
                prop_assert!(fewer >= 2, "never under 2 on {cores} cores");
            }
        }
    }

    #[test]
    fn a_four_core_pc_never_runs_six_compile_jobs() {
        let plenty = 9_000;
        assert_eq!(jobs_for(plenty, false, Some(4)), 4, "capped at the 4 logical processors");
        assert_eq!(jobs_for(plenty, true, Some(4)), 4, "exclusive work too");
        assert_eq!(jobs_for(plenty, false, Some(22)), 6, "22 leave the memory cap of 6");
        assert_eq!(jobs_for(plenty, true, Some(22)), 8, "and of 8 when exclusive");
        assert_eq!(jobs_for(plenty, false, Some(0)), 1, "a count of 0 still runs one job");
        assert_eq!(
            decide_slot0(&view(plenty, 20_000, 100), &Thresholds::DEFAULT, Some(4)),
            Decision::Admit { jobs: 4 },
            "slot 0 admits with the capped count"
        );
        assert!(super::logical_cores().is_some_and(|cores| cores >= 1), "this machine says");
    }

    #[test]
    fn slot0_admits_low_memory_with_low_paging() {
        // 1.3 GB available, 5.5 GB headroom, light paging: admitted with 2 jobs.
        assert_eq!(
            decide_slot0(&view(1_331, 5_632, 300), &Thresholds::DEFAULT, None),
            Decision::Admit { jobs: 2 },
            "admitted"
        );
    }

    #[test]
    fn slot0_refuses_high_paging_and_tight_headroom() {
        let high = decide_slot0(&view(1_331, 5_632, 9_000), &Thresholds::DEFAULT, None);
        assert!(matches!(high, Decision::Refuse(Reason::Paging { .. })), "{high:?}");
        // 2 jobs estimate 2 GB of commit; 3.9 GB of headroom minus that is under the 2 GB floor.
        let tight = decide_slot0(&view(1_331, 3_993, 100), &Thresholds::DEFAULT, None);
        assert!(
            matches!(tight, Decision::Refuse(Reason::Headroom { estimate_mb: 2_048, .. })),
            "{tight:?}"
        );
    }

    #[test]
    fn slot1_needs_memory_and_a_past_peak() {
        let decide = |avail_mb, past_peak| {
            let running = Running { builds: 1, past_peak };
            let small = Capacity::of(None, None);
            decide_second_build(&view(avail_mb, 9_000, 100), running, &Thresholds::DEFAULT, &small)
        };
        let low = decide(2_000, true);
        assert_eq!(
            low,
            Decision::Refuse(Reason::SecondBuildMemory { avail_mb: 2_000, needs_mb: 2_560 }),
            "below"
        );
        let early = decide(5_000, false);
        assert_eq!(early, Decision::Refuse(Reason::SecondBuildBeforePeak), "before the peak");
        assert!(matches!(decide(5_000, true), Decision::Admit { .. }), "admitted");
    }

    /// `gb` of memory as MB.
    const fn gb(gb: u32) -> u32 {
        gb * 1_024
    }

    /// The owner's PC: 16 GB and 22 logical processors.
    fn owners_pc() -> Capacity {
        Capacity::of(Some(gb(16)), Some(22))
    }

    #[test]
    fn with_room_for_every_whole_estimate_a_build_waits_for_no_peak() {
        let mac = Capacity::of(Some(gb(64)), Some(18));
        let decide = |builds, avail_mb, headroom_mb, capacity: &Capacity| {
            let running = Running { builds, past_peak: false };
            let view = view(avail_mb, headroom_mb, 100);
            decide_second_build(&view, running, &Thresholds::DEFAULT, capacity)
        };
        let peak = Decision::Refuse(Reason::SecondBuildBeforePeak);
        // Two whole estimates of 4 GB each and the 2 GB floor, then three and the floor.
        for (builds, needs_mb) in [(1, 10_240), (2, 14_336)] {
            let admitted = Decision::Admit { jobs: 6 };
            assert_eq!(decide(builds, needs_mb, needs_mb, &mac), admitted, "covered: {builds}");
            assert_eq!(decide(builds, needs_mb - 1, needs_mb, &mac), peak, "1 MB short: {builds}");
            assert_eq!(decide(builds, 60_000, needs_mb - 1, &mac), peak, "commit: {builds}");
        }
        assert_eq!(decide(1, 60_000, 60_000, &owners_pc()), peak, "a 16 GB PC always waits");
    }

    /// The second-build rule as it was while every computer had two slots.
    fn two_slot_rule(view: &View, past_peak: bool, cores: Option<u32>) -> Decision {
        let t = &Thresholds::DEFAULT;
        let jobs = jobs_for(view.latest_avail_mb, false, cores);
        let needs_mb = super::second_build_needs_mb(jobs);
        if view.latest_avail_mb < needs_mb {
            let avail_mb = view.latest_avail_mb;
            return Decision::Refuse(Reason::SecondBuildMemory { avail_mb, needs_mb });
        }
        if let Err(reason) = super::headroom_ok(view, jobs, t) {
            return Decision::Refuse(reason);
        }
        if !past_peak {
            return Decision::Refuse(Reason::SecondBuildBeforePeak);
        }
        Decision::Admit { jobs }
    }

    proptest! {
        #[test]
        fn a_16_gb_pc_decides_as_it_did_with_two_slots(
            avail_mb in 0..=gb(16),
            headroom_mb in 0..=gb(48),
            past_peak in any::<bool>(),
            // From 12 logical processors two builds of 6 jobs fit; the owner's PC has 22.
            cores in 12_u32..=64,
        ) {
            let view = view(avail_mb, headroom_mb, 100);
            let running = Running { builds: 1, past_peak };
            let capacity = Capacity::of(Some(gb(16)), Some(cores));
            let now = decide_second_build(&view, running, &Thresholds::DEFAULT, &capacity);
            prop_assert_eq!(now, two_slot_rule(&view, past_peak, Some(cores)));
            prop_assert_eq!(capacity.slots().count(), 2);
        }

        #[test]
        fn all_builds_together_never_have_more_jobs_than_the_cores(
            physical_mb in any::<u32>(),
            cores in 1_u32..=64,
            avail_mb in any::<u32>(),
        ) {
            let capacity = Capacity::of(Some(physical_mb), Some(cores));
            let view = view(avail_mb, u32::MAX, 100);
            let mut jobs = 0;
            for builds in 0..capacity.slots().count() {
                let builds = u32::try_from(builds).unwrap();
                let running = Running { builds, past_peak: true };
                let decision = if builds == 0 {
                    decide_slot0(&view, &Thresholds::DEFAULT, Some(cores))
                } else {
                    decide_second_build(&view, running, &Thresholds::DEFAULT, &capacity)
                };
                if let Decision::Admit { jobs: more } = decision {
                    jobs += more;
                }
                prop_assert!(jobs <= cores, "{jobs} jobs on {cores} logical processors");
            }
        }
    }

    #[test]
    fn a_build_waits_when_the_running_one_may_use_every_core() {
        let decide = |cores| {
            let running = Running { builds: 1, past_peak: true };
            let capacity = Capacity::of(Some(gb(16)), Some(cores));
            decide_second_build(&view(9_000, 20_000, 100), running, &Thresholds::DEFAULT, &capacity)
        };
        assert_eq!(decide(6), Decision::Refuse(Reason::CoresTaken { cores: 6 }), "none left");
        assert_eq!(decide(8), Decision::Admit { jobs: 2 }, "the two it leaves");
    }

    #[test]
    fn the_disk_reason_names_the_guards_own_minimum() {
        let reason = Reason::Disk { free_gb: 12 }.to_string();
        assert!(
            reason.ends_with(&format!("builds need {} GB", crate::disk::MIN_FREE_DISK_GB)),
            "{reason}"
        );
    }

    #[test]
    fn a_window_covers_thirty_seconds_with_a_fresh_sample() {
        let samples: Vec<Sample> = (0..7).map(|i| sample(i * 5_000, 1, 1, 1)).collect();
        assert!(View::of(&samples, 30_000).unwrap().covers(), "covered");
        assert!(!View::of(&samples, 41_000).unwrap().covers(), "stale");
        assert!(!View::of(&samples[4..], 30_000).unwrap().covers(), "too short");
    }

    #[test]
    fn the_peak_has_passed_once_memory_stops_falling_for_thirty_seconds() {
        let falling: Vec<Sample> =
            (0..13).map(|i| sample(i * 5_000, 5_000 - u32_of(i) * 100, 1, 1)).collect();
        assert!(!past_peak(&falling, 0, 60_000), "still falling");
        let mut levelled = falling;
        levelled.extend((13..20).map(|i| sample(i * 5_000, 4_000, 1, 1)));
        assert!(past_peak(&levelled, 0, 95_000), "levelled off");
        assert!(!past_peak(&levelled, 80_000, 95_000), "not sampled for 30 s yet");
    }

    fn u32_of(i: u64) -> u32 {
        u32::try_from(i).unwrap()
    }
}
