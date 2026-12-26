//! Which folder a job gets, over real folders: a new one each, one job's kept, and none outside the
//! jobs folder.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::task::{Context, Waker};

use eileen_contracts::harness::SessionSpec;
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::jobs::JobKind;
use tokio::runtime::Builder;

use super::{JobFolders, MAKE_DEADLINE, REMEMBERED, folder_of, make};
use crate::locate::tests::Scratch;
use crate::session::tests::coding_worker;
use crate::session::{session_files, session_grounds};
use crate::{DriverError, HarnessConfig};

const NAME: &str = "2026-12-23-hello-txt";

fn session(n: u128) -> WorkerSessionId {
    WorkerSessionId::from_parts(1_790_000_000_000, n)
}

/// A general job's session `by`, in the folder `name` of the job whose first session was `whose`,
/// as the core writes it.
fn spec(by: u128, whose: u128, name: &str) -> SessionSpec {
    let cwd = format!("jobs/{}/{name}", session(whose));
    SessionSpec { session: session(by), kind: JobKind::General, cwd, ..coding_worker() }
}

/// A run's folders with the jobs folder `.eileen/jobs` in the home `home`.
fn run_in(home: &Path) -> JobFolders {
    JobFolders::new(&HarnessConfig { jobs_dir: Some(jobs(home)), ..HarnessConfig::default() })
}

fn jobs(home: &Path) -> PathBuf {
    home.join(".eileen").join("jobs")
}

/// The names in the jobs folder of `home`.
fn names(home: &Path) -> BTreeSet<String> {
    let entries = fs::read_dir(jobs(home)).unwrap();
    entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
}

/// The folder the session of `spec` gets.
async fn given(folders: &JobFolders, spec: SessionSpec) -> PathBuf {
    PathBuf::from(folders.settle(spec).await.unwrap().cwd)
}

#[tokio::test]
async fn a_job_gets_an_empty_folder_in_the_jobs_folder_and_its_grounds_list_that_one_alone() {
    let home = Scratch::new();
    let data_dir = home.path().join("data");
    let shim_exe = home.path().join("eileen-shim");
    let jobs_dir = Some(jobs(home.path()));
    let cfg = HarnessConfig { data_dir, jobs_dir, shim_exe, ..HarnessConfig::default() };
    let settled = JobFolders::new(&cfg).settle(spec(1, 1, NAME)).await.unwrap();
    let folder = jobs(home.path()).join(NAME);
    assert_eq!(Path::new(&settled.cwd), folder);
    assert_eq!(
        fs::read_dir(&folder).unwrap().count(),
        0,
        "made, a plain folder with nothing in it"
    );
    let grounds = session_grounds(&settled, &cfg);
    assert_eq!(Path::new(&grounds.cwd), folder);
    assert_eq!(grounds.job_folders, [folder.to_str().unwrap()], "nothing else of the jobs folder");
    let files = session_files(&settled, &cfg, &cfg.host).unwrap();
    assert_eq!(files.cwd, folder, "where the process starts");
}

#[cfg(unix)]
#[tokio::test]
async fn the_folders_are_made_for_this_user_alone() {
    use std::os::unix::fs::PermissionsExt as _;

    let home = Scratch::new();
    let folder = given(&run_in(home.path()), spec(1, 1, NAME)).await;
    for made in [folder, jobs(home.path()), home.path().join(".eileen")] {
        let mode = fs::metadata(&made).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{}", made.display());
    }
}

#[tokio::test]
async fn a_run_with_no_jobs_folder_uses_the_first_sessions_own_in_eileens_data_folder() {
    let folders = JobFolders::new(&HarnessConfig::default());
    for by in [1, 2] {
        let settled = folders.settle(spec(by, 1, NAME)).await.unwrap();
        assert_eq!(settled.cwd, format!("run/{}/cwd", session(1)), "session {by}");
    }
}

#[tokio::test]
async fn a_folder_that_no_general_job_named_stays_as_it_is() {
    let home = Scratch::new();
    for cwd in [format!("run/{}/cwd", session(1)), "/work/jobs/x".to_owned()] {
        let given = SessionSpec { cwd, ..coding_worker() };
        assert_eq!(run_in(home.path()).settle(given.clone()).await, Ok(given));
    }
    assert!(!home.path().join(".eileen").exists(), "and the jobs folder is not made for it");
}

#[tokio::test]
async fn a_taken_name_gets_the_first_free_number_and_what_has_it_is_left_alone() {
    let home = Scratch::new();
    let hers = home.file(&format!(".eileen/jobs/{NAME}/notes.txt"), "hers");
    home.file(&format!(".eileen/jobs/{NAME}-2"), "a file of that name");
    let folder = given(&run_in(home.path()), spec(1, 1, NAME)).await;
    assert_eq!(folder, jobs(home.path()).join(format!("{NAME}-3")));
    assert_eq!(fs::read_to_string(hers).unwrap(), "hers");
    assert_eq!(names(home.path()).len(), 3);
    // The next Eileen remembers nothing of this one's.
    let next = given(&run_in(home.path()), spec(1, 1, NAME)).await;
    assert_eq!(next, jobs(home.path()).join(format!("{NAME}-4")), "another run's job");
}

/// Each job is another Eileen's here, so nothing but the disk keeps them apart.
#[tokio::test]
async fn jobs_of_one_name_that_start_together_share_no_folder() {
    let home = Scratch::new();
    let start = |n: u128| {
        let folders = run_in(home.path());
        let job = async move { given(&folders, spec(n, n, NAME)).await };
        eileen_rt::task::spawn("test.job", job)
    };
    let started: Vec<_> = (1..=32).map(start).collect();
    let mut all = BTreeSet::new();
    for job in started {
        assert!(all.insert(job.await.unwrap()), "no job is given another's folder");
    }
    assert_eq!(names(home.path()).len(), 32);
}

