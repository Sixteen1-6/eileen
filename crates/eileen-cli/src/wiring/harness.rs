//! The harness `eileen run` starts: its configuration from this machine, the runtime's session
//! registry as its [`Endpoints`], and the trace guard's redactor.
//!
//! - **Data folder.** One string for both: a full path and, on Windows, its final path. The
//!   harness builds each session's own folders from it and the registry places paths against
//!   it, so a session's own folder never reads as Eileen's data.
//! - **Configuration.** `eileen-shim` beside `eileen` as the dispatcher names it, the `claude`
//!   executable `locate_claude` finds from the process's `PATH`, `%APPDATA%` and profile, and
//!   the process's environment, from which each session's is built. A part that cannot be
//!   found is left empty, which the harness refuses at a session's start, and a
//!   `harness.unset` warning names it: the rest of Eileen still runs. No brain yet: the
//!   brain's models are resolved at start in the next part.
//! - **Run-wide folders.** Read once here on Windows ([`RunWide::read`], then their final
//!   paths and the data folder's); a `paths.partial` warning names the variables it could not
//!   use and counts the folders it could not resolve. Elsewhere the lists are empty until
//!   WP10 reads Linux's, and every path is `Unknown` anyway until the runtime's classifier
//!   reads Unix paths.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eileen_harness::HarnessConfig;
use eileen_harness::locate::{LocateEnv, locate_claude};
use eileen_harness::session::HostEnv;
use eileen_runtime::Component;
use eileen_runtime::cli::{Root, shim_path};
use eileen_runtime::paths::wide::RunWide;
use eileen_runtime::sessions::Sessions;
use eileen_trace::names;

use super::endpoints::Endpoints;

/// The harness over `sessions`, for the run `root` describes.
#[must_use]
pub fn component(root: &Root<'_>, sessions: Sessions) -> Box<dyn Component> {
    let (data_dir, wide) = run_wide(root);
    let cfg = config(PathBuf::from(&data_dir), std::env::vars_os());
    let endpoints = Arc::new(Endpoints::new(sessions, data_dir, wide));
    eileen_harness::component(&cfg, endpoints, Arc::clone(root.redactor))
}

/// The harness's configuration over Eileen's data folder `data_dir`, as the run-wide scope
/// holds it, in the environment `vars`.
#[must_use]
pub fn config(
    data_dir: PathBuf,
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> HarnessConfig {
    let vars: Vec<(String, String)> = vars
        .into_iter()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    let shim_exe = shim_path().unwrap_or_else(|error| {
        tracing::warn!(name: names::HARNESS_UNSET, part = "shim", error = %error);
        PathBuf::new()
    });
    let claude_exe = match locate_claude(&locate_env(&vars)) {
        Ok(install) => install.exe,
        Err(error) => {
            tracing::warn!(name: names::HARNESS_UNSET, part = "claude", error = %error);
            PathBuf::new()
        }
    };
    let host = HostEnv { vars, names_ignore_case: cfg!(windows), ..HostEnv::default() };
    HarnessConfig { data_dir, shim_exe, claude_exe, host, ..HarnessConfig::default() }
}

/// Where to look for the CLI: the process's `PATH`, `%APPDATA%` and profile.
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
        windows,
    }
}

/// Eileen's data folder as the classifier compares it, and the run-wide lists.
#[cfg(windows)]
fn run_wide(root: &Root<'_>) -> (String, RunWide) {
    use eileen_runtime::paths::wide::AT_START;

    let probe = eileen_shell_win::WinPathProbe::new(Arc::clone(root.clock));
    let mut wide = RunWide::read(var).finals(&probe, AT_START);
    let data_dir = wide.data_folder(absolute(root.data_dir), &probe, AT_START);
    if !wide.unread.is_empty() || wide.unresolved > 0 {
        tracing::warn!(
            name: names::PATHS_PARTIAL,
            unread = ?wide.unread,
            unresolved = wide.unresolved
        );
    }
    (data_dir, wide)
}

/// The process's variable `name`: a function, not `std::env::var_os` itself, so it takes a
/// name of any lifetime.
#[cfg(windows)]
fn var(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

/// Eileen's data folder, and no run-wide lists until WP10 reads Linux's.
#[cfg(not(windows))]
fn run_wide(root: &Root<'_>) -> (String, RunWide) {
    (absolute(root.data_dir), RunWide::default())
}

/// `path` as a full path, against the process's folder when it is relative; as written when
/// even that fails, which the classifier then reads as no full path.
fn absolute(path: &Path) -> String {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().into_owned()
}
