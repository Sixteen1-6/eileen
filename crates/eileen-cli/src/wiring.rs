//! What `eileen run` runs (section 3.3.15): the core's configuration and ports, and each crate's
//! `component(cfg)`, with the recording's responder in place of the harness under
//! `--replay-models`. WP0's stubs return components that accept their effects and do nothing.
//!
//! - **Ports.** The intent resolver is slice S1's `SliceResolver` until WP7 builds
//!   `eileen-intent`; the dictation cleaner, the settings validator and the skill engine are
//!   their crates' own.
//! - **Servers.** The runtime's loopback endpoint and dispatcher, made through
//!   `eileen_runtime::cli::servers` with the parts of [`server_parts`]: the platform's path
//!   probe, no session origins yet, and the machine's owner pipe. They are made first, since
//!   the harness registers its sessions in their registry.
//! - **Harness.** [`harness::component`]: its configuration from this machine and the
//!   registry as its [`endpoints::Endpoints`], with no brain until the brain's models are
//!   resolved at start.
//! - **Local time.** The PC's offsets from UTC for this year and the next come from the shell
//!   crate's zone reader, `eileen-shell-win`'s on Windows and `eileen-shell-linux`'s
//!   (`/etc/localtime`) on Linux; when it cannot read them, the core speaks UTC and a
//!   `local_time.unread` warning says so. On any other OS the core speaks UTC.

use eileen_audio::AudioConfig;
use eileen_core::{CoreConfig, CorePorts, LocalTime};
use eileen_learn::LearnConfig;
use eileen_runtime::Component;
use eileen_runtime::bootstrap::SliceResolver;
use eileen_runtime::cli::{CliError, Root, RunArgs, Wired, servers};
use eileen_runtime::sessions::Sessions;

pub mod endpoints;
pub mod harness;
mod servers;

pub use servers::parts as server_parts;

/// Everything a run with these arguments runs: the runtime's servers, then the core of
/// [`core()`] with the models of [`models`] over the servers' session registry, all made and
/// none started.
///
/// # Errors
///
/// A part that could not be made, named: a server's port or pipe, Eileen's own executable, or
/// the OS's random generator.
pub fn wire(args: &RunArgs, root: &Root<'_>) -> Result<Wired, CliError> {
    let made = servers(root, server_parts(root))?;
    let mut wired = core(models(args, root, made.sessions));
    wired.components.extend(made.components);
    Ok(wired)
}

/// What answers the core's brain and worker effects: the recording's responder under
/// `--replay-models`, otherwise the harness over `sessions`.
#[must_use]
pub fn models(args: &RunArgs, root: &Root<'_>, sessions: Sessions) -> Box<dyn Component> {
    match &args.replay_models {
        Some(dir) => eileen_replay::responder(dir),
        None => harness::component(root, sessions),
    }
}

/// The core's configuration and ports and the components of [`components`] around `models`,
/// which need no part of the machine but the zone reader.
#[must_use]
pub fn core(models: Box<dyn Component>) -> Wired {
    let config = CoreConfig { local_time: local_time(), ..CoreConfig::default() };
    Wired { config, ports: ports(), components: components(models) }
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

/// The components of every run, `models` first.
#[must_use]
pub fn components(models: Box<dyn Component>) -> Vec<Box<dyn Component>> {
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

/// The shell: toasts, and the tray's mute item and the mute hotkey, each of which only mutes.
/// Its module doc says what it leaves out (unmute, approve, deny) and why.
#[cfg(target_os = "linux")]
fn platform_components() -> Vec<Box<dyn Component>> {
    let config = eileen_shell_linux::ShellConfig {
        // The component starts a bridge of its own until `wp10/shell-linux-platform` gives the
        // process one bridge for the shell and the probes to share.
        bridge: None,
        // `wp2/s1-live` passes the loaded configuration's `hotkeys.mute`; until settings load,
        // the mute chord is the default configuration's, as the core's `config` is.
        mute_chord: eileen_contracts::config::HotkeysConfig::default().mute,
        ..eileen_shell_linux::ShellConfig::default()
    };
    vec![eileen_shell_linux::component(&config)]
}

/// None: section 3.1 gives `eileen-cli` no shell crate for this OS.
#[cfg(not(any(windows, target_os = "linux")))]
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

/// The PC's offsets from UTC from the start of this year to the end of the next, read from
/// `/etc/localtime`, the system's time zone.
#[cfg(target_os = "linux")]
fn local_time() -> LocalTime {
    use eileen_stdx::clock::Clock as _;

    let year = eileen_stdx::clock::system().wall().date().y;
    local_time_under(&eileen_shell_linux::SysRoot::system(), year)
}

/// [`local_time`] for `year`, with `etc/localtime` read under `root`.
#[cfg(target_os = "linux")]
fn local_time_under(root: &eileen_shell_linux::SysRoot, year: u16) -> LocalTime {
    local_time_of(eileen_shell_linux::zone::local_offsets_under(root, year))
}

/// What Linux's zone reader read, as the core takes it and as the Windows form converts
/// Windows' reader: the same offsets, or UTC and a `local_time.unread` warning when it read none.
#[cfg(target_os = "linux")]
fn local_time_of(
    read: Result<eileen_shell_linux::zone::ZoneOffsets, eileen_shell_linux::zone::ZoneError>,
) -> LocalTime {
    use eileen_core::LocalOffset;

    match read {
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

/// UTC: section 3.1 gives `eileen-cli` no zone reader for this OS.
#[cfg(not(any(windows, target_os = "linux")))]
fn local_time() -> LocalTime {
    LocalTime::default()
}

#[cfg(test)]
mod tests;
