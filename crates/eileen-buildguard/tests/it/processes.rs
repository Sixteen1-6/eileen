//! The machine-wide files across processes, a stale holder, and what a guarded cargo runs in:
//! the kill-on-close job, or on Unix the process group its watchdog kills, and the priority.

use std::process::ExitStatus;
use std::time::Duration;

use eileen_buildguard::CargoChild;
use eileen_buildguard::clock::{Clock, RealClock};
#[cfg(windows)]
use eileen_buildguard::procs::Watched;
use eileen_buildguard::procs::process_alive;
use eileen_buildguard::samples::{HOURS_FILE, LOCK_FILE, PAGING_FILE, Source, Store};
use eileen_buildguard::slots::{self, Holder, Slot};
#[cfg(target_os = "macos")]
use eileen_buildguard::{CargoInvocation, spawn_cargo};

#[cfg(unix)]
use crate::support::Watched;
use crate::support::{
    TempRoot, helper, read_ready, ready_helper, ready_helper_with, wait_until_free,
};

/// Holds `block.lock`, which keeps the blocking helpers alive until it is dropped.
fn hold_block(root: &TempRoot) -> slots::Held {
    let holder = Holder {
        pid: std::process::id(),
        worktree: String::new(),
        command: "test".to_owned(),
        started_ms: 0,
    };
    slots::try_take(root.path(), "block", &holder).unwrap().unwrap()
}

#[test]
fn a_sample_appended_by_another_process_is_read_back_by_recent() {
    let root = TempRoot::new("cross-sample");
    let status = helper("append-sample", &root, &[]).wait().unwrap();
    assert!(status.success(), "the runtime stand-in appended");
    let status = helper("read-recent", &root, &[]).wait().unwrap();
    assert!(status.success(), "samples::recent in another process read it back");
    let store = Store::at(root.machine());
    let mine = store.recent_at(RealClock.now_ms(), Duration::from_secs(600)).unwrap();
    assert!(mine.iter().any(|s| s.src == Source::Runtime), "and so does this one");
}

#[test]
fn two_processes_appending_one_window_leave_one_line() {
    let root = TempRoot::new("cross-paging");
    let at = RealClock.now_ms().to_string();
    let mut first = helper("append-paging", &root, &[("EILEEN_BG_AT", at.clone())]);
    let mut second = helper("append-paging", &root, &[("EILEEN_BG_AT", at)]);
    assert!(first.wait().unwrap().success(), "first runtime");
    assert!(second.wait().unwrap().success(), "second runtime");
    let text = std::fs::read_to_string(root.machine().join(PAGING_FILE)).unwrap();
    assert_eq!(text.lines().count(), 1, "one line for one window:\n{text}");
}

fn hour_writers(root: &TempRoot) -> [CargoChild; 2] {
    let at = RealClock.now_ms().to_string();
    std::array::from_fn(|_| helper("append-hour", root, &[("EILEEN_BG_AT", at.clone())]))
}

/// A failing test waits at most this long for a helper to exit.
const END_WITHIN: Duration = Duration::from_secs(10);

fn writer_statuses(
    [first, second]: &mut [CargoChild; 2],
    timeout: Duration,
) -> Option<[ExitStatus; 2]> {
    let start = RealClock.mono_ms();
    loop {
        let a = first.try_wait().unwrap();
        let b = second.try_wait().unwrap();
        if let (Some(a), Some(b)) = (a, b) {
            return Some([a, b]);
        }
        if Duration::from_millis(RealClock.mono_ms() - start) >= timeout {
            return None;
        }
        std::thread::yield_now();
    }
}

/// Both writers share a deadline. Stop every outstanding writer before reaping either.
fn wait_for_writers(writers: &mut [CargoChild; 2], timeout: Duration) -> Option<[ExitStatus; 2]> {
    let statuses = writer_statuses(writers, timeout);
    if statuses.is_none() {
        for writer in &mut *writers {
            if writer.try_wait().unwrap().is_none() {
                writer.kill_root().unwrap();
            }
        }
        assert!(writer_statuses(writers, END_WITHIN).is_some(), "writers did not exit after kill");
    }
    statuses
}

