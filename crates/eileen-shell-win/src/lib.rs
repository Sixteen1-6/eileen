//! Eileen's shell on Windows (BUILD.md sections 2.1, 2.5, 2.12 and 3.4): `eileen-platform`'s
//! `ShellHost` (the tray with its data-driven menu, global hotkeys, Raw Input for the dictation
//! key and physical activity, toasts, the Run entry, power requests, the session lock),
//! `SystemMemory`, `MachineIdentity`, `SecretStore` and `PathProbe`, and the shell `component`.
//! Built: `PathProbe`, `zone` (the PC's offsets from UTC, D86), and the tray and the mute hotkey,
//! which `component` runs. Every other call answers `PlatformError::Unavailable`.
//!
//! # Owns
//!
//! - `WinShell`, `WinSystemMemory`, `WinMachineIdentity`, `WinSecretStore` and `WinPathProbe`, the
//!   Windows implementations of those traits; from WP0 phase B, `MachineProbe` too. Of section
//!   2.12's path facts (D86), shortcut targets and file handlers answer
//!   `PlatformError::Unavailable` until the shell's COM thread exists.
//! - The shell `component`: toasts, and the tray and the mute hotkey on the core's shell thread.
//! - The Start menu shortcut with the `AppUserModelID`, and the `HKCU` Run entry.
//!
//! # Does not own
//!
//! - The traits and the component's rules (`eileen-platform`), what a hotkey or a tray click means
//!   (`eileen-core`), or the sampler that turns memory figures into inputs (`eileen-runtime`).
//!
//! # Invariants
//!
//! - Windows only: the crate is `cfg(windows)`, an empty library with no dependencies elsewhere.
//! - Unsafe code only in a private `ffi` module, one operation per block (check 10).
//! - The Raw Input module stores no key code but the dictation key, and of a registered chord passes
//!   on only a modifier's edges and whether a device made each; no pointer position (check 25).
//! - The tray's mute item unmutes only when Raw Input saw a device click, the mute hotkey only when
//!   Windows says a keyboard pressed it and Raw Input saw a device hold its modifiers (`tray::tests`).
//! - Its native libraries appear only under its Windows target table (section 4.1, check 15).
//! - `WinPathProbe` opens only paths on section 2.12's allow-list, and walks a path one
//!   component at a time without following links, checking each link's target before it goes
//!   on, so a link to a UNC path or a pipe is refused unopened (unit test
//!   `paths::tests::a_junction_to_a_share_or_a_pipe_is_refused_unopened`). Naming a share
//!   never contacts its host (`paths::tests::a_host_is_this_machine_only_by_loopback_or_its_own_names`).
//! - The zone reader's offsets are the ones Windows itself converts with, for every zone
//!   (`zone::tests::every_zone_of_this_pc_reads_as_windows_converts`).
//! - What is not built answers `Unavailable`; a component that ended leaves no icon or hotkey.
//!
//! # Boundaries
//!
//! - Called by `eileen-cli` (under its Windows target table), the composition root.
//! - May depend on `eileen-platform`, `eileen-contracts`, `eileen-stdx` and `eileen-trace`, and
//!   on `windows`, `thiserror`, `tracing`, `keyring-core`, `windows-native-keyring-store`,
//!   `tray-icon` and `tauri-winrt-notification`.
//! - Must not depend on `eileen-cli` or `eileen-runtime`, another `-win` crate, `eileen-rt` or
//!   rmcp, nor know vendor CLI flags (section 3.1); nor on a native library that section 4.1
//!   keeps for other crates, such as `cpal` or `ort` (check 15).
//! - Wire types: none of its own.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-shell-win`.
//! - Layers: the tray tests of `tests/it` in the `desktop` group under `desktop.lock`,
//!   `owner_pc::` tests of the machine id, and the path probe's tests over files, folders and
//!   junctions it makes in a scratch folder (junctions need no privilege; symbolic links do,
//!   so their reparse data is tested as bytes).
//! - A bug here starts as a hotkey another app took, or an unmute from a synthetic click.
//!
//! # Traps
//!
//! - The raw `MachineGuid` never reaches a file: only its hash with the install id does.
//! - A process has one Raw Input target per kind of device: a second watch in the core would
//!   take the shell thread's, and every click or press would count as injected.
//! - The input sink runs on the shell thread; one that blocks stalls the tray and the hotkey.
//! - A tap on a precision touchpad names no device, as injected input does, so it can only mute.
//! - A link changed between the path probe's walk and its last open can still lead that open
//!   off the allow-list (BUILD.md section 7), and so can a drive letter redefined between its
//!   check and its open; `link_names` and `short_path` take only a path the walk finds
//!   unchanged, so the same races are their only way off it.
//! - The path probe checks its deadline between Win32 calls; one that blocks (a stuck filter
//!   driver, the share query) runs past it on the blocking pool, which stops waiting for it.
//!
//! # Logs and tracing
//!
//! - `shell.mutes`: which of the hotkey and the tray work; `shell.unserved`: what the run lacks.
//!
//! # Do not change without a decision record
//!
//! - The physical-click check for unmute and which chords count only from a device.

#![cfg(windows)]