#[tokio::test]
async fn a_job_that_takes_the_place_of_another_goes_on_in_its_folder() {
    let home = Scratch::new();
    fs::create_dir_all(jobs(home.path()).join(NAME)).unwrap();
    let folders = run_in(home.path());
    let first = given(&folders, spec(1, 1, NAME)).await;
    assert_eq!(first, jobs(home.path()).join(format!("{NAME}-2")), "with its number");
    assert_eq!(given(&folders, spec(2, 1, NAME)).await, first, "the reroute");
    assert_eq!(given(&folders, spec(3, 1, NAME)).await, first, "and the reroute of that");
    assert_ne!(given(&folders, spec(4, 4, NAME)).await, first, "never a job of its own");
}

#[test]
fn a_job_stopped_while_its_folder_was_made_leaves_it_to_the_one_in_its_place() {
    let one_disk = Builder::new_current_thread().max_blocking_threads(1).enable_all().build();
    one_disk.unwrap().block_on(async {
        let home = Scratch::new();
        let folders = run_in(home.path());
        // The pool's one thread is busy until the job was stopped.
        let (goes_on, waits) = sync_channel::<()>(1);
        let busy = eileen_rt::task::spawn_blocking("test.busy", move || waits.recv());
        let mut stopped = Box::pin(folders.settle(spec(1, 1, NAME)));
        let begun = stopped.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        assert!(begun.is_pending(), "its folder waits for the disk");
        drop(stopped);
        goes_on.send(()).unwrap();
        busy.await.unwrap().unwrap();
        assert_eq!(given(&folders, spec(2, 1, NAME)).await, jobs(home.path()).join(NAME));
        assert_eq!(names(home.path()).len(), 1, "one folder for the one job");
    });
}

#[tokio::test]
async fn a_name_that_is_not_plain_makes_nothing() {
    let home = Scratch::new();
    let folders = run_in(home.path());
    let long = format!("2026-{}", "x".repeat(100));
    for name in [
        "",
        ".",
        "..",
        "../x",
        "2026/../../x",
        "2026\\..\\x",
        ".ssh",
        "con",
        "-2026",
        "2026 x",
        "2026-X",
        "2026.txt",
        "2026\0",
        "2026-\u{e9}",
        "/etc",
        "C:",
        &long,
    ] {
        let kind = std::io::ErrorKind::InvalidInput;
        let refused = DriverError::Files { what: "folder in the jobs folder", kind };
        assert_eq!(folders.settle(spec(1, 1, name)).await, Err(refused), "{name:?}");
    }
    let nobodys = SessionSpec { cwd: format!("jobs/{NAME}"), ..spec(1, 1, NAME) };
    assert!(folders.settle(nobodys).await.is_err(), "a folder that says no session");
    assert!(!home.path().join(".eileen").exists());
}

#[tokio::test]
async fn a_folder_that_cannot_be_made_is_an_error_that_names_no_path() {
    let home = Scratch::new();
    home.file(".eileen", "a file where the folder goes");
    let error = run_in(home.path()).settle(spec(1, 1, NAME)).await.unwrap_err();
    assert!(matches!(error, DriverError::Files { .. }), "{error:?}");
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains(".eileen") && !shown.contains(NAME), "{shown}");
    let relative = HarnessConfig { jobs_dir: Some("jobs".into()), ..HarnessConfig::default() };
    assert!(JobFolders::new(&relative).settle(spec(1, 1, NAME)).await.is_err(), "no full path");
}

/// Only a taken name moves on to the next number: any other failure is the one the job reports.
#[test]
fn a_folder_that_fails_for_another_reason_than_its_name_is_that_error_with_no_number_tried() {
    let home = Scratch::new();
    let root = jobs(home.path());
    // The folder's parent is not there and is not made, so the disk says "not found" on every
    // system. No job's name holds a `/` (`parts` refuses one); it is only a way to get that error.
    let error = make(&root, &format!("gone/{NAME}")).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "not a name that is taken");
    assert!(names(home.path()).is_empty(), "and nothing is made but the jobs folder");
}

#[tokio::test(start_paused = true)]
async fn a_disk_that_hangs_holds_a_job_no_longer_than_the_deadline() {
    let home = Scratch::new();
    let folders = run_in(home.path());
    let hangs = Arc::clone(&folders.made).lock_owned().await;
    let began = tokio::time::Instant::now();
    let kind = std::io::ErrorKind::TimedOut;
    let late = DriverError::Files { what: "folder in the jobs folder", kind };
    assert_eq!(folders.settle(spec(1, 1, NAME)).await, Err(late));
    assert_eq!(began.elapsed(), MAKE_DEADLINE);
    drop(hangs);
    let folder = given(&folders, spec(2, 2, NAME)).await;
    assert_eq!(folder, jobs(home.path()).join(NAME), "and the next job goes on");
}

#[test]
fn the_oldest_folder_is_forgotten_past_the_most_that_are_remembered() {
    let home = Scratch::new();
    let many = u128::try_from(REMEMBERED).unwrap();
    let mut made = (1..=many).map(|n| (session(n), format!("folder {n}"))).collect();
    let mut folder = |n: u128| folder_of(&mut made, session(n), &jobs(home.path()), NAME).unwrap();
    assert_eq!(folder(1), "folder 1", "the most that fit");
    let next = folder(many + 1);
    assert_eq!(folder(2), "folder 2");
    assert_ne!(folder(1), "folder 1", "forgotten, so it gets a new one");
    assert_eq!(folder(many + 1), next);
}
