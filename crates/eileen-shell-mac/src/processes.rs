//! The biggest process that is not Eileen's, for `MemoryPressure::largest_process` (BUILD.md
//! section 2.5): the one with the most resident memory outside the tree rooted at this
//! process, as `eileen-shell-linux` finds it from `/proc`. libproc reads each process's
//! parent, name and resident size; macOS shows another user's process to this one only when
//! it runs as root, so the scan covers the user's own processes, which is where a build or a
//! browser that crowds the core out runs.

use std::collections::{BTreeMap, BTreeSet};

/// One process as libproc reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Process {
    pub(crate) pid: u32,
    pub(crate) ppid: u32,
    /// The process's name, untrusted: any program picks its own.
    pub(crate) name: String,
    pub(crate) resident_bytes: u64,
}

/// The process with the most resident memory outside the tree rooted at `own_pid`, by name
/// and resident bytes. A tie goes to the lower pid, so the answer does not depend on the
/// order libproc lists them in.
pub(crate) fn largest_outside(processes: &[Process], own_pid: u32) -> Option<(String, u64)> {
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for process in processes {
        if process.pid != process.ppid {
            children.entry(process.ppid).or_default().push(process.pid);
        }
    }
    let mut own = BTreeSet::from([own_pid]);
    let mut next = vec![own_pid];
    while let Some(pid) = next.pop() {
        for child in children.get(&pid).into_iter().flatten() {
            if own.insert(*child) {
                next.push(*child);
            }
        }
    }
    processes
        .iter()
        .filter(|process| !own.contains(&process.pid))
        .min_by_key(|process| (std::cmp::Reverse(process.resident_bytes), process.pid))
        .map(|process| (process.name.clone(), process.resident_bytes))
}

#[cfg(test)]
mod tests {
    use super::{Process, largest_outside};

    fn process(pid: u32, parent: u32, name: &str, mb: u64) -> Process {
        Process { pid, ppid: parent, name: name.to_owned(), resident_bytes: mb << 20 }
    }

    #[test]
    fn eileen_and_everything_it_started_are_left_out() {
        let processes = [
            process(1, 0, "launchd", 40),
            process(400, 1, "eileen", 300),
            process(410, 400, "claude", 2_000),
            process(420, 410, "rustc", 6_000),
            process(500, 1, "Safari", 1_500),
            process(510, 1, "WindowServer", 900),
        ];
        assert_eq!(
            largest_outside(&processes, 400),
            Some(("Safari".to_owned(), 1_500 << 20)),
            "a build a Claude job runs is Eileen's own load, not the culprit"
        );
        assert_eq!(
            largest_outside(&processes, 999),
            Some(("rustc".to_owned(), 6_000 << 20)),
            "with Eileen gone, the build is the biggest"
        );
    }

    #[test]
    fn a_tie_goes_to_the_lower_pid_and_nothing_left_is_none() {
        let processes = [process(700, 1, "b", 100), process(600, 1, "a", 100)];
        assert_eq!(largest_outside(&processes, 1), None, "every process is in the tree");
        assert_eq!(largest_outside(&processes, 42), Some(("a".to_owned(), 100 << 20)));
    }

    #[test]
    fn a_process_that_is_its_own_parent_does_not_loop() {
        let processes = [process(0, 0, "kernel_task", 50), process(9, 0, "x", 10)];
        assert_eq!(largest_outside(&processes, 9), Some(("kernel_task".to_owned(), 50 << 20)));
    }

    #[test]
    fn this_mac_has_a_largest_process_outside_the_test() {
        let processes = crate::ffi::processes().unwrap();
        assert!(processes.iter().any(|p| p.pid == std::process::id()), "the test sees itself");
        let (name, bytes) = largest_outside(&processes, std::process::id()).unwrap();
        assert!(!name.is_empty() && bytes > 0, "{name}: {bytes}");
    }
}
