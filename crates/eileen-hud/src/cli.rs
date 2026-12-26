//! The `eileen-hud` command line: it runs the HUD process, which reads the core's state lines from
//! standard input and writes the clicks that count to standard output. Built for macOS; elsewhere
//! it says that it is not built yet.

use std::io::{self, Write as _};
use std::process::ExitCode;

use clap::Parser;

/// Why a command of this crate failed.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    /// The command exists, and WP8 has not built it for this system yet.
    #[error("`{command}` is not built yet (WP8 builds it)")]
    NotBuilt {
        /// The command as the user typed it, without its arguments.
        command: &'static str,
    },
    /// The log could not start.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[error("the log could not start: {0}")]
    Trace(#[from] eileen_trace::TraceError),
    /// The HUD has no windows here.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[error("the HUD cannot be shown: {0}")]
    NoWindows(#[from] eileen_platform::PlatformError),
    /// The HUD process ended before the core did.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[error("{0}")]
    Ended(#[from] crate::process::RunError),
}

/// `eileen-hud`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Parser)]
#[command(name = "eileen-hud", version, about = "Eileen's on-screen layer")]
pub struct HudCli;

/// Runs `eileen-hud` until the core closes its pipe. Only on the first thread of the process.
///
/// # Errors
///
/// [`CliError`].
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn run(_cli: HudCli) -> Result<(), CliError> {
    use eileen_trace::{Console, ProcessKind, TraceConfig};

    // The core's supervisor takes what a child says on stderr into the core's own log.
    let config = TraceConfig {
        console: Console::Always,
        console_filter: "debug".to_owned(),
        ..TraceConfig::new(None)
    };
    let _trace = eileen_trace::init(ProcessKind::Hud, &config)?;
    let surface = eileen_hud_mac::MacHudSurface::new()?;
    if std::env::var_os("EILEEN_HUD_TRIAL").is_some() {
        surface.share();
    }
    Ok(crate::process::run(surface, io::stdin(), io::stdout(), eileen_stdx::clock::system())?)
}

/// Runs `eileen-hud`.
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub const fn run(_cli: HudCli) -> Result<(), CliError> {
    Err(CliError::NotBuilt { command: "eileen-hud" })
}

/// The `eileen-hud` binary: parses its command line, runs it, and reports a failure on
/// standard error. Returns the process's exit code, so no destructor or log flush is skipped.
#[must_use]
pub fn main() -> ExitCode {
    match HudCli::try_parse() {
        Ok(cli) => match run(cli) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => failure(&error),
        },
        Err(error) => usage_exit(&error),
    }
}

/// Prints clap's help, version or usage error and returns its exit code: 0 for help and
/// version, 2 for a usage error.
fn usage_exit(error: &clap::Error) -> ExitCode {
    let printed = error.print();
    if error.use_stderr() || printed.is_err() { ExitCode::from(2) } else { ExitCode::SUCCESS }
}

/// Reports a failed command on standard error and returns exit code 1.
fn failure(error: &impl std::fmt::Display) -> ExitCode {
    match writeln!(io::stderr().lock(), "Error: {error}") {
        Ok(()) | Err(_) => ExitCode::FAILURE,
    }
}
