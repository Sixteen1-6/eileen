//! `LinuxPlatform` on a private bus and a fixture of each test's own: that every piece it gives
//! makes its D-Bus calls on its one bridge and reads under its root and folders, and that the
//! probes are made once. nextest runs each test in a process of its own, so a thread count sees
//! the test's threads alone.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::ThreadId;
use std::time::Duration;

use eileen_dbus_linux::testing::PrivateBus;
use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE};
use eileen_platform::{Deadline, FileHandler, PlatformError, ShellHost};

use super::LinuxPlatform;
use crate::{
    LinuxPathProbe, LinuxShell, LinuxShellSettings, NotifierSettings, PORTAL_RETRY_AFTER,
    SIGN_IN_ARGUMENTS, ShellConfig, ShortcutNames, SysRoot, TraySettings, XdgFolders,
};

/// A deadline no call here comes near.
const SOON: Deadline = Deadline::after(Duration::from_secs(10));
/// The bridge's thread's name.
const BRIDGE_THREAD: &str = "eileen-dbus";
/// The fixture's memory, kB: 2 GiB in all, 1 GiB available and 512 MiB of free swap, far from
/// any machine the tests run on.
const MEMINFO: &str = "MemTotal:        2097152 kB\nMemAvailable:    1048576 kB\n\
                       SwapFree:         524288 kB\nCommitLimit:     1572864 kB\n\
                       Committed_AS:     786432 kB\n";
/// The fixture's file type, and the application its folders register for it.
const KIND: &str = "application/x-eileen-kit";
const APP: &str = "eileen-kit.desktop";

/// A folder of the test's own, removed when it drops: the platform's root, with `/proc`'s files
/// the probes read and a copy of this process's mount table; its data folder; and its handlers'
/// folders, which register [`KIND`] for `.eileenkit`.
struct Fixture(PathBuf);

