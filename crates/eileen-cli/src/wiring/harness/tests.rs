//! What a run reads of this machine for its sessions' scopes, over a fake probe, so no folder it
//! names is opened.

#![cfg(any(windows, target_os = "linux"))]

use std::path::Path;
use std::sync::Arc;

use eileen_contracts::ids::SessionId;
use eileen_platform::{FakePathProbe, FinalPath};
use eileen_runtime::cli::Root;
use eileen_runtime::paths::PathForm;
use eileen_stdx::clock::{Clock, SystemClock};
use eileen_supervisor::ipc::Jobs;
use eileen_trace::Redactor;

use super::{absolute, run_wide};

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
    let (data_dir, wide) = run_wide(&root, &probe);
    assert_eq!(data_dir, moved, "its final path, as the probe gives it");
    assert_eq!(wide.form, PathForm::NATIVE);
    assert!(!wide.credentials.is_empty(), "the lists of this machine's home");
}
