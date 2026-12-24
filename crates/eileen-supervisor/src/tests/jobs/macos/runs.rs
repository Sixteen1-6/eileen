//! Tests of the marks that runs of Eileen leave (`crate::ipc::macos::runs`), with real processes
//! and a real folder. Each test has a folder of its own in place of the user's cache folder, so
//! none reads or removes what a real Eileen, or another test, left there. A helper stands for each
//! run: this test binary run again, which leaves a mark as `eileen run` does. None is a real
//! earlier `eileen run`.

use std::fs::{self, File};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::Ordering;
use std::time::Duration;

use rustix::fs::{FlockOperation, flock};
use tokio::time::timeout;

use super::super::super::ipc::macos::add_acl;
use super::super::super::{
    EXITS_WITHIN, TempDir, current_thread, hold_block, lock_file, say_ready, write_pids,
};
use super::{facts, starts, until};
use crate::ChildSpec;
use crate::ipc::macos::TRIED;
use crate::ipc::{IpcError, Jobs, adopt_orphans_in, end_run_in, refuses_what_other_runs_started};

/// How long the runs that end in order have until one ends with nothing in its way, on a Mac where
/// much starts and ends in the same app. nextest stops a test after 30 s.
const ONE_ENDS_WITHIN: Duration = Duration::from_secs(25);

/// The helpers only these tests use.
pub(super) fn helper_entry(mode: &str, dir: &Path) {
    match mode {
        // A run: leaves its mark, starts a session, says its id and waits.
        "run-starts" => {
            adopt_orphans_in(dir).unwrap();
            let (session, _) = starts("run-session", dir, Stdio::piped());
            say_ready(&session.id().to_string());
            lock_file(dir).lock().unwrap();
        }
        // Its session, which outlives it: once its stdin ends with the run, it starts a process
        // of its own, writes that one's id and waits.
        "run-session" => {
            say_ready("waiting");
            std::io::stdin().read_line(&mut String::new()).unwrap();
            let (child, _) = starts("job-leaves", dir, Stdio::null());
            write_pids(dir, &child.id().to_string());
            lock_file(dir).lock().unwrap();
        }
        // A later run: leaves its mark, and says what its caller checks make of each process whose
        // id is in `asked`.
        "run-judges" => {
            adopt_orphans_in(dir).unwrap();
            let asked = fs::read_to_string(dir.join("asked")).unwrap();
            let says = asked.split_whitespace().map(|pid| {
                match facts(dir, pid.parse().unwrap(), &Jobs::new()) {
                    Ok(facts) if facts.in_any_job => "in",
                    Ok(_outside) => "outside",
                    Err(IpcError::Os { call: "proc_pidinfo", .. }) => "refused",
                    Err(other) => panic!("{pid}: {other}"),
                }
            });
            say_ready(&says.collect::<Vec<_>>().join(" "));
        }
        // A run that ends in order, with a child that still lives and then with none, but with
        // another run at the marks as it ends. It says after each whether its mark is still there
        // and whether it could start another child.
        "run-ends" => {
            let starts_another = || {
                let spec = ChildSpec::new("test.true", "/usr/bin/true");
                let started = crate::detached::spawn_reaped(&spec);
                started.map(|(_child, reaper)| reaper.join().unwrap()).is_ok()
            };
            let marked = || marks(dir).iter().any(|mark| mark.contains(&own_mark()));
            adopt_orphans_in(dir).unwrap();
            let (mut child, _) = starts("job-leaves", dir, Stdio::null());
            end_run_in(dir);
            let with_a_child = (marked(), starts_another());
            child.kill().unwrap();
            child.wait().unwrap();
            adopt_orphans_in(dir).unwrap();
            let once_more = starts_another();
            let another = File::open(folder(dir)).unwrap();
            flock(&another, FlockOperation::LockExclusive).unwrap();
            let tried = || TRIED.load(Ordering::Relaxed);
            let twice = tried() + 2;
            std::thread::scope(|scope| {
                let ends = scope.spawn(|| end_run_in(dir));
                while tried() < twice && !ends.is_finished() {
                    std::thread::yield_now();
                }
                drop(another);
            });
            say_ready(&format!("{with_a_child:?} {once_more} {:?}", (marked(), starts_another())));
        }
        other => panic!("unknown helper {other}"),
    }
}

/// The folder of the marks in the cache folder `dir`.
fn folder(dir: &Path) -> PathBuf {
    dir.join("eileen/runs.d")
}

