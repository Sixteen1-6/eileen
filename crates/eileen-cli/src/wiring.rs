//! What `eileen run` runs (section 3.3.15): the core's configuration and ports, and each crate's
//! `component(cfg)`, with the recording's responder in place of the harness under
//! `--replay-models`. WP0's stubs return components that accept their effects and do nothing.
//!
//! - **Ports.** The intent resolver is slice S1's `SliceResolver` until WP7 builds
//!   `eileen-intent`; the dictation cleaner, the settings validator and the skill engine are
//!   their crates' own.
//! - **Servers.** The runtime's loopback endpoint and dispatcher, made through
//!   `eileen_runtime::cli::servers` with the parts of [`server_parts`]: the platform's path
//!   probe, the harness's record of what each session is doing, and the machine's owner pipe.
//!   They are made first, since the harness registers its sessions in their registry.
//! - **Test routes.** [`routes::read`], before anything is made: the recording, the capture and
//!   the stubs a run's flags put in place of the sound card, the speech models and the claude
//!   CLI. Their files are made last, by [`Routes::make`].
//! - **Speech.** [`speech::parts`]: the component that runs `eileen-speech`, and its connections
//!   for the audio component, or neither where the OS has no pipes for Eileen.
//! - **Harness.** [`harness::component`]: its configuration from this machine and the core's
//!   `routing` (the brain's slots and the model names), and the registry as its
//!   [`endpoints::Endpoints`]. The core's configuration is made before the harness, so the two
//!   read one `routing`.
//! - **Local time.** On Windows and macOS the offsets from UTC for this year and the next come
//!   from the zone reader of `eileen-shell-win` or `eileen-shell-mac`; when it cannot read them
//!   the core speaks UTC and a `local_time.unread` warning says so. On Linux it speaks UTC until
//!   WP10 wires `eileen-shell-linux`'s reader.

use std::sync::Arc;

use eileen_audio::AudioConfig;
use eileen_contracts::config::RoutingConfig;
use eileen_core::{CoreConfig, CorePorts, LocalTime};
use eileen_harness::Doing;
use eileen_learn::LearnConfig;
use eileen_runtime::Component;
use eileen_runtime::bootstrap::SliceResolver;
use eileen_runtime::cli::{CliError, Root, RunArgs, Wired, servers};

pub mod endpoints;
pub mod harness;
pub mod routes;
mod servers;
pub mod speech;

use endpoints::Registry;
use routes::stub::Stub;
use routes::{Routes, Sound};
pub use servers::parts as server_parts;
use speech::Speech;

/// Everything a run with these arguments runs: its test routes, the runtime's servers and the
/// speech process's pipe, then the core of [`core()`] with the models of [`models`] over the
/// servers' session registry and the core's `routing`, all made and none started.
///
/// # Errors
///
/// A part that could not be made, named: a test route, a server's port or pipe, the speech
/// pipe, Eileen's own executable, or the OS's random generator.
pub fn wire(args: &RunArgs, root: &Root<'_>) -> Result<Wired, CliError> {
    let mut routes = routes::read(args, root.data_dir, std::env::current_exe)?;
    let (parts, doing) = server_parts(root);
    let probe = Arc::clone(&parts.probe);
    let made = servers(root, parts)?;
    let speech = speech::parts(root, routes.transcripts.as_ref().map(|said| &*said.copy))?;
    // Last of all that can fail here: a run refused for a port or a pipe makes no file, and
    // changes none that the Eileen holding the owner's pipe reads.
    routes.make()?;
    let Routes { sound, stub, .. } = routes;
    let config = core_config();
    let registry = Registry { sessions: made.sessions, probe };
    let models = models(args, root, registry, &config.config.routing, &doing, stub);
    let mut wired = core(config, models, speech, sound);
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
        None => harness::component(root, registry, routing, doing, stub),
    }
}

/// The core's configuration: the defaults until settings load, in the PC's time zone, which
/// needs no part of the machine but the zone reader.
#[must_use]
pub fn core_config() -> CoreConfig {
    CoreConfig { local_time: local_time(), ..CoreConfig::default() }
}

/// The core with `config`, its ports and the components of [`components`] around `models`,
/// `speech` and `sound`.
#[must_use]
pub fn core(config: CoreConfig, models: Box<dyn Component>, speech: Speech, sound: Sound) -> Wired {
    Wired { config, ports: ports(), components: components(models, speech, sound) }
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
/// connections and the two ends of `sound`.
#[must_use]
pub fn components(
    models: Box<dyn Component>,
    speech: Speech,
    sound: Sound,
) -> Vec<Box<dyn Component>> {
    let Sound { capture, playback } = sound;
    let audio = AudioConfig { speech: speech.transport, capture, playback };
    let mut components =
        vec![models, eileen_audio::component(&audio), eileen_learn::component(&LearnConfig)];
    components.extend(speech.sidecars);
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

/// UTC: WP10 wires `eileen-shell-linux`'s zone reader here.
#[cfg(not(any(windows, all(target_os = "macos", target_arch = "aarch64"))))]
fn local_time() -> LocalTime {
    LocalTime::default()
}
