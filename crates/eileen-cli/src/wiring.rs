//! What `eileen run` runs (section 3.3.15): the core's configuration and ports, and each crate's
//! `component(cfg)`, with the recording's responder in place of the harness under
//! `--replay-models`. WP0's stubs return components that accept their effects and do nothing.
//!
//! - **Ports.** The intent resolver is slice S1's `SliceResolver` until WP7 builds
//!   `eileen-intent`; the dictation cleaner, the settings validator and the skill engine are
//!   their crates' own.
//! - **Platform.** On Linux, [`platform`] starts `eileen-shell-linux`'s `LinuxPlatform` before
//!   anything is made, so the shell component, the servers' path probe and the real devices'
//!   audio threads share the process's one D-Bus bridge; on any other OS it holds nothing.
//! - **Servers.** The runtime's loopback endpoint and dispatcher, made through
//!   `eileen_runtime::cli::servers` with the parts of [`server_parts`]: the platform's path
//!   probe, the harness's record of what each session is doing, the tools the core answers, and
//!   the machine's owner pipe.
//!   They are made first, since the harness registers its sessions in their registry.
//! - **Test routes.** [`routes::read`], before anything is made: the recording, the capture and
//!   the stubs a run's flags put in place of the sound card, the speech models and the claude
//!   CLI. Their files are made last, by [`Routes::make`].
//! - **Sound.** [`sound::of`], after the routes' files: the default speakers of a run given no
//!   `--audio-sink`, and the default microphone of a run with no flag for tests, where the OS
//!   has them. A run refused before then has neither.
//! - **Speech.** [`speech::parts`]: the component that runs `eileen-speech`, and its connections
//!   for the audio component, or neither where the OS has no pipes for Eileen.
//! - **Person.** [`person`]: the system's own check of the person, for whatever needs a yes that no
//!   message, page or agent can bring.
//! - **Harness.** [`harness::component`]: its configuration from this machine and the core's
//!   `routing` (the brain's slots and the model names), the user's jobs folder of
//!   [`jobs::folder`], and the registry as its [`endpoints::Endpoints`]. The core's configuration
//!   is made before the harness, so the two read one `routing`.
//! - **Local time.** On Windows, macOS and Linux the offsets from UTC for this year and the next
//!   come from the zone reader of `eileen-shell-win`, `eileen-shell-mac` or `eileen-shell-linux`
//!   (`/etc/localtime`); when it cannot read them the core speaks UTC and a `local_time.unread`
//!   warning says so. On any other OS the core speaks UTC.

use std::path::Path;
use std::sync::Arc;

use eileen_audio::AudioConfig;
use eileen_contracts::config::RoutingConfig;
use eileen_core::{CoreConfig, CorePorts, LocalTime, MuteKey};
use eileen_harness::Doing;
use eileen_learn::LearnConfig;
use eileen_runtime::Component;
use eileen_runtime::bootstrap::SliceResolver;
use eileen_runtime::cli::{CliError, Root, RunArgs, Wired, servers};

pub mod endpoints;
pub mod harness;
pub mod jobs;
pub mod person;
pub mod routes;
mod servers;
pub mod sound;
pub mod speech;

use endpoints::Registry;
use routes::Routes;
use routes::stub::Stub;
pub use servers::parts as server_parts;
use sound::Sound;
use speech::Speech;

/// Everything a run with these arguments runs: its test routes, the [`platform`], the runtime's
/// servers and the speech process's pipe, then the core of [`core()`] with the models of [`models`] over the
/// servers' session registry and the core's `routing`, all made and none started.
///
/// # Errors
///
/// A part that could not be made, named: a test route, Linux's D-Bus bridge, a server's port or
/// pipe, the speech pipe, Eileen's own executable, or the OS's random generator.
pub fn wire(args: &RunArgs, root: &Root<'_>) -> Result<Wired, CliError> {
    let mut routes = routes::read(args, root.data_dir, std::env::current_exe)?;
    let platform = platform(root.data_dir)?;
    let (parts, doing) = server_parts(root, &platform)?;
    let probe = Arc::clone(&parts.probe);
    let made = servers(root, parts)?;
    let speech = speech::parts(root, routes.transcripts.as_ref().map(|said| &*said.copy))?;
    // Last of all that can fail here: a run refused for a port or a pipe makes no file, and
    // changes none that the Eileen holding the owner's pipe reads.
    routes.make()?;
    let Routes { sound, stub, .. } = routes;
    let speaks = speech.transport.is_some();
    let devices = || sound::devices(&platform);
    let sound = sound::of(args, sound, speaks, sound::foreground(), root.clock, devices);
    let config = core_config();
    let registry = Registry { sessions: made.sessions, probe };
    let models = models(args, root, registry, &config.config.routing, &doing, stub);
    let mut wired = core(&platform, config, models, speech, sound);
    wired.components.extend(made.components);
    Ok(wired)
}