#[test]
fn a_timeout_stops_and_reaps_both_hour_writers() {
    let root = TempRoot::new("hour-timeout");
    let path = root.machine().join(LOCK_FILE);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let lock = std::fs::File::create(path).unwrap();
    lock.try_lock().unwrap();
    let mut writers = hour_writers(&root);
    let result = wait_for_writers(&mut writers, Duration::ZERO);
    lock.unlock().unwrap();
    assert_eq!(result, None, "neither writer could take the samples lock");
    for writer in &mut writers {
        assert!(
            writer.try_wait().unwrap().is_some_and(|status| !status.success()),
            "writer {} was terminated and reaped",
            writer.id()
        );
    }
}

#[test]
fn two_processes_appending_one_hour_leave_one_line() {
    let root = TempRoot::new("cross-hour");
    let mut writers = hour_writers(&root);
    let [first, second] =
        wait_for_writers(&mut writers, END_WITHIN).expect("the hour writers timed out");
    assert!(first.success(), "first runtime");
    assert!(second.success(), "second runtime");
    let text = std::fs::read_to_string(root.machine().join(HOURS_FILE)).unwrap();
    assert_eq!(text.lines().count(), 1, "one line for one hour:\n{text}");
    let hours = Store::at(root.machine()).hours_at(RealClock.now_ms(), 1).unwrap();
    assert_eq!(hours.len(), 1, "and samples::hours reads it back");
}

/// Kills the process that holds `slot` and frees the slot of its record.
fn kill_stale_frees(slot: Slot) {
    let index = slot.index();
    let root = TempRoot::new(&format!("stale-{index}"));
    let block = hold_block(&root);
    let extra = [("EILEEN_BG_SLOT", index.to_string())];
    let (mut holder, mut stdout) = ready_helper_with("hold-slot", &root, &extra);
    assert_eq!(read_ready(&mut stdout), format!("slot {index}"), "the helper took the slot");
    let machine = root.machine();
    assert_eq!(
        slots::slot_holder(&machine, slot).unwrap().pid,
        holder.id(),
        "its holder is recorded"
    );
    assert!(slots::is_slot_held(&machine, slot).unwrap(), "held");
    assert!(Store::at(&machine).slot_held(), "and seen by the runtime's sampler");
    let alive = || slots::list(&machine).unwrap()[usize::from(index)].holder_alive;
    assert_eq!(alive(), Some(true), "live holder");
    holder.kill().unwrap();
    holder.wait().unwrap();
    wait_until_free(&machine, &format!("build-slot-{index}.lock"));
    assert!(!slots::is_slot_held(&machine, slot).unwrap(), "the OS released the lock");
    assert_eq!(alive(), Some(false), "the record names a dead holder");
    let freed = slots::kill_stale(&machine).unwrap();
    assert_eq!(freed.len(), 1, "one stale slot");
    assert_eq!((freed[0].slot, freed[0].holder.pid), (slot, holder.id()), "the dead holder's");
    assert!(slots::slot_holder(&machine, slot).is_none(), "record removed");
    drop(stdout);
    drop(block);
}

#[test]
fn kill_stale_frees_a_dead_holders_slot() {
    kill_stale_frees(Slot::Zero);
}

#[test]
fn kill_stale_frees_a_dead_holders_last_slot() {
    kill_stale_frees(Slot::Three);
}

/// The process ids on a stand-in cargo's ready line: its own, then its stand-in rustc's.
fn cargo_and_rustc(stdout: &mut impl std::io::BufRead) -> (u32, u32) {
    let pids: Vec<u32> =
        read_ready(stdout).split_whitespace().map(|p| p.parse().unwrap()).collect();
    assert_eq!(pids.len(), 2, "cargo and rustc: {pids:?}");
    (pids[0], pids[1])
}

/// Opens each running process, so its end is waited on rather than polled for.
fn watch(pids: &[u32]) -> Vec<(u32, Watched)> {
    assert!(pids.iter().all(|pid| process_alive(*pid)), "{pids:?} run");
    pids.iter().map(|pid| (*pid, Watched::open(*pid).unwrap())).collect()
}

fn assert_all_end(watched: &[(u32, Watched)]) {
    for (pid, process) in watched {
        assert!(process.wait_exit(END_WITHIN).unwrap(), "{pid} was left running");
    }
}

