//! `ClaudeWorker::start` against the signed-in claude CLI on the owner's PC (`cargo xtask test
//! --owner`; the default profiles skip `real_claude::`). First the model-alias probe resolves the
//! default config's fast alias to the full id the session is given (section 2.3); it writes one
//! user line and is killed at that turn's `system/init`, before the model answers. The worker
//! then writes no user line, so no model turn runs for it: it shows that the CLI answers the
//! readiness requests (`initialize`, then `mcp_status`) before any user line, which the
//! amendment of 2026-11-01 (#161) builds readiness on. The session's `eileen-shim` path names
//! no file, so the CLI reports the `eileen` server as failed and `start` refuses the session at
//! once, instead of waiting for a `system/init` that never comes.
//!
//! The init deadline stays at its default (`eileen_harness::INIT_DEADLINE`), since a cold start
//! on a loaded PC took 30 to 111 s (section 0) and a shorter one could fail a CLI that answers
//! correctly. Any deadline fails a start that waits for the init, because none comes before a
//! user line.
//!
//! The worker starts under the worker denylist, so a second test checks the brain's policy, the
//! constructed allowlist of section 2.12 for this host: `claude auth status`, in the environment
//! a brain session starts with, exits 0, so the CLI finds the user's sign-in with nothing but
//! the list (`USERPROFILE` on Windows, `HOME` on Linux). It runs no model turn, and reads only
//! the exit code, as `eileen doctor claude` does.
//!
//! `bypass` has the sessions that start under the user's bypass mode, which do run model turns.

#[cfg(unix)]
mod bypass;

use std::path::PathBuf;
use std::sync::Arc;

use eileen_contracts::config::RoutingConfig;
use eileen_contracts::harness::{
    EnvPolicy, HookEndpoint, SessionSpec, SessionToken, ShimEndpoint, WorkerEvent,
};
use eileen_contracts::ids::{TraceCtx, WorkerSessionId};
use eileen_contracts::jobs::{JobKind, Route, Toolset};
use eileen_harness::cli::doctor::{
    AUTH_STATUS_DEADLINE, BLOCKING_THREADS, Probe, ProbeRunner as _, SupervisedRunner,
};
use eileen_harness::locate::{LocateEnv, locate_claude};
use eileen_harness::models::{FULL_ID_PREFIX, is_full_id, probe};
use eileen_harness::session::{HostEnv, session_files};
use eileen_harness::{ClaudeWorker, DriverError, HarnessConfig, WorkerDriver as _};
use eileen_supervisor::{ChildClass, ChildSpec};
use eileen_trace::Redactor;

/// The default config's fast alias: aliases live only in config (section 2.3), and neither probe
/// waits for a model's answer, so the cheapest is enough.
fn fast_alias() -> String {
    let routing = RoutingConfig::default();
    routing.models.get("fast").cloned().expect("the default config names a fast model")
}

fn spec(session: WorkerSessionId, model: String) -> SessionSpec {
    SessionSpec {
        session,
        pool: None,
        kind: JobKind::Coding,
        route: Route::CLAUDE,
        model,
        effort: None,
        cwd: format!("run/{session}/cwd"),
        worktree: None,
        snapshot_ref: None,
        append_system_prompt: String::new(),
        toolsets: vec![Toolset::Worker],
        allowed_tools: Vec::new(),
        extra_mcp_servers: Vec::new(),
        builtin_tools: Vec::new(),
        disallowed_tools: Vec::new(),
        plugin_dirs: Vec::new(),
        snapshot: None,
        resume_session: None,
        chrome: false,
        bypass: false,
        env: EnvPolicy::WorkerDenylist,
        build_slot: None,
        memory_limit_mb: None,
        trace: TraceCtx::default(),
        hook_endpoint: HookEndpoint {
            port: 9,
            path: "hooks".to_owned(),
            token: SessionToken::new("hook-token-for-a-probe".to_owned()),
        },
        shim: ShimEndpoint {
            pipe: "eileen-probe-pipe".to_owned(),
            token: SessionToken::new("shim-token-for-a-probe".to_owned()),
        },
    }
}

