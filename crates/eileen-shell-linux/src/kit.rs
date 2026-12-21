//! [`LinuxPlatform`]: what Linux's composition root takes from this crate, on the process's one
//! D-Bus [`Bridge`] (BUILD.md sections 3.4 and 6.4; docs/LINUX.md section 7). Its caller is the
//! Linux arm of `eileen_cli::wiring::wire`, which the amendment #457 is to refresh onto the
//! owner's `wire` (#634, merged as 14af8c6e). Since #641 (e67c5582) that `wire` makes the
//! runtime's loopback endpoint and dispatcher, whose path probe is none off Windows until WP10
//! wires one (`wiring::servers`), and composes no memory sampler or machine profile. So the Linux
//! arm is to take [`LinuxPlatform::shell_config`] and [`LinuxPlatform::path_probe`]; the machine
//! probe and the memory reading wait for `wp2/s1-live`'s sampler and machine component, which
//! take them as the `Arc<dyn ..>` these methods answer.
//!
//! - **One bridge.** [`LinuxPlatform::start`] starts the bridge, and every piece it gives makes
//!   its D-Bus calls on a clone of it: the shell component's [`ShellConfig`], whose default has
//!   the component start a bridge of its own, and the machine probe's battery saver and `watch`.
//!   So the process has one thread named `eileen-dbus`, with at most two blocking threads beside
//!   it (`eileen-dbus-blk`, zbus's), and one connection to each bus, however many pieces the
//!   root takes. The platform starts no other thread: each probe starts its own when called, as
//!   its module says.
//! - **One probe of each.** The machine probe and the path probe are made once and shared, since
//!   each bounds the threads its held reads keep (one facts pass and one power read; eight
//!   walks), a bound that holds for the process only while it has one probe. Each memory reading
//!   is opened anew, with a paging counter of its own, since each sample moves it: the runtime's
//!   sampler and the machine profile each read their own (`eileen-runtime`'s
//!   `MachineProfile::memory`).
//! - **This machine.** `start` reads under `/` ([`SysRoot::system`]) and takes the handlers'
//!   folders from the process's environment ([`XdgFolders::from_env`]), as
//!   [`LinuxPathProbe::system`] does; [`LinuxPlatform::on_bridge`] takes a bridge, a root and
//!   folders, for tests and for a root that holds a bridge already.
//!
//! Traps:
//!
//! - The bridge's thread ends with its last handle, wherever that drops: the platform's, a shell
//!   config's, the machine probe's, or a `watch`'s subscription. That drop waits for the thread,
//!   up to a second for zbus's blocking threads, so whoever holds the last handle pays the wait:
//!   the shell component's thread when the root keeps no other (`component`'s Traps).
//! - A piece the root makes without the platform does not share its bridge:
//!   `ShellConfig::default()` has the shell component start a second `eileen-dbus` thread, with
//!   connections of its own, and [`LinuxMachineProbe::system`] has no `watch`.

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

use eileen_dbus_linux::Bridge;
use eileen_platform::{MachineProbe, PathProbe, PlatformError, SystemMemory};

use crate::{
    LinuxMachineProbe, LinuxPathProbe, LinuxSystemMemory, ReadError, ShellConfig, SysRoot,
    XdgFolders,
};

/// The pieces Linux's composition root takes from this crate, each that makes D-Bus calls on the
/// platform's one [`Bridge`]; the module's doc says what each gives.
#[derive(Debug)]
pub struct LinuxPlatform {
    bridge: Bridge,
    /// The root the memory readings read under, as the probes do.
    root: SysRoot,
    machine: Arc<LinuxMachineProbe>,
    paths: Arc<LinuxPathProbe>,
}

impl LinuxPlatform {
    /// The platform of this machine and this session: a bridge to the user's session bus and the
    /// system bus ([`Bridge::start`], which connects each on first use), the facts read under
    /// `/` with the volume of `data_dir`, Eileen's data folder, and the handlers' folders from
    /// the process's environment. An error is the bridge's: its thread or runtime did not start.
    pub fn start(data_dir: impl Into<PathBuf>) -> Result<Self, PlatformError> {
        let bridge = Bridge::start()?;
        Ok(Self::on_bridge(bridge, SysRoot::system(), XdgFolders::from_env(), data_dir))
    }

    /// The platform on `bridge`, reading under `root`, measuring the volume of `data_dir` and
    /// finding handlers under `folders`: for tests, on a private bus and a fixture tree, and for
    /// a root that holds a bridge already. It starts nothing.
    #[must_use]
    pub fn on_bridge(
        bridge: Bridge,
        root: SysRoot,
        folders: XdgFolders,
        data_dir: impl Into<PathBuf>,
    ) -> Self {
        let machine = LinuxMachineProbe::new(root.clone(), data_dir).with_bridge(bridge.clone());
        let paths = LinuxPathProbe::new(root.clone()).with_folders(folders);
        Self { bridge, root, machine: Arc::new(machine), paths: Arc::new(paths) }
    }

    /// A handle to the platform's bridge, for a piece of the root that makes D-Bus calls itself.
    #[must_use]
    pub fn bridge(&self) -> Bridge {
        self.bridge.clone()
    }

    /// The shell component's config on the platform's bridge, every other field
    /// [`ShellConfig::default`]'s. Its `mute_chord` is therefore `ctrl+alt+m`, not the user's,
    /// and its `follow_hud` is off: a root that reads the configuration sets the configuration's
    /// `hotkeys.mute` with struct update, `ShellConfig { mute_chord, ..platform.shell_config() }`,
    /// and one that starts nothing else that claims `Hud` sets `follow_hud: true` the same way.
    #[must_use]
    pub fn shell_config(&self) -> ShellConfig {
        ShellConfig { bridge: Some(self.bridge()), ..ShellConfig::default() }
    }

    /// The machine probe, the same one at each call: [`LinuxMachineProbe`] under the platform's
    /// root, on its bridge.
    #[must_use]
    pub fn machine_probe(&self) -> Arc<dyn MachineProbe> {
        Arc::<LinuxMachineProbe>::clone(&self.machine)
    }

    /// The path probe, the same one at each call: [`LinuxPathProbe`] under the platform's root
    /// and folders.
    #[must_use]
    pub fn path_probe(&self) -> Arc<dyn PathProbe> {
        Arc::<LinuxPathProbe>::clone(&self.paths)
    }

    /// A memory reading of its own, opened now under the platform's root on the process's clock,
    /// with this process as the root of Eileen's tree ([`LinuxSystemMemory::open`]): `ReadError`
    /// when `/proc/vmstat` cannot be read.
    pub fn system_memory(&self) -> Result<Arc<dyn SystemMemory>, ReadError> {
        let clock = Arc::new(*eileen_stdx::clock::system());
        let memory = LinuxSystemMemory::open(self.root.clone(), std::process::id(), clock)?;
        Ok(Arc::new(memory))
    }
}
