//! The model-alias probe against the supervised stub (BUILD.md section 2.3, WP3 acceptance
//! 6):
//! the full id read from the probe's first `system/init`, kept in `run/models.json` for that CLI
//! version, and each way a probe can fail. The stub answers `initialize` with no model list, as
//! a CLI from before `resolvedModel` does, so `resolve` falls back to these probes after it. Each script sits in the probe's own scratch folder
//! (`run/model-probe/cwd/stub.ndjson`), which the stub finds through the probe's session id,
//! since the brain's allowlist the probe starts with drops `EILEEN_STUB_SCRIPT`. That variable
//! still names a script, one whose init names another model, so a leak shows as a wrong id.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_harness::HarnessConfig;
use eileen_harness::locate::ClaudeVersion;
use eileen_harness::models::{
    ModelError, PROBE_FOLDER, Resolution, ResolvedModels, load, models_path, probe, resolve,
};
use eileen_harness::session::HostEnv;
use eileen_stub_harness::SCRIPT_ENV;
use serde_json::json;
use tokio::time::timeout;

use super::worker::Scratch;

/// A guard against a hang, far above anything a working probe needs, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// The init deadline of the test whose stub writes no init: short and a real wait, as in
/// `it::worker`, since on Windows tokio reads a child's pipes on blocking threads, which hold a
/// paused clock still.
const SHORT_DEADLINE: Duration = Duration::from_secs(1);

const CLI: ClaudeVersion = ClaudeVersion { major: 2, minor: 1, patch: 316 };
const NEXT_CLI: ClaudeVersion = ClaudeVersion { major: 2, minor: 1, patch: 317 };

/// Far less than the 10 s the probe gives its process to exit after the kill, so a probe that
/// returns within it did not wait for a stub that would have lived on.
const KILLED_WITHIN: Duration = Duration::from_secs(5);

fn init(model: &str) -> serde_json::Value {
    json!({
        "type": "system", "subtype": "init", "session_id": "probe-session", "tools": [],
        "mcp_servers": [], "model": model, "permissionMode": "dontAsk",
        "claude_code_version": "2.1.316",
    })
}

/// A script that answers the probe's user line with an init naming `model`, then text the
/// probe never reads.
fn answers(model: &str) -> String {
    let text = json!({
        "type": "assistant",
        "message": { "role": "assistant", "content": [{ "type": "text", "text": "ready" }] },
    });
    format!(
        "{}\n{}\n{}\n",
        json!({ "kind": "await_user" }),
        json!({ "kind": "event", "json": init(model) }),
        json!({ "kind": "event", "json": text }),
    )
}

/// A config whose `claude` is the stub, playing `lines` from the probe's scratch folder.
fn probe_cfg(dir: &Path, lines: &str) -> HarnessConfig {
    play_to_probe(dir, lines);
    let leaked = dir.join("leaked.ndjson");
    fs::write(&leaked, answers("claude-leaked-1")).unwrap();
    let mut vars = vec![(SCRIPT_ENV.to_owned(), leaked.display().to_string())];
    if let Some(root) = std::env::var_os("SystemRoot") {
        vars.push(("SystemRoot".to_owned(), root.to_string_lossy().into_owned()));
    }
    HarnessConfig {
        data_dir: dir.join("data"),
        claude_exe: PathBuf::from(env!("CARGO_BIN_EXE_eileen-stub-harness")),
        host: HostEnv { vars, names_ignore_case: cfg!(windows), ..HostEnv::default() },
        init_deadline: HANG,
        ..HarnessConfig::default()
    }
}

/// Leaves `lines` in the probe's scratch folder under `dir`, as the script the stub plays to it.
fn play_to_probe(dir: &Path, lines: &str) {
    let cwd = dir.join("data").join("run").join(PROBE_FOLDER).join("cwd");
    fs::create_dir_all(&cwd).unwrap();
    fs::write(cwd.join("stub.ndjson"), lines).unwrap();
}

/// Has a probe under `dir` answer `initialize` with no model list and never write an init, so a
/// resolution waits until its deadline or its drop.
pub(super) fn hanging_probe(dir: &Path) {
    play_to_probe(dir, &format!("{}\n", json!({ "kind": "delay", "ms": 600_000 })));
}

/// Has a probe under `dir` find that its alias names `model`.
pub(super) fn answering_probe(dir: &Path, model: &str) {
    play_to_probe(dir, &answers(model));
}

