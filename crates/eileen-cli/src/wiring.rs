//! The components `eileen run` starts (section 3.3.15): each crate's `component(cfg)`, with the
//! recording's responder in place of the harness under `--replay-models`, and the shell of the
//! OS it runs on. WP0's stubs return components that accept their effects and do nothing; on
//! Linux the shell is `eileen-shell-linux`'s, which shows the core's toasts.

use eileen_audio::AudioConfig;
use eileen_learn::LearnConfig;
use eileen_runtime::Component;
use eileen_runtime::cli::RunArgs;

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

/// The shell: toasts only, through the session bus's notification server, on a D-Bus bridge the
/// component starts for itself, since nothing else in the core process holds one yet. Its
/// module doc says what it leaves out (the tray, the hotkeys and mute) and why.
#[cfg(target_os = "linux")]
fn platform_components() -> Vec<Box<dyn Component>> {
    vec![eileen_shell_linux::component(&eileen_shell_linux::ShellConfig::default())]
}

/// None: no shell crate exists for this OS.
#[cfg(not(any(windows, target_os = "linux")))]
const fn platform_components() -> Vec<Box<dyn Component>> {
    Vec::new()
}