mod click;
mod component;
mod doubt;
#[expect(unsafe_code, reason = "the crate's Win32 calls (BUILD.md section 4b.2)")]
mod ffi;
mod hotkey;
mod paths;
mod tray;
pub mod zone;

pub use click::MUTE_ITEM;
use eileen_contracts::core_io::Toast;
use eileen_contracts::jobs::MemoryPressure;
use eileen_contracts::ports::Component;
use eileen_platform::{
    MachineIdentity, PlatformError, PowerRequest, SecretStore, SecretString, ShellHost,
    ShellInputEvent, Subscription, SystemMemory, TrayState, VirtualKey,
};
pub use hotkey::MUTE_HOTKEY;
pub use paths::WinPathProbe;

/// What every stub call answers.
const NOT_BUILT: PlatformError = PlatformError::Unavailable { what: "the Windows shell" };

/// The tray, hotkeys, Raw Input, toasts, the Run entry and the session. [`WinShell::start`]
/// runs the tray and the mute hotkey; the default value, and every other call, is still the
/// stub.
#[derive(Debug, Default)]
pub struct WinShell {
    /// The shell thread, once started; dropping it stops the thread.
    thread: Option<tray::ShellThread>,
}

impl ShellHost for WinShell {
    /// Registers `chord` in the place of the one `id` had; only [`MUTE_HOTKEY`] is built. A
    /// refusal, such as a chord another app has, leaves the one before it working.
    fn register_hotkey(&self, chord: &str, id: u32) -> Result<(), PlatformError> {
        self.thread.as_ref().ok_or(NOT_BUILT)?.register_hotkey(chord, id)
    }

    fn set_tray(&self, state: TrayState) -> Result<(), PlatformError> {
        self.thread.as_ref().ok_or(NOT_BUILT)?.set_tray(state)
    }

    fn toast(&self, _toast: &Toast) -> Result<(), PlatformError> {
        Err(NOT_BUILT)
    }

    fn watch_input(
        &self,
        _dictation_key: VirtualKey,
        _sink: Box<dyn Fn(ShellInputEvent) + Send + Sync>,
    ) -> Result<Subscription, PlatformError> {
        Err(NOT_BUILT)
    }

    fn set_run_at_sign_in(&self, _on: bool) -> Result<(), PlatformError> {
        Err(NOT_BUILT)
    }

    fn keep_awake(&self) -> Result<PowerRequest, PlatformError> {
        Err(NOT_BUILT)
    }

    fn lock_workstation(&self) -> Result<(), PlatformError> {
        Err(NOT_BUILT)
    }

    fn session_locked(&self) -> Result<bool, PlatformError> {
        Err(NOT_BUILT)
    }
}

/// Memory figures from `GlobalMemoryStatusEx`, the commit figures and the PDH paging counter.
/// A stub.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WinSystemMemory;

impl SystemMemory for WinSystemMemory {
    fn sample(&self) -> Result<MemoryPressure, PlatformError> {
        Err(NOT_BUILT)
    }
}

/// The OS's machine id, `HKLM\SOFTWARE\Microsoft\Cryptography\MachineGuid`. A stub.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WinMachineIdentity;

impl MachineIdentity for WinMachineIdentity {
    fn os_machine_id(&self) -> Result<Option<String>, PlatformError> {
        Err(NOT_BUILT)
    }
}

/// Secrets in Windows Credential Manager through `keyring-core`. A stub.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WinSecretStore;

impl SecretStore for WinSecretStore {
    fn get(&self, _name: &str) -> Result<Option<SecretString>, PlatformError> {
        Err(NOT_BUILT)
    }

    fn set(&self, _name: &str, _value: &SecretString) -> Result<(), PlatformError> {
        Err(NOT_BUILT)
    }

    fn delete(&self, _name: &str) -> Result<(), PlatformError> {
        Err(NOT_BUILT)
    }
}

/// What the shell component reads at start: nothing until settings load, when the mute chord
/// comes from them. Until then it is the settings' default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShellConfig;

/// The shell component: the tray and the mute hotkey, for as long as the run lasts. A shell that
/// does not start, or that ends during the run, is logged and started again, and the run goes on
/// without it.
#[must_use]
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "section 3.3.15's signature; ShellConfig has no fields until settings load"
)]
pub fn component(_cfg: &ShellConfig) -> Box<dyn Component> {
    component::component()
}

#[cfg(test)]
mod tests {
    use eileen_contracts::core_io::EffectFamily;
    use eileen_platform::{MachineIdentity, PlatformError, ShellHost, TrayState};

    use super::{ShellConfig, WinMachineIdentity, WinShell, component};

    #[test]
    fn what_is_not_built_answers_unavailable_and_the_component_takes_toasts() {
        let unavailable = PlatformError::Unavailable { what: "the Windows shell" };
        let shell = WinShell::default();
        assert_eq!(shell.session_locked(), Err(unavailable.clone()), "the session");
        assert_eq!(shell.set_tray(TrayState::default()), Err(unavailable.clone()), "not started");
        assert_eq!(WinMachineIdentity.os_machine_id(), Err(unavailable), "the machine id");
        let shell = component(&ShellConfig);
        let claims = [EffectFamily::Notify, EffectFamily::Hud];
        assert_eq!(shell.accepts(), claims, "toasts, and the snapshots that carry the mute");
    }
}