async fn probed(cfg: &HarnessConfig, alias: &str) -> Result<String, ModelError> {
    timeout(HANG + HANG, probe(cfg, alias)).await.expect("the probe hung")
}

#[tokio::test]
async fn the_probe_takes_the_first_init_and_kills_a_cli_that_would_go_on() {
    let dir = Scratch::new();
    // After its inits the stub waits ten minutes with its stdin open: only the kill ends it.
    let lines = [
        json!({ "kind": "await_user" }),
        json!({ "kind": "event", "json": init("claude-haiku-5-5") }),
        json!({ "kind": "event", "json": init("claude-second-1") }),
        json!({ "kind": "delay", "ms": 600_000 }),
    ];
    let script = lines.map(|line| line.to_string()).join("\n") + "\n";
    let cfg = probe_cfg(&dir, &script);
    let found = timeout(KILLED_WITHIN, probe(&cfg, "haiku")).await;
    assert_eq!(found, Ok(Ok("claude-haiku-5-5".to_owned())), "the first init, then the kill");
}

#[tokio::test]
async fn resolve_probes_an_alias_once_per_cli_version_and_keeps_the_answer() {
    let dir = Scratch::new();
    let mut cfg = probe_cfg(&dir, &answers("claude-haiku-5-5"));
    let routing = BTreeMap::from([("fast".to_owned(), "haiku".to_owned())]);
    let expected = ResolvedModels {
        cli_version: "2.1.316".to_owned(),
        models: BTreeMap::from([("haiku".to_owned(), "claude-haiku-5-5".to_owned())]),
    };
    let first =
        timeout(HANG + HANG, resolve(&cfg, &routing, Some(CLI), &ResolvedModels::default(), None))
            .await
            .unwrap();
    assert_eq!(first, Resolution { models: expected.clone(), error: None }, "probed");
    assert_eq!(load(&cfg.data_dir, CLI).await, expected, "kept in run/models.json");
    assert!(models_path(&cfg.data_dir).is_file(), "the file the plan names");

    // Under the same version nothing is started: a probe would fail on the missing executable.
    let stub = std::mem::replace(&mut cfg.claude_exe, dir.join("no-such-claude"));
    let cached = resolve(&cfg, &routing, Some(CLI), &ResolvedModels::default(), None).await;
    assert_eq!(cached, Resolution { models: expected, error: None }, "from the file");
    let again = resolve(&cfg, &routing, Some(NEXT_CLI), &ResolvedModels::default(), None).await;
    assert_eq!(
        again.error,
        Some(ModelError::Spawn { kind: std::io::ErrorKind::NotFound }),
        "a new CLI version probes again"
    );
    cfg.claude_exe = stub;
    let next = timeout(
        HANG + HANG,
        resolve(&cfg, &routing, Some(NEXT_CLI), &ResolvedModels::default(), None),
    )
    .await
    .unwrap();
    assert_eq!(next.error, None, "probed under the new version");
    assert_eq!(load(&cfg.data_dir, NEXT_CLI).await, next.models, "kept under the new version");
}

#[tokio::test]
async fn an_init_that_names_no_full_id_is_refused() {
    let dir = Scratch::new();
    let cfg = probe_cfg(&dir, &answers("haiku"));
    assert_eq!(probed(&cfg, "haiku").await, Err(ModelError::NotFullId));
}

#[tokio::test]
async fn a_probe_that_ends_before_its_init_gives_no_id() {
    let dir = Scratch::new();
    let crash =
        format!("{}\n{}\n", json!({ "kind": "await_user" }), json!({ "kind": "crash", "code": 3 }));
    let cfg = probe_cfg(&dir, &crash);
    assert_eq!(probed(&cfg, "haiku").await, Err(ModelError::Ended));
}

#[tokio::test]
async fn a_probe_with_no_init_by_its_deadline_gives_up() {
    let dir = Scratch::new();
    // After its last line the stub waits for stdin to close, which the probe holds open.
    let silent = format!("{}\n", json!({ "kind": "await_user" }));
    let cfg = HarnessConfig { init_deadline: SHORT_DEADLINE, ..probe_cfg(&dir, &silent) };
    assert_eq!(probed(&cfg, "haiku").await, Err(ModelError::Deadline { secs: 1 }));
}
