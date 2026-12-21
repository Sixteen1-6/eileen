//! What `eileen run` runs (section 3.3.15): the core's configuration and ports, and each crate's
//! `component(cfg)`, with the recording's responder in place of the harness under
//! `--replay-models`. WP0's stubs return components that accept their effects and do nothing.
//!
//! - **Ports.** The intent resolver is slice S1's `SliceResolver` until WP7 builds
//!   `eileen-intent`; the dictation cleaner, the settings validator and the skill engine are
//!   their crates' own.
//! - **Servers.** The runtime's loopback endpoint and dispatcher, made through
//!   `eileen_runtime::cli::servers` with the parts of [`server_parts`]: the platform's path
//!   probe, no session origins yet, and the machine's owner pipe.
//! - **Local time.** On Windows the PC's offsets from UTC for this year and the next come from
//!   `eileen-shell-win`'s zone reader; when it cannot read them, and off Windows until WP10, the
//!   core speaks UTC, and on Windows a `local_time.unread` warning says so.

use eileen_audio::AudioConfig;
use eileen_core::{CoreConfig, CorePorts, LocalTime};
use eileen_learn::LearnConfig;
use eileen_runtime::Component;
use eileen_runtime::bootstrap::SliceResolver;
use eileen_runtime::cli::{CliError, Root, RunArgs, Wired, servers};

mod servers;

pub use servers::parts as server_parts;

/// Everything a run with these arguments runs: the core of [`core()`], then the runtime's
/// servers, all made and none started.
///
/// # Errors
///
/// A part that could not be made, named: a server's port or pipe, Eileen's own executable, or
/// the OS's random generator.
pub fn wire(args: &RunArgs, root: &Root<'_>) -> Result<Wired, CliError> {
    let mut wired = core(args);
    wired.components.extend(servers(root, server_parts(root))?.components);
    Ok(wired)
}

/// The core's configuration and ports and the components of [`components`], which need no
/// part of the machine but the zone reader.
#[must_use]
pub fn core(args: &RunArgs) -> Wired {
    let config = CoreConfig { local_time: local_time(), ..CoreConfig::default() };
    Wired { config, ports: ports(), components: components(args) }
}

/// The core's pure parts.
#[must_use]
pub fn ports() -> CorePorts {
    CorePorts {
        resolver: Box::new(SliceResolver),
        cleaner: Box::new(eileen_dictation::Cleaner),
        settings: Box::new(eileen_config::Validator),
        skills: Box::new(eileen_skills::Engine),
    }
}

/// The components for a run with these arguments.
#[must_use]
pub fn components(args: &RunArgs) -> Vec<Box<dyn Component>> {
    let models = match &args.replay_models {
        Some(dir) => eileen_replay::responder(dir),
        // `eileen_harness::component` once `wp2/s1-live` has the session registry to give it.
        None => eileen_harness::unwired(),
    };
    let mut components = vec![
        models,
        eileen_audio::component(&AudioConfig::default()),
        eileen_learn::component(&LearnConfig),
    ];
    components.extend(platform_components());
    components
}

/// The shell: the tray, hotkeys, Raw Input and toasts.
#[cfg(windows)]
fn platform_components() -> Vec<Box<dyn Component>> {
    vec![eileen_shell_win::component(&eileen_shell_win::ShellConfig)]
}

/// None yet: WP10 wires `eileen-shell-linux` here.
#[cfg(not(windows))]
const fn platform_components() -> Vec<Box<dyn Component>> {
    Vec::new()
}

/// The PC's offsets from UTC from the start of this year to the end of the next, read from the
/// system's time zone.
#[cfg(windows)]
fn local_time() -> LocalTime {
    use eileen_core::LocalOffset;
    use eileen_stdx::clock::Clock as _;

    let year = eileen_stdx::clock::system().wall().date().y;
    match eileen_shell_win::zone::local_offsets(year) {
        Ok(zone) => LocalTime {
            initial_offset_min: zone.initial_min,
            changes: zone
                .changes
                .into_iter()
                .map(|(from, offset_min)| LocalOffset { from, offset_min })
                .collect(),
        },
        Err(error) => {
            tracing::warn!(name: eileen_trace::names::LOCAL_TIME_UNREAD, error = %error);
            LocalTime::default()
        }
    }
}

/// UTC: `eileen-shell-linux` has no zone reader yet (WP10).
#[cfg(not(windows))]
fn local_time() -> LocalTime {
    LocalTime::default()
}
