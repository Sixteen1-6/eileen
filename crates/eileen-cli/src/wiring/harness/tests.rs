//! What a run reads of this machine for its sessions' scopes, over a fake probe, so no folder it
//! names is opened, and the jobs folder its harness is given.

#![cfg(any(windows, target_os = "linux"))]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eileen_contracts::config::RoutingConfig;
use eileen_contracts::core_io::{PathClass, ShimRole};
use eileen_contracts::ids::{SessionId, WorkerSessionId};
use eileen_harness::{Doing, SessionGrounds};
use eileen_platform::{FakePathProbe, FinalPath};
use eileen_runtime::cli::Root;
use eileen_runtime::paths::{Located, PathForm, classify};
use eileen_runtime::sessions::{OsRandom, Sessions};
use eileen_stdx::clock::{Clock, SystemClock};
use eileen_supervisor::ipc::Jobs;
use eileen_trace::Redactor;

use super::super::endpoints::Registry;
use super::{Parts, absolute, parts, run_wide};

#[test]
fn a_run_reads_its_lists_in_its_oss_layout_and_its_data_folder_through_the_servers_probe() {
    let (redactor, jobs) = (Arc::new(Redactor::new()), Jobs::new());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let root = Root {
        data_dir: Path::new("data"),
        session: SessionId::from_parts(0, 1),
        redactor: &redactor,
        clock: &clock,
        jobs: &jobs,
    };
    let probe = FakePathProbe::new(PathForm::NATIVE);
    let moved = if cfg!(windows) { r"E:\eileen" } else { "/srv/eileen" };
    let found = FinalPath { existing: moved.to_owned(), missing: Vec::new() };
    probe.set_final_path(&absolute(root.data_dir), Ok(found));
    let (data_dir, jobs_dir, wide) = run_wide(&root, None, &probe);
    assert_eq!(jobs_dir, None, "a run without one gets none");
    assert_eq!(data_dir, moved, "its final path, as the probe gives it");
    assert_eq!(wide.form, PathForm::NATIVE);
    assert!(!wide.credentials.is_empty(), "the lists of this machine's home");
}

/// The whole way from the folder the run is given to a file's class: what the harness is configured
/// with is what the registry holds, so a job writes in its folder behind a link too.
#[test]
fn the_harness_gets_the_jobs_folder_by_its_final_path_and_a_job_may_write_in_its_own() {
    let (redactor, jobs) = (Arc::new(Redactor::new()), Jobs::new());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let root = Root {
        data_dir: Path::new("data"),
        session: SessionId::from_parts(0, 1),
        redactor: &redactor,
        clock: &clock,
        jobs: &jobs,
    };
    // A profile on another drive, or a home on another disk, with no `.eileen` in it yet.
    let (home, moved, plain) = if cfg!(windows) {
        (r"C:\Users\ada", r"\\?\D:\Profiles\ada", r"D:\Profiles\ada")
    } else {
        ("/home/ada", "/srv/ada", "/srv/ada")
    };
    let folder = |home: &str| Path::new(home).join(".eileen").join("jobs");
    let probe = FakePathProbe::new(PathForm::NATIVE);
    let missing = vec![".eileen".to_owned(), "jobs".to_owned()];
    let found = FinalPath { existing: moved.to_owned(), missing };
    probe.set_final_path(folder(home).to_str().unwrap(), Ok(found));
    let sessions = Sessions::new(4242, "eileen-dispatch-run".to_owned(), Arc::new(OsRandom));
    let registry = Registry { sessions: sessions.clone(), probe: Arc::new(probe) };
    let (routing, doing) = (RoutingConfig::default(), Doing::default());

    let Parts { config, endpoints } =
        parts(&root, registry, &routing, &doing, None, Some(folder(home)));

    assert_eq!(config.jobs_dir, Some(folder(plain)));
    let text = |path: PathBuf| path.to_str().unwrap().to_owned();
    let job = config.jobs_dir.unwrap().join("2026-12-23-hello-txt");
    let grounds = SessionGrounds {
        cwd: text(job.clone()),
        job_folders: vec![text(job)],
        ..SessionGrounds::default()
    };
    let worker = WorkerSessionId::from_parts(1_790_000_000_000, 1);
    let (hook, _shim) = endpoints.open(worker, ShimRole::Worker(worker), &grounds).unwrap();
    let (_role, placed) = sessions.hook_session(worker, hook.token.expose()).unwrap();
    let class = |job: &str| {
        let file = text(folder(moved).join(job).join("hello.txt"));
        let located = Located { written: &file, final_path: &file, under_git_dir: false };
        classify(located, &placed.scope, placed.form).class
    };
    assert_eq!(class("2026-12-23-hello-txt"), PathClass::JobFolder);
    assert_eq!(class("2026-12-23-other"), PathClass::Elsewhere, "another job's folder");
}