/// What answers the core's brain and worker effects: the recording's responder under
/// `--replay-models`, otherwise the harness over `registry` with the core's `routing`, which
/// records in `doing` what each session is on and starts `stub` in place of `claude` when there
/// is one.
#[must_use]
pub fn models(
    args: &RunArgs,
    root: &Root<'_>,
    registry: Registry,
    routing: &RoutingConfig,
    doing: &Doing,
    stub: Option<Stub>,
) -> Box<dyn Component> {
    match &args.replay_models {
        Some(dir) => eileen_replay::responder(dir),
        None => harness::component(
            root,
            registry,
            routing,
            doing,
            stub,
            jobs::folder(args, |name| std::env::var_os(name)),
        ),
    }
}

/// What the platform's crate gives the run's other parts: on Linux, `eileen-shell-linux`'s
/// `LinuxPlatform`, whose one D-Bus bridge the shell component, the path probe and the real
/// devices' audio threads share.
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

/// The core's configuration: the defaults until settings load, in the PC's time zone, which
/// needs no part of the machine but the zone reader, with the mute key that the shell has here.
#[must_use]
pub fn core_config() -> CoreConfig {
    CoreConfig { local_time: local_time(), mute_key: SHELLS_KEY, ..CoreConfig::default() }
}

/// The core with `config`, its ports and the components of [`components`] around `models`,
/// `speech` and `sound`, the shell on `platform`.
#[must_use]
pub fn core(
    platform: &Platform,
    config: CoreConfig,
    models: Box<dyn Component>,
    speech: Speech,
    sound: Sound,
) -> Wired {
    Wired { config, ports: ports(), components: components(platform, models, speech, sound) }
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

/// The components of every run, `models` first, with the audio component over `speech`'s
/// connections and the two ends of `sound`, the one that tells what other programs do with sound
/// where `sound` can say, and the shell on `platform`.
#[must_use]
pub fn components(
    platform: &Platform,
    models: Box<dyn Component>,
    speech: Speech,
    sound: Sound,
) -> Vec<Box<dyn Component>> {
    let Sound { capture, playback, loopback, elsewhere } = sound;
    let audio = AudioConfig { speech: speech.transport, capture, loopback, playback };
    let mut components =
        vec![models, eileen_audio::component(&audio), eileen_learn::component(&LearnConfig)];
    components.extend(elsewhere.map(eileen_audio::elsewhere::component));
    components.extend(speech.sidecars);
    components.extend(platform_components(platform));
    components
}

/// The mute hotkey of the shell that [`platform_components`] has, where there is one.
const SHELLS_KEY: Option<MuteKey> =
    if cfg!(any(windows, target_os = "linux")) { Some(MuteKey::Hotkey) } else { None };

/// The shell: the tray, hotkeys, Raw Input and toasts.
#[cfg(windows)]
fn platform_components(_platform: &Platform) -> Vec<Box<dyn Component>> {
    vec![eileen_shell_win::component(&eileen_shell_win::ShellConfig)]
}

/// The shell on the platform's bridge: toasts, the tray's mute item, which only mutes, the mute
/// hotkey, which unmutes too, and the core's mute on the tray. Its module doc says what it leaves
/// out (approve, deny, an unmute from the tray) and why.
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

/// None: no shell component runs on any other OS yet.
#[cfg(not(any(windows, target_os = "linux")))]
const fn platform_components(_platform: &Platform) -> Vec<Box<dyn Component>> {
    Vec::new()
}

/// The local offsets from UTC from the start of this year to the end of the next, as the OS's
/// zone reader gives them.
#[cfg(any(windows, all(target_os = "macos", target_arch = "aarch64")))]
fn local_time() -> LocalTime {
    use eileen_core::LocalOffset;
    #[cfg(target_os = "macos")]
    use eileen_shell_mac::zone;
    #[cfg(windows)]
    use eileen_shell_win::zone;
    use eileen_stdx::clock::Clock as _;

    let year = eileen_stdx::clock::system().wall().date().y;
    match zone::local_offsets(year) {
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

/// What Linux's zone reader read, as the core takes it and as the Windows and macOS form
/// converts their readers': the same offsets, or UTC and a `local_time.unread` warning when it
/// read none.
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

/// UTC: no zone reader is wired for this OS.
#[cfg(not(any(windows, target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
fn local_time() -> LocalTime {
    LocalTime::default()
}

#[cfg(test)]
mod tests;
