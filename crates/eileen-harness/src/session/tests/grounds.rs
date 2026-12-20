//! What the registry places a session's path arguments against (BUILD.md section 3.3.8,
//! "Session endpoints"): the grounds `session_grounds` builds from the rules the session's files
//! start its process with.

use std::collections::BTreeMap;
use std::path::PathBuf;

use eileen_contracts::harness::WorktreeSpec;
use eileen_contracts::ids::Personal;
use eileen_contracts::learn::SnapshotManifest;

use super::super::{BRAIN_ALLOWLIST, SessionGrounds, session_files, session_grounds};
use super::{SESSION_VARS, abs, brain, coding_worker, config, host, off_switches};
use crate::HarnessConfig;

#[test]
fn the_grounds_hold_the_folders_and_environment_the_files_start_with_and_no_token() {
    let cfg = HarnessConfig { host: host(), ..config() };
    let mut spec = coding_worker();
    let repo = abs("/work/app");
    let tree = abs("/data/eileen/worktrees/job-42");
    spec.cwd.clone_from(&tree);
    spec.worktree = Some(WorktreeSpec {
        repo: Personal::new(repo),
        path: Personal::new(tree.clone()),
        branch: "eileen/job-42".to_owned(),
        base: "main".to_owned(),
    });
    let grounds = session_grounds(&spec, &cfg);
    let files = session_files(&spec, &cfg, &cfg.host).unwrap();
    assert_eq!(grounds.cwd, files.cwd.to_str().unwrap(), "the folder the process starts in");
    assert_eq!(grounds.job_folders, [tree], "the worktree is the working folder, kept once");
    assert!(grounds.git_dirs.is_empty(), "read from its .git file once worktrees are made");
    assert_eq!(grounds.snapshot, None, "no snapshot without its manifest");
    assert_eq!(grounds.job_temp, Vec::<String>::new());
    let mut process: BTreeMap<&str, &str> = files.env.vars().collect();
    for token in ["EILEEN_HOOK_TOKEN", "EILEEN_SHIM_TOKEN"] {
        assert!(process.remove(token).is_some(), "the process has {token}");
    }
    let kept: BTreeMap<&str, &str> =
        grounds.env.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
    assert_eq!(kept, process, "the process's environment but its two tokens");

    let elsewhere = abs("/work/app-checkout");
    spec.cwd.clone_from(&elsewhere);
    let grounds = session_grounds(&spec, &cfg);
    let cwd = session_files(&spec, &cfg, &cfg.host).unwrap().cwd;
    assert_eq!(grounds.cwd, cwd.to_str().unwrap());
    assert_eq!(
        grounds.job_folders,
        [elsewhere, abs("/data/eileen/worktrees/job-42")],
        "a worktree apart from the working folder is a job folder too"
    );
}

#[test]
fn the_grounds_of_a_relative_folder_lie_under_the_data_folder_with_the_snapshot_named() {
    let cfg = HarnessConfig { host: host(), ..config() };
    let mut spec = coding_worker();
    spec.snapshot = Some(SnapshotManifest { session: spec.session, files: Vec::new() });
    spec.plugin_dirs = vec![abs("/data/eileen/run/snapshot"), abs("/data/eileen/plugins/other")];
    let grounds = session_grounds(&spec, &cfg);
    let cwd = PathBuf::from(abs("/data/eileen")).join(&spec.cwd);
    assert_eq!(grounds.cwd, cwd.to_str().unwrap());
    assert_eq!(grounds.job_folders, std::slice::from_ref(&grounds.cwd));
    assert_eq!(
        grounds.snapshot,
        Some(abs("/data/eileen/run/snapshot")),
        "the first plugin folder is the snapshot"
    );

    let brain_spec = brain();
    let brain = session_grounds(&brain_spec, &cfg);
    let files = session_files(&brain_spec, &cfg, &cfg.host).unwrap();
    let mut process: BTreeMap<&str, &str> = files.env.vars().collect();
    process.remove("EILEEN_HOOK_TOKEN");
    process.remove("EILEEN_SHIM_TOKEN");
    let kept: BTreeMap<&str, &str> =
        brain.env.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
    assert_eq!(kept, process, "the brain process's environment but its two tokens");
    for (name, _) in &brain.env {
        let name = name.as_str();
        let allowed = BRAIN_ALLOWLIST.iter().any(|ok| ok.eq_ignore_ascii_case(name));
        let own = SESSION_VARS.contains(&name) || off_switches::BRAIN_VARS.contains(&name);
        assert!(allowed || own, "{name} is on the brain's allowlist or Eileen's own");
    }
}

#[test]
fn the_grounds_debug_shows_counts_and_no_folder_or_value() {
    let grounds = SessionGrounds {
        cwd: abs("/home/sentinel-user/work"),
        env: vec![("SECRET".to_owned(), "sentinel-value".to_owned())],
        job_folders: vec![abs("/home/sentinel-user/work")],
        job_temp: Vec::new(),
        git_dirs: Vec::new(),
        snapshot: Some(abs("/home/sentinel-user/snapshot")),
    };
    let shown = format!("{grounds:?}");
    assert!(!shown.contains("sentinel"), "{shown}");
}