/// Where this PC's claude CLI is found: the test's own `PATH`, `%APPDATA%`, home folder, npm
/// prefix and nvm folder.
fn locate_env() -> LocateEnv {
    LocateEnv {
        path_dirs: std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect())
            .unwrap_or_default(),
        appdata: std::env::var_os("APPDATA").map(PathBuf::from),
        home: std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(PathBuf::from),
        npm_prefix: std::env::var_os("NPM_CONFIG_PREFIX").map(PathBuf::from),
        nvm_dir: std::env::var_os("NVM_DIR").map(PathBuf::from),
        windows: cfg!(windows),
    }
}

/// The user's environment, read as the runtime reads it, with this OS's rule for names.
fn host() -> HostEnv {
    HostEnv {
        vars: std::env::vars().collect(),
        names_ignore_case: cfg!(windows),
        ..HostEnv::default()
    }
}

#[tokio::test]
async fn start_is_answered_through_mcp_status_before_any_user_line() {
    let install = locate_claude(&locate_env()).expect("the claude CLI is installed on this PC");
    let dir = std::env::temp_dir().join(format!("eileen-real-claude-{}", std::process::id()));
    let cfg = HarnessConfig {
        data_dir: dir.join("data"),
        shim_exe: dir.join("no-such-eileen-shim.exe"),
        claude_exe: install.exe,
        host: host(),
        ..HarnessConfig::default()
    };
    let model = probe(&cfg, &fast_alias()).await;
    assert!(model.as_deref().is_ok_and(is_full_id), "the alias resolves to a full id: {model:?}");
    let model = model.unwrap_or_default();
    let mut worker = ClaudeWorker::new(cfg, Arc::new(Redactor::new()));
    let started =
        worker.start(spec(WorkerSessionId::from_parts(1_700_000_000_000, 11), model)).await;
    let _removed: std::io::Result<()> = std::fs::remove_dir_all(&dir);
    assert_eq!(
        started.err(),
        Some(DriverError::EileenNotConnected),
        "mcp_status answered before any user line, reporting the missing shim"
    );
    let next: Option<WorkerEvent> = worker.next_event().await;
    assert_eq!(next, None, "a refused session gives no event");
}

/// `claude auth status` in the environment a brain session starts with, built by
/// `session_files` from a brain's spec under `EnvPolicy::ConstructedAllowlist`, read by its exit
/// code alone, as `eileen doctor claude` reads it: standard output is null and standard error is
/// drained and dropped, since both name the account. Exit code 0 shows the CLI finds the user's
/// sign-in with nothing but this host's list; the CLI reads its own files, and this test opens
/// none of them.
#[test]
fn the_cli_is_signed_in_under_the_brains_allowlist() {
    let install = locate_claude(&locate_env()).expect("the claude CLI is installed on this PC");
    let dir = std::env::temp_dir().join(format!("eileen-real-brain-{}", std::process::id()));
    let cfg = HarnessConfig {
        data_dir: dir.join("data"),
        shim_exe: dir.join("no-such-eileen-shim.exe"),
        ..HarnessConfig::default()
    };
    // `auth status` takes no model, but a spec builds only with a full id.
    let model = format!("{FULL_ID_PREFIX}unused");
    let brain = SessionSpec {
        kind: JobKind::Act,
        toolsets: vec![Toolset::Brain, Toolset::Act],
        env: EnvPolicy::ConstructedAllowlist,
        ..spec(WorkerSessionId::from_parts(1_700_000_000_000, 12), model)
    };
    let files = session_files(&brain, &cfg, &host()).expect("the brain's session files build");
    let mut child = ChildSpec::new("claude.doctor", install.exe)
        .args(["auth", "status"])
        .envs(files.env.vars())
        .class(ChildClass::Tool);
    child.env_clear = true;
    child.piped = false;
    child.raw_stderr = true;
    let runtime = eileen_rt::runtime::build("auth-probe", Some(1), BLOCKING_THREADS)
        .expect("a runtime for the probe");
    let auth = Probe { spec: child, deadline: AUTH_STATUS_DEADLINE };
    let answer = SupervisedRunner::new(&runtime).run(&auth);
    assert_eq!(
        answer.map(|output| output.exit_code),
        Ok(Some(0)),
        "the CLI is signed in under the brain's allowlist"
    );
}