#[test]
fn killing_xtask_mid_build_leaves_no_rustc_running() {
    let root = TempRoot::new("kill-xtask");
    let block = hold_block(&root);
    let (mut xtask, mut stdout) = ready_helper("fake-xtask", &root);
    // The stand-in cargo is in xtask's job (on Unix, its process group); its stand-in rustc is
    // a plain child of cargo's, with no job or group of its own, as real cargo starts rustc.
    let (cargo, rustc) = cargo_and_rustc(&mut stdout);
    let watched = watch(&[cargo, rustc]);
    // Kill only the xtask process, as a crash or an agent's kill would; its job (on Unix, its
    // watchdog) takes the rest.
    xtask.kill_root().unwrap();
    xtask.wait().unwrap();
    assert_all_end(&watched);
    drop(stdout);
    drop(block);
}

#[test]
fn killing_a_guarded_cargo_takes_what_it_started() {
    let root = TempRoot::new("kill-cargo");
    let block = hold_block(&root);
    let (mut cargo, mut stdout) = ready_helper("fake-cargo", &root);
    let (cargo_pid, rustc) = cargo_and_rustc(&mut stdout);
    assert_eq!(cargo_pid, cargo.id(), "the guard's child is the stand-in cargo");
    let watched = watch(&[cargo_pid, rustc]);
    cargo.kill().unwrap();
    cargo.wait().unwrap();
    assert_all_end(&watched);
    drop(stdout);
    drop(block);
}

#[test]
fn dropping_a_guarded_cargo_takes_what_it_left_running() {
    let root = TempRoot::new("drop-cargo");
    let block = hold_block(&root);
    let (mut cargo, mut stdout) = ready_helper("fake-cargo-leaves", &root);
    let (_cargo, rustc) = cargo_and_rustc(&mut stdout);
    let watched = watch(&[rustc]);
    assert!(cargo.wait().unwrap().success(), "the stand-in cargo exited, leaving its rustc");
    drop(cargo);
    assert_all_end(&watched);
    drop(stdout);
    drop(block);
}

/// The highest nice value: Linux stops at 19 and macOS at 20, so a test that `cargo xtask`
/// already runs 10 levels down expects the cap.
#[cfg(target_os = "linux")]
const NICE_MAX: i32 = 19;
#[cfg(target_os = "macos")]
const NICE_MAX: i32 = 20;

/// The nice value of `pid`, the 19th field of `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
fn nice_of(pid: u32) -> i32 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    // The fields after the parenthesised command name start with the 3rd, the state.
    let (_, rest) = stat.rsplit_once(')').unwrap();
    rest.split_whitespace().nth(19 - 3).unwrap().parse().unwrap()
}

/// The nice value of `pid` as `ps` reports it, since macOS has no `/proc`.
#[cfg(target_os = "macos")]
fn nice_of(pid: u32) -> i32 {
    use std::io::Read as _;

    let pid = pid.to_string();
    let ps = CargoInvocation::program("ps", ["-o", "nice=", "-p", pid.as_str()]);
    let mut ps = spawn_cargo(&ps.piped_stdout()).unwrap();
    let mut text = String::new();
    ps.take_stdout().unwrap().read_to_string(&mut text).unwrap();
    assert!(ps.wait().unwrap().success(), "ps read the nice value of {pid}");
    text.trim().parse().unwrap()
}

#[cfg(unix)]
#[test]
fn a_guarded_cargo_and_what_it_starts_run_ten_nice_levels_down() {
    let root = TempRoot::new("nice");
    let block = hold_block(&root);
    let (cargo, mut stdout) = ready_helper("fake-cargo", &root);
    let (cargo_pid, rustc) = cargo_and_rustc(&mut stdout);
    let watched = watch(&[cargo_pid, rustc]);
    let expected = (nice_of(std::process::id()) + 10).min(NICE_MAX);
    assert_eq!(nice_of(cargo_pid), expected, "the stand-in cargo");
    assert_eq!(nice_of(rustc), expected, "its stand-in rustc, which inherits it");
    drop(cargo);
    assert_all_end(&watched);
    drop(stdout);
    drop(block);
}
