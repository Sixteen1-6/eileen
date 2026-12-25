//! What `eileen run` resumes, which flags it refuses, and that others can tell what it started. How
//! it stops is [`Process`](super::Process)'s to test.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eileen_contracts::ids::SessionId;
use eileen_contracts::record::CoreSnapshotV1;
use eileen_stdx::clock::{Clock, SystemClock};
use eileen_supervisor::ipc::Jobs;
use eileen_trace::Redactor;

use super::{Root, RunArgs, not_built_flag, resumed};
use crate::cli::CliError;

/// Gives `use_root` the root of a run whose session is `session`.
pub(super) fn with_root<T>(session: SessionId, use_root: impl FnOnce(&Root<'_>) -> T) -> T {
    let redactor = Arc::new(Redactor::new());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let jobs = Jobs::new();
    let root = Root {
        data_dir: Path::new("data"),
        session,
        redactor: &redactor,
        clock: &clock,
        jobs: &jobs,
    };
    use_root(&root)
}

#[test]
fn a_flag_whose_part_is_not_built_is_refused_not_ignored() {
    assert_eq!(not_built_flag(&RunArgs::default()), Ok(()));
    let ok = RunArgs {
        data_dir: Some(PathBuf::from("data")),
        audio_source: Some("wav:a.wav".into()),
        audio_sink: Some("capture:b.wav".into()),
        stub_speech: Some("said.txt".into()),
        stub_harness: Some("s.ndjson".into()),
        muted: true,
        no_hud: true,
        console: true,
        ..RunArgs::default()
    };
    assert_eq!(not_built_flag(&ok), Ok(()), "flags the run honours");
    let cases = [
        (RunArgs { replay_models: Some("models".into()), ..RunArgs::default() }, "--replay-models"),
        (RunArgs { test_harness: true, ..RunArgs::default() }, "--test-harness"),
    ];
    for (args, flag) in cases {
        let Err(CliError::NotBuilt { command }) = not_built_flag(&args) else {
            panic!("{flag} is refused");
        };
        assert_eq!(command, format!("eileen run {flag}"));
    }
}

#[test]
fn only_a_run_asked_to_start_muted_resumes_a_mute() {
    let muted = resumed(&RunArgs { muted: true, ..RunArgs::default() });
    assert_eq!(
        muted,
        Some(CoreSnapshotV1 { v: 1, muted: true, ..CoreSnapshotV1::default() }),
        "the mute and nothing else"
    );
    assert_eq!(resumed(&RunArgs::default()), None, "a normal run starts afresh");
}

/// On macOS a run that has left no mark takes nobody from outside, and one that is over starts no
/// child. What each does is the supervisor's to test (`tests::jobs::macos::runs` there).
#[cfg(target_os = "macos")]
#[test]
fn a_run_leaves_its_mark_before_its_wiring_and_is_over_when_it_returns() {
    use eileen_supervisor::ipc::{IpcError, Moment, Peer};

    let data_dir = std::env::temp_dir().join(format!("e-run-mark-{}", std::process::id()));
    let args = RunArgs { data_dir: Some(data_dir.clone()), ..RunArgs::default() };
    let refused = CliError::NotBuilt { command: "what this test does not start" };
    let ended = super::run(&args, |_args, root| {
        let parent = Peer::open(std::os::unix::process::parent_id(), Moment::now()).unwrap();
        let facts = parent.facts(root.jobs);
        // Another run may have started this test, for all this one can say. That is no failure.
        let unmarked = matches!(facts, Err(IpcError::Os { call: "openat" | "readdir", .. }));
        assert!(!unmarked, "the marks are read, and this run's is among them: {facts:?}");
        Err(refused.clone())
    });
    let _best_effort = std::fs::remove_dir_all(data_dir);
    assert_eq!(ended.unwrap_err(), refused);

    let runtime = eileen_rt::runtime::build("test", None, 1).unwrap();
    let late = eileen_supervisor::ChildSpec::new("test.late", "/usr/bin/true");
    let started = runtime.block_on(async { eileen_supervisor::spawn(&late).map(drop) });
    assert!(started.is_err(), "a child that starts now would be in no mark");
}