impl Fixture {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("eileen-kit-{test}-{}", std::process::id()));
        let _ignored = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let fixture = Self(fs::canonicalize(dir).unwrap());
        fixture.write("root/proc/meminfo", MEMINFO);
        fixture.write("root/proc/vmstat", "pgmajfault 4096\n");
        fixture.write("root/proc/sys/vm/overcommit_memory", "0\n");
        fixture.write("root/proc/cpuinfo", "processor\t: 0\nmodel name\t: Eileen fixture\n\n");
        let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap();
        fixture.write("root/proc/self/mountinfo", &mounts);
        fs::create_dir_all(fixture.at("data")).unwrap();
        fixture.write("bin/eileen-kit", "#!/bin/sh\n");
        let executable = fs::Permissions::from_mode(0o755);
        fs::set_permissions(fixture.at("bin/eileen-kit"), executable).unwrap();
        fixture.write("xdg/data/mime/globs2", &format!("50:{KIND}:*.eileenkit\n"));
        let cache = format!("[MIME Cache]\n{KIND}={APP};\n");
        fixture.write("xdg/data/applications/mimeinfo.cache", &cache);
        let default = format!("[Default Applications]\n{KIND}={APP}\n");
        fixture.write("xdg/config/mimeapps.list", &default);
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Kit\nExec={} %f\nMimeType={KIND};\n",
            fixture.text("bin/eileen-kit")
        );
        fixture.write(&format!("xdg/data/applications/{APP}"), &entry);
        fixture
    }

    /// `rel` under the fixture.
    fn at(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    /// `rel` under the fixture, as text.
    fn text(&self, rel: &str) -> String {
        self.at(rel).to_str().unwrap().to_owned()
    }

    fn write(&self, rel: &str, contents: &str) {
        let path = self.at(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    /// The handlers' folders: the fixture's own, with `bin/` for `PATH`.
    fn folders(&self) -> XdgFolders {
        XdgFolders {
            config_home: Some(self.text("xdg/config")),
            data_home: Some(self.text("xdg/data")),
            path: vec![self.text("bin")],
            ..XdgFolders::NONE
        }
    }

    /// The platform on a bridge to `bus`, under the fixture's root and folders.
    fn platform(&self, bus: &PrivateBus) -> LinuxPlatform {
        let bridge = Bridge::on_private_bus(bus).unwrap();
        LinuxPlatform::on_bridge(
            bridge,
            SysRoot::at(self.at("root")),
            self.folders(),
            self.at("data"),
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ignored = fs::remove_dir_all(&self.0);
    }
}

/// How many of the process's threads are named `name`.
fn threads_named(name: &str) -> usize {
    let named = |task: &Path| {
        fs::read_to_string(task.join("comm")).is_ok_and(|comm| comm.trim_end() == name)
    };
    fs::read_dir("/proc/self/task")
        .unwrap()
        .filter(|task| named(&task.as_ref().unwrap().path()))
        .count()
}

/// The thread `bridge` runs its jobs on, which only a handle to the same bridge shares.
fn thread_of(bridge: &Bridge) -> ThreadId {
    let job = |_buses| async { Ok::<_, PlatformError>(std::thread::current().id()) };
    bridge.call("the bridge's thread", SOON, job).unwrap()
}

/// A shell's settings, as a root gives them, but for the autostart folder.
fn settings() -> LinuxShellSettings {
    LinuxShellSettings {
        notifier: NotifierSettings::default(),
        autostart_dir: None,
        autostart_id: "eileen".to_owned(),
        program: PathBuf::from("/usr/bin/eileen"),
        arguments: SIGN_IN_ARGUMENTS.iter().copied().map(str::to_owned).collect(),
        deadline: DEFAULT_DEADLINE,
        shortcut_names: ShortcutNames::default(),
        portal_retry_after: PORTAL_RETRY_AFTER.to_vec(),
        tray: TraySettings::default(),
    }
}

#[test]
fn the_root_pieces_share_one_bridge() {
    let bus = PrivateBus::start();
    let fixture = Fixture::new("one-bridge");
    let platform = fixture.platform(&bus);
    let config = platform.shell_config();
    let probe = platform.machine_probe();
    // The probe asks the bus's power-profiles daemon, which the private bus lacks, then reads the
    // fixture's files.
    let facts = probe.facts(SOON).map(|facts| facts.memory_total_mb);
    assert_eq!(facts, Ok(2048), "the facts, read under the platform's root");
    // The facts fall back to the files without a bridge too; `watch` answers only on one.
    let watch = probe.watch(Box::new(|_change| {})).map(drop);
    assert_eq!(watch, Ok(()), "the probe watches on the platform bridge");
    let shell = LinuxShell::new(config.bridge.unwrap(), settings());
    let unavailable = Err(PlatformError::Unavailable { what: "logind session" });
    assert_eq!(shell.session_locked(), unavailable, "the shell's call, on the private bus");
    // Counted once a job has run on every bridge the pieces use: a thread takes its name once it
    // runs, which can be after the bridge's start has returned.
    assert_eq!(threads_named(BRIDGE_THREAD), 1, "the platform's bridge, and no other");
}

#[test]
fn the_shell_config_carries_the_platform_bridge_and_the_defaults() {
    let bus = PrivateBus::start();
    let fixture = Fixture::new("shell-config");
    let platform = fixture.platform(&bus);
    let config = platform.shell_config();
    let bridge = config.bridge.as_ref().expect("a bridge, where the default has none");
    assert_eq!(thread_of(bridge), thread_of(&platform.bridge()), "the platform's bridge");
    let defaults = ShellConfig::default();
    assert!(defaults.bridge.is_none(), "the default has the component start a bridge");
    assert_eq!(config.notifier, defaults.notifier, "how toasts name Eileen");
    assert_eq!(config.deadline, defaults.deadline, "each call's deadline");
    assert_eq!(config.mute_chord, defaults.mute_chord, "the mute hotkey's chord");
    assert_eq!(config.shortcut_names, defaults.shortcut_names, "the shortcuts' names");
    assert_eq!(config.tray, defaults.tray, "the tray's icons");
    assert_eq!(config.follow_hud, defaults.follow_hud, "no claim of `Hud` unless the root sets it");
}

#[test]
fn start_reads_this_machine_and_this_session_on_one_bridge() {
    let fixture = Fixture::new("start");
    let platform = LinuxPlatform::start(fixture.at("data")).unwrap();
    assert_eq!(platform.root, SysRoot::system(), "the memory readings' root");
    // The path probe's debug form shows its root and folders, and no walk has run in either.
    let system = format!("{:?}", LinuxPathProbe::system());
    assert_eq!(format!("{:?}", platform.paths), system, "the path probe of this session");
    // No thread count here: a second bridge, such as one the machine probe started, may not
    // have named its thread yet, and only a call to the real buses would make it run. The test
    // on the private bus counts them.
    let config = platform.shell_config();
    assert_eq!(
        thread_of(config.bridge.as_ref().unwrap()),
        thread_of(&platform.bridge()),
        "the shell config's bridge is the one started"
    );
}

#[test]
fn the_path_probe_finds_handlers_under_the_platform_folders() {
    let bus = PrivateBus::start();
    let fixture = Fixture::new("handler");
    let platform = fixture.platform(&bus);
    let program = fixture.text("bin/eileen-kit");
    let expected = FileHandler { command: format!("{program} %f"), program };
    let handler = platform.path_probe().handler(".eileenkit", SOON);
    assert_eq!(handler, Ok(Some(expected)), "the application the platform's folders register");
}

#[test]
fn a_memory_reading_reads_under_the_platform_root() {
    let bus = PrivateBus::start();
    let fixture = Fixture::new("memory");
    let platform = fixture.platform(&bus);
    let sample = platform.system_memory().unwrap().sample().unwrap();
    assert_eq!(sample.available_mb, 1024, "the fixture's MemAvailable");
    assert_eq!(sample.commit_headroom_mb, 1536, "MemAvailable and SwapFree, the default policy");
    assert!(sample.largest_process.is_none(), "the fixture lists no process");
}

#[test]
fn the_probes_are_made_once_and_each_memory_reading_anew() {
    let bus = PrivateBus::start();
    let fixture = Fixture::new("once");
    let platform = fixture.platform(&bus);
    assert!(Arc::ptr_eq(&platform.machine_probe(), &platform.machine_probe()), "one machine probe");
    assert!(Arc::ptr_eq(&platform.path_probe(), &platform.path_probe()), "one path probe");
    let (first, second) = (platform.system_memory().unwrap(), platform.system_memory().unwrap());
    assert!(!Arc::ptr_eq(&first, &second), "a paging counter for each reading");
}
