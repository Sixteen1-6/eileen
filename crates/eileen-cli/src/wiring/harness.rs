//! The harness `eileen run` starts: its configuration from this machine, the runtime's session
//! registry as its [`Endpoints`], and the trace guard's redactor.
//!
//! - **Data folder.** One string for both: a full path and, on Windows and Linux, its final path.
//!   The harness builds each session's own folders from it and the registry places paths against
//!   it, so a session's own folder never reads as Eileen's data.
//! - **Jobs folder.** The one [`super::jobs`] gives the run, as its final path too, for a home or an
//!   `.eileen` that is a link: in Windows' form the registry takes a job's folder as it is written.
//!   A Mesh node has none.
//! - **Configuration.** `eileen-shim` beside `eileen` as the dispatcher names it, the `claude`
//!   executable `locate_claude` finds from the process's `PATH`, `%APPDATA%`, profile, npm
//!   prefix and nvm folder, and the process's environment, from which each session's is built,
//!   with the toolchain folders `toolchain_dirs` finds off Windows for a coding job's `PATH`.
//!   A part that cannot be found is left empty, which the harness refuses at a session's start,
//!   and a `harness.unset` warning names it: the rest of Eileen still runs.
//! - **The stub.** With `--stub-harness` the executable is [`Stub`]'s, no `claude` is looked for,
//!   and the registry's endpoints hand each session the script.
//! - **Jobs.** The run's registry of jobs, which the servers check callers against: each
//!   session's process enters it under the session's key, so its hooks and its shim are taken
//!   as that session's.
//! - **Brain and models.** From the same `routing` the core runs with: the brain's slots
//!   (`routing.brain`, and `routing.fallback_brain` when it differs), the names each session's
//!   model is resolved through (`routing.models`), and the located CLI's version, under which
//!   the harness keeps what it resolved when the install layout records one (for the run only
//!   otherwise). The harness resolves a name when the first session naming it starts, so
//!   nothing here waits on the CLI.
//! - **Run-wide folders.** Read once here on Windows and Linux, in the OS's own layout
//!   ([`RunWide::read`], then their final paths and the data folder's, through the servers'
//!   probe); a `paths.partial` warning names the variables it could not use and counts the
//!   folders it could not resolve. Elsewhere the lists are empty, and every path is `Unknown`
//!   anyway, since no probe reads it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eileen_contracts::config::{BackendChoice, RoutingConfig};
use eileen_harness::locate::{ClaudeInstall, LocateEnv, locate_claude, toolchain_dirs};
use eileen_harness::session::HostEnv;
use eileen_harness::{BrainModel, BrainSetup, Doing, HarnessConfig, SessionEndpoints};
use eileen_runtime::Component;
use eileen_runtime::cli::{Root, shim_path};
use eileen_runtime::paths::PathProbe;
use eileen_runtime::paths::wide::RunWide;
use eileen_supervisor::ipc::Jobs;
use eileen_trace::names;

use super::endpoints::{Endpoints, Registry};
use super::routes::stub::{Scripted, Stub};

/// What a harness is made of. A Mesh node changes the configuration before it makes its own
/// (section 6.13): it runs no brain, and its agents' calls may wait longer.
pub(crate) struct Parts {
    /// Its configuration from this machine.
    pub(crate) config: HarnessConfig,
    /// How each session it starts reaches this process.
    pub(crate) endpoints: Arc<dyn SessionEndpoints>,
}

/// The harness over `registry`, for the run `root` describes, with the core's `routing`,
/// recording in `doing` what each session is on, with `stub` in place of `claude` when there is
/// one, whose general jobs work in `jobs_dir` when there is one.
#[must_use]
pub fn component(
    root: &Root<'_>,
    registry: Registry,
    routing: &RoutingConfig,
    doing: &Doing,
    stub: Option<Stub>,
    jobs_dir: Option<PathBuf>,
) -> Box<dyn Component> {
    let Parts { config, endpoints } = parts(root, registry, routing, doing, stub, jobs_dir);
    eileen_harness::component(&config, endpoints, Arc::clone(root.redactor))
}

/// The parts of [`component`]'s harness, whose configuration holds `jobs_dir` as its final path.
#[must_use]
pub(crate) fn parts(
    root: &Root<'_>,
    registry: Registry,
    routing: &RoutingConfig,
    doing: &Doing,
    stub: Option<Stub>,
    jobs_dir: Option<PathBuf>,
) -> Parts {
    let (data_dir, jobs_dir, wide) = run_wide(root, jobs_dir, &*registry.probe);
    let folder = PathBuf::from(&data_dir);
    let config = config(folder, std::env::vars_os(), routing, root.jobs, doing, stub.as_ref());
    let config = HarnessConfig { jobs_dir, ..config };
    let endpoints = Endpoints::new(registry, data_dir, wide);
    let endpoints: Arc<dyn SessionEndpoints> = match stub {
        Some(stub) => Arc::new(Scripted { endpoints, stub }),
        None => Arc::new(endpoints),
    };
    Parts { config, endpoints }
}