/// The names in it, in order.
fn marks(dir: &Path) -> Vec<String> {
    let names = fs::read_dir(folder(dir)).unwrap();
    let mut names: Vec<String> =
        names.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

/// The part of a mark's name that says it is of this boot and of process `pid`.
fn mark_of(pid: u32) -> String {
    format!("{}.1.{pid}.", crate::ffi::boot_session().unwrap())
}

fn own_mark() -> String {
    mark_of(std::process::id())
}

/// Starts a run that starts a session, and answers it with the session's id.
fn run(dir: &TempDir) -> (Child, u32) {
    let (run, session) = starts("run-starts", &dir.0, Stdio::null());
    (run, session.parse().unwrap())
}

/// What a run that starts now makes of the processes `asked`.
fn judged(dir: &TempDir, asked: &[u32]) -> String {
    let asked: Vec<String> = asked.iter().map(ToString::to_string).collect();
    fs::write(dir.0.join("asked"), asked.join(" ")).unwrap();
    let (mut run, made) = starts("run-judges", &dir.0, Stdio::null());
    assert!(run.wait().unwrap().success(), "the run judged them all");
    made
}

#[test]
fn what_another_run_started_is_refused_and_the_users_own_is_let_in() {
    assert!(refuses_what_other_runs_started(), "the session's door is opened by this");
    let dir = TempDir::new("runs");
    let block = hold_block(&dir.0);
    let (mut crashes, survivor) = run(&dir);
    let (mut lives, session) = run(&dir);
    // Nobody's: started by the test itself, after both runs.
    let (mut own, _) = starts("job-leaves", &dir.0, Stdio::null());
    crashes.kill().unwrap();
    crashes.wait().unwrap();
    current_thread().block_on(async {
        let starts_one = async {
            loop {
                if let Ok(started) = fs::read_to_string(dir.0.join("pids")) {
                    return started.parse::<u32>().unwrap();
                }
                tokio::task::yield_now().await;
            }
        };
        let started = timeout(EXITS_WITHIN, starts_one).await.expect("the survivor starts one");
        let asked = [survivor, started, session, lives.id(), own.id(), std::process::id()];
        assert_eq!(
            judged(&dir, &asked),
            "refused refused refused outside outside outside",
            "what outlived the run that crashed, what it started since, and what the one that \
             lives started; but not that run, nor what is nobody's"
        );
        // A run that finds no marks takes them all for the user's own: each is older than it.
        let unmarked = TempDir::new("runs-unmarked");
        assert_eq!(judged(&unmarked, &asked), ["outside"; 6].join(" "), "the marks tell them");

        let ending = [survivor, started, session].map(|pid| (pid, crate::ffi::kin(pid).unwrap()));
        drop(block);
        assert!(lives.wait().unwrap().success() && own.wait().unwrap().success(), "they end");
        for (pid, kin) in ending {
            until(pid, "ends", |now| now.is_none_or(|now| now.unique != kin.unique)).await;
        }
    });
}

/// The other runs of this Mac are in this one's coalition, perhaps, and one of their processes may
/// lose its parent while a helper runs. It keeps that helper's mark, so another helper has a try.
#[test]
fn a_run_that_ends_in_order_takes_its_mark_away_once_nothing_it_started_lives() {
    let dir = TempDir::new("runs-end");
    let _block = hold_block(&dir.0);
    current_thread().block_on(async {
        let goes = async {
            loop {
                let (mut run, said) = starts("run-ends", &dir.0, Stdio::null());
                assert!(run.wait().unwrap().success(), "the run ended");
                let (before, after) = said.split_at("(true, false) true ".len());
                assert_eq!(before, "(true, false) true ", "it stays with a child that lives");
                if after == "(false, false)" {
                    return;
                }
                assert_eq!(after, "(true, false)", "and no child starts once the run is over");
                tokio::task::yield_now().await;
            }
        };
        timeout(ONE_ENDS_WITHIN, goes).await.expect("the mark goes with nothing left");
    });
}

#[test]
fn nothing_else_is_outside_until_this_process_leaves_its_mark() {
    let dir = TempDir::new("runs-own");
    let jobs = Jobs::new();
    let parent = std::os::unix::process::parent_id();
    let unmarked = || {
        let refused = facts(&dir.0, parent, &jobs);
        assert!(facts(&dir.0, std::process::id(), &jobs).is_ok(), "this process itself is");
        matches!(refused, Err(IpcError::Os { call: "readdir", .. }))
    };
    assert!(unmarked(), "with no folder of marks");
    adopt_orphans_in(&dir.0).unwrap();
    let found = facts(&dir.0, parent, &jobs).unwrap();
    assert!(!found.in_any_job && found.image.is_some(), "what started this process is older");
    adopt_orphans_in(&dir.0).unwrap();
    let [mark] = &marks(&dir.0)[..] else { panic!("one mark, however often it is left") };
    assert!(mark.starts_with(&own_mark()), "{mark}");
    let made = fs::symlink_metadata(folder(&dir.0)).unwrap();
    assert_eq!(made.mode() & 0o777, 0o700, "in a folder that is the user's alone");
    fs::remove_file(folder(&dir.0).join(mark)).unwrap();
    assert!(unmarked(), "nor once the mark was taken away");
}

#[test]
fn a_mark_that_cannot_be_read_and_a_folder_that_cannot_be_trusted_refuse_a_caller() {
    let dir = TempDir::new("runs-unread");
    let parent = std::os::unix::process::parent_id();
    let refused = |by: &str| {
        let refused = facts(&dir.0, parent, &Jobs::new());
        matches!(refused, Err(IpcError::Os { call, .. }) if call == by)
    };
    adopt_orphans_in(&dir.0).unwrap();
    assert!(!refused("readdir"), "the one mark there is this process's own");
    let later = folder(&dir.0).join(format!("{}.2.later", crate::ffi::boot_session().unwrap()));
    File::create(&later).unwrap();
    assert!(refused("readdir"), "a mark of this boot in a form this version does not know");
    adopt_orphans_in(&dir.0).unwrap();
    assert!(later.exists(), "it may be all that tells of what still lives");
    fs::remove_file(&later).unwrap();
    assert!(!refused("readdir"), "nothing is left to refuse");
    for file in 0..256 {
        File::create(folder(&dir.0).join(format!("another {file}"))).unwrap();
    }
    assert!(refused("readdir"), "more files than are read");
    adopt_orphans_in(&dir.0).unwrap();
    assert!(!refused("readdir"), "a run that starts clears what is no mark");

    let mode =
        |mode| fs::set_permissions(folder(&dir.0), fs::Permissions::from_mode(mode)).unwrap();
    mode(0o750);
    assert!(refused("fstat"), "a folder that others may read");
    assert!(adopt_orphans_in(&dir.0).is_err(), "so a run that finds one does not begin");
    mode(0o700);
    add_acl(&folder(&dir.0), "everyone allow list,search,add_file,delete_child");
    assert!(refused("acl_get_fd_np"), "nor one that a list opens to others");
    let moved = dir.0.join("moved");
    fs::rename(folder(&dir.0), &moved).unwrap();
    symlink(&moved, folder(&dir.0)).unwrap();
    assert!(refused("openat"), "nor a link to one");
}

#[test]
fn only_marks_that_nothing_needs_are_taken_away_and_by_one_run_at_a_time() {
    let dir = TempDir::new("runs-tidy");
    adopt_orphans_in(&dir.0).unwrap();
    let boot = crate::ffi::boot_session().unwrap();
    let parent = std::os::unix::process::parent_id();
    let (kin, coalition) = (crate::ffi::kin(parent), crate::ffi::coalition(parent));
    let own = marks(&dir.0).remove(0);
    let stay = [
        own,
        format!("{boot}.1.{parent}.{}.{}", kin.unwrap().unique, coalition.unwrap()),
        format!("{boot}.2.later"),
    ];
    let go = [
        // Of a run that has ended, in a coalition that is gone.
        format!("{boot}.1.{}.2.{}", u32::MAX, u64::MAX),
        // Of another boot, though the process with that id and number lives.
        format!("00000000-0000-0000-0000-000000000000.1.1.1.{coalition}", coalition = 1),
        "of no boot".to_owned(),
    ];
    for name in stay.iter().chain(&go) {
        File::create(folder(&dir.0).join(name)).unwrap();
    }
    let mut all: Vec<String> = stay.iter().chain(&go).cloned().collect();
    all.sort();
    let another = File::open(folder(&dir.0)).unwrap();
    flock(&another, FlockOperation::LockExclusive).unwrap();
    adopt_orphans_in(&dir.0).unwrap();
    assert_eq!(marks(&dir.0), all, "another run is at it, and this one does not wait");
    end_run_in(&dir.0);
    assert_eq!(marks(&dir.0), all, "nor does it take its own away as it ends, if that one stays");
    drop(another);
    adopt_orphans_in(&dir.0).unwrap();
    let mut left = stay.to_vec();
    left.sort();
    assert_eq!(marks(&dir.0), left, "its own, a living run's, and one it cannot read");
}

#[test]
fn runs_that_start_at_the_same_moment_each_leave_a_mark() {
    let dir = TempDir::new("runs-at-once");
    let block = hold_block(&dir.0);
    let runs = std::thread::scope(|scope| {
        let mut started = Vec::new();
        for _ in 0..6 {
            started.push(scope.spawn(|| run(&dir)));
        }
        started.into_iter().map(|run| run.join().unwrap()).collect::<Vec<_>>()
    });
    let marks = marks(&dir.0);
    assert_eq!(marks.len(), 6, "one for each: {marks:?}");
    for (run, _session) in &runs {
        assert!(marks.iter().any(|mark| mark.starts_with(&mark_of(run.id()))), "{marks:?}");
    }
    drop(block);
    for (mut run, _session) in runs {
        assert!(run.wait().unwrap().success(), "it ends");
    }
}

/// `sysctl` prints it, and nothing else in the crate could tell a wrong one.
#[test]
fn the_boots_id_is_the_systems() {
    let spec =
        ChildSpec::new("test.sysctl", "/usr/sbin/sysctl").args(["-n", "kern.bootsessionuuid"]);
    let printed = crate::child::base_command(&spec).output().unwrap();
    let printed = String::from_utf8(printed.stdout).unwrap();
    assert_eq!(crate::ffi::boot_session().unwrap(), printed.trim_end());
}
