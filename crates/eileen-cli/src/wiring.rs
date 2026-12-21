//! What `eileen run` runs (section 3.3.15): the core's configuration and ports, and each crate's
//! `component(cfg)`, with the recording's responder in place of the harness under
//! `--replay-models`. WP0's stubs return components that accept their effects and do nothing.
//!
//! - **Ports.** The intent resolver is slice S1's `SliceResolver` until WP7 builds
//!   `eileen-intent`; the dictation cleaner, the settings validator and the skill engine are
//!   their crates' own.
//! - **Platform.** On Linux, [`platform`] starts `eileen-shell-linux`'s `LinuxPlatform` before
//!   anything else, so the shell component and the servers' path probe share the process's one
//!   D-Bus bridge; on any other OS it holds nothing.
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

use std::path::Path;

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

/// Everything a run with these arguments runs: the [`platform`], the runtime's servers, then
/// the core of [`core()`] with the models of [`models`] over the servers' session registry, all
/// made and none started.
///
/// # Errors
///
/// A part that could not be made, named: Linux's D-Bus bridge, a server's port or pipe, Eileen's
/// own executable, or the OS's random generator.
pub fn wire(args: &RunArgs, root: &Root<'_>) -> Result<Wired, CliError> {
    let platform = platform(root.data_dir)?;
    let made = servers(root, server_parts(root, &platform))?;
    let mut wired = core(&platform, models(args, root, made.sessions));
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

/// What the platform's crate gives the run's other parts: on Linux, `eileen-shell-linux`'s
/// `LinuxPlatform`, whose one D-Bus bridge the shell component and the path probe share.
#[cfg(target_os = "linux")]
pub type Platform = eileen_shell_linux::LinuxPlatform;

/// What the platform's crate gives the run's other parts: nothing off Linux, where each part
/// is made on its own.
#[cfg(not(target_os = "linux"))]
#[derive(Debug)]
pub struct Platform;

/// The platform of this machine for Eileen's data folder `data_dir`: on Linux,
/// `LinuxPlatform::start`, which starts the bridge, connecting each bus on first use, and reads
/// this machine and session.
///
/// # Errors
///
/// [`CliError::Wiring`] when the bridge's thread or runtime did not start.
#[cfg(target_os = "linux")]
pub fn platform(data_dir: &Path) -> Result<Platform, CliError> {
    Platform::start(data_dir)
        .map_err(|error| CliError::Wiring(format!("Linux's D-Bus bridge did not start ({error})")))
}

/// The platform of this machine: nothing to start off Linux.
///
/// # Errors
///
/// None off Linux.
#[cfg(not(target_os = "linux"))]
#[expect(clippy::unnecessary_wraps, reason = "Linux's form of the same call, which can fail")]
pub const fn platform(_data_dir: &Path) -> Result<Platform, CliError> {
    Ok(Platform)
}

/// The core's configuration and ports and the components of [`components`] around `models` on
/// `platform`, which need no part of the machine but the zone reader.
#[must_use]
pub fn core(platform: &Platform, models: Box<dyn Component>) -> Wired {
    let config = CoreConfig { local_time: local_time(), ..CoreConfig::default() };
    Wired { config, ports: ports(), components: components(platform, models) }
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

/// The components of every run, `models` first, the shell on `platform`.
#[must_use]
pub fn components(platform: &Platform, models: Box<dyn Component>) -> Vec<Box<dyn Component>> {
    let mut components = vec![
        models,
        eileen_audio::component(&AudioConfig::default()),
        eileen_learn::component(&LearnConfig),
    ];
    components.extend(platform_components(platform));
    components
}

/// The shell: the tray, hotkeys, Raw Input and toasts.
#[cfg(windows)]
fn platform_components(_platform: &Platform) -> Vec<Box<dyn Component>> {
    vec![eileen_shell_win::component(&eileen_shell_win::ShellConfig)]
}

/// The shell on the platform's bridge: toasts, the tray's mute item and the mute hotkey, each of
/// which only mutes, and the core's mute on the tray. Its module doc says what it leaves out
/// (unmute, approve, deny) and why.
#[cfg(target_os = "linux")]
fn platform_components(platform: &Platform) -> Vec<Box<dyn Component>> {
    let config = eileen_shell_linux::ShellConfig {
        // No HUD runs on Linux yet (`eileen-hud-linux` is planned), so nothing else in the run
        // claims `Hud`: the shell takes the core's snapshots and shows its mute on the tray. A
        // Linux HUD, once wired, claims `Hud` itself, and this goes back to false.
        follow_hud: true,
        // `wp2/s1-live` passes the loaded configuration's `hotkeys.mute`; until settings load,
        // the mute chord is the default configuration's, as the core's `config` is.
        mute_chord: eileen_contracts::config::HotkeysConfig::default().mute,
        ..platform.shell_config()
    };
    vec![eileen_shell_linux::component(&config)]
}

/// None: section 3.1 gives `eileen-cli` no shell crate for this OS.
#[cfg(not(any(windows, target_os = "linux")))]
const fn platform_components(_platform: &Platform) -> Vec<Box<dyn Component>> {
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