/// The harness's configuration over Eileen's data folder `data_dir`, as the run-wide scope
/// holds it, in the environment `vars`, with the core's `routing`, the run's `jobs`, the record
/// `doing` the dispatcher reads, and `stub` in place of `claude` when there is one.
#[must_use]
pub fn config(
    data_dir: PathBuf,
    vars: impl IntoIterator<Item = (OsString, OsString)>,
    routing: &RoutingConfig,
    jobs: &Jobs,
    doing: &Doing,
    stub: Option<&Stub>,
) -> HarnessConfig {
    let mut vars: Vec<(String, String)> = vars
        .into_iter()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    let shim_exe = shim_path().unwrap_or_else(|error| {
        tracing::warn!(name: names::HARNESS_UNSET, part = "shim", error = %error);
        PathBuf::new()
    });
    let (install, search) = if let Some(stub) = stub {
        vars.push(stub.var());
        (None, None)
    } else {
        let search = locate_env(&vars);
        (claude(&search), Some(search))
    };
    let mut host = HostEnv { vars, names_ignore_case: cfg!(windows), ..HostEnv::default() };
    host.toolchain_dirs = toolchain_dirs(&host, install.as_ref());
    let (claude_exe, claude_version) = match (stub, install) {
        (Some(stub), _) => (stub.exe().to_path_buf(), None),
        (None, Some(install)) => (install.exe, install.version),
        (None, None) => (PathBuf::new(), None),
    };
    HarnessConfig {
        data_dir,
        shim_exe,
        claude_exe,
        search,
        host,
        jobs: Some(jobs.clone()),
        doing: doing.clone(),
        brain: Some(brain(routing)),
        models: routing.models.clone(),
        claude_version,
        ..HarnessConfig::default()
    }
}

/// The located `claude`; a warning, when there is none.
fn claude(search: &LocateEnv) -> Option<ClaudeInstall> {
    match locate_claude(search) {
        Ok(install) => Some(install),
        Err(error) => {
            tracing::warn!(name: names::HARNESS_UNSET, part = "claude", error = %error);
            None
        }
    }
}

/// The brain's slots: `routing.brain` for the primary and its spare, and
/// `routing.fallback_brain` for the fallback only when it differs, as section 2.3 keeps one.
#[must_use]
pub fn brain(routing: &RoutingConfig) -> BrainSetup {
    let model =
        |choice: &BackendChoice| BrainModel { route: choice.backend, model: choice.model.clone() };
    BrainSetup {
        primary: model(&routing.brain),
        fallback: (routing.fallback_brain != routing.brain).then(|| model(&routing.fallback_brain)),
    }
}

/// Where to look for the CLI: the process's `PATH`, `%APPDATA%`, profile, npm prefix and nvm
/// folder.
fn locate_env(vars: &[(String, String)]) -> LocateEnv {
    let windows = cfg!(windows);
    let get = |wanted: &str| {
        vars.iter()
            .rev()
            .find(
                |(name, _)| {
                    if windows { name.eq_ignore_ascii_case(wanted) } else { name == wanted }
                },
            )
            .map(|(_, value)| value.as_str())
    };
    LocateEnv {
        path_dirs: get("PATH")
            .map(|path| std::env::split_paths(path).collect())
            .unwrap_or_default(),
        appdata: get("APPDATA").map(PathBuf::from),
        home: get(if windows { "USERPROFILE" } else { "HOME" }).map(PathBuf::from),
        npm_prefix: get("NPM_CONFIG_PREFIX")
            .or_else(|| get("npm_config_prefix"))
            .map(PathBuf::from),
        nvm_dir: get("NVM_DIR").map(PathBuf::from),
        windows,
    }
}

/// Eileen's data folder and the jobs folder `jobs_dir` as the classifier compares them, and the
/// run-wide lists, all read through `probe`.
#[cfg(any(windows, target_os = "linux"))]
fn run_wide(
    root: &Root<'_>,
    jobs_dir: Option<PathBuf>,
    probe: &dyn PathProbe,
) -> (String, Option<PathBuf>, RunWide) {
    use eileen_runtime::paths::PathForm;
    use eileen_runtime::paths::wide::AT_START;

    let mut wide = RunWide::read(PathForm::NATIVE, var).finals(probe, AT_START);
    let data_dir = wide.final_folder(absolute(root.data_dir), probe, AT_START);
    let jobs_dir = jobs_dir.map(|folder| {
        let found = wide.final_folder(absolute(&folder), probe, AT_START);
        PathBuf::from(super::jobs::plain(&found))
    });
    if !wide.unread.is_empty() || wide.unresolved > 0 {
        tracing::warn!(
            name: names::PATHS_PARTIAL,
            unread = ?wide.unread,
            unresolved = wide.unresolved
        );
    }
    (data_dir, jobs_dir, wide)
}

/// The process's variable `name`: a function, not `std::env::var_os` itself, so it takes a
/// name of any lifetime.
#[cfg(any(windows, target_os = "linux"))]
fn var(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

/// Both folders as they are, and no run-wide lists on an OS whose layout is not written yet.
#[cfg(not(any(windows, target_os = "linux")))]
fn run_wide(
    root: &Root<'_>,
    jobs_dir: Option<PathBuf>,
    _probe: &dyn PathProbe,
) -> (String, Option<PathBuf>, RunWide) {
    (absolute(root.data_dir), jobs_dir, RunWide::default())
}

/// `path` as a full path, against the process's folder when it is relative; as written when
/// even that fails, which the classifier then reads as no full path.
fn absolute(path: &Path) -> String {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests;
