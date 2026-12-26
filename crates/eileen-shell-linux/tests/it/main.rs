//! Integration tests of `eileen-shell-linux` through its public API: the probe and the memory
//! sampler over the fixture machines in `tests/fixtures/`, and once over the machine the tests run
//! on, WP0's three fixture machines read as Linux trees, and the fuzz seed corpora; Eileen's
//! autostart entry, in a folder of each test's own that a guard removes; the session's lock state
//! and keeping it awake, against fake logind, GNOME session manager and Inhibit portal services on
//! `eileen-dbus-linux`'s private bus; the notification client against fake servers on the same bus;
//! the power facts over D-Bus against fake daemons there too; the `GlobalShortcuts` client against
//! a fake portal; the tray as a host reads it, with a fake watcher; `ShellHost` through
//! `LinuxShell` on a bridge to that bus, against the same fakes and a fake of GNOME's idle
//! monitor for `watch_input`'s physical activity (`shell_activity`), with the mutes it hands
//! the core (`shell_inputs`), and the shell component there, driven as the runtime drives it
//! (`shell_unmute` has the presses that unmute, `shell_mutes` what it logs), both when their portal crashes, restarts or starts
//! late (`portal_returns`), and with the real core behind `eileen-runtime`'s driver (`core_mute`,
//! on the stand-in ports of `tests/common/`), and inside `eileen run` itself, as the Linux arm of
//! `eileen-cli`'s wiring composes it, in this binary run again and stopped at SIGINT (`run_stop`,
//! which also holds slice S1's stub conversation with the real `eileen` binary, stopped the same
//! way; the desktop lane's forms of the two are `linux_session::run` and
//! `linux_session::conversation`), and slice S1's Claude job in that same `eileen`, with this binary
//! run again as the claude CLI's hands (`run_job`);
//! the `ShellHost`, `SystemMemory`, `MachineProbe`, `PathProbe` and
//! `MachineIdentity` suites of `tests/conformance/` on the fakes and the Linux backends, the last
//! on `eileen-platform`'s `FileMachineIdentity`, the `SecretStore` suite on its fake alone,
//! and this machine's own id, read only (`conformance`, `live`); `MachineProbe` through
//! `LinuxMachineProbe`, its facts within a deadline and its changes from the fake power daemons
//! and, over a fixture tree, from uevents the test sends on sockets it gives the probe
//! (`displays`); the local time zone under a root of each test's own, with this machine's zones as
//! its own `zdump` has them and its local time as its `date` gives it (`zone`); the path probe and
//! its handlers over real trees and fixture XDG folders in folders a guard removes, and the
//! runtime's path classes over the same trees through that probe (`path_classes`); a worker's file
//! tools from the hook the CLI posts, through the run's hooks endpoint and that probe, to the
//! real core's answer (`path_places`); and
//! `eileen run`'s hooks endpoint with the real caller check, for a client this binary starts again
//! in a session's job or in none (`run_admission`), and with the dispatcher's two pipes, all three
//! called from each place a caller can stand, as MACOS.md section 6's table lists them
//! (`run_callers`). Linux only, as the crate is. Each module is `cfg(test)`, so clippy holds it to
//! the test rules (`clippy.toml`'s test allowances and `tests_outside_test_module`).

#![cfg(target_os = "linux")]

#[cfg(test)]
mod autostart;
#[cfg(test)]
mod codeowners;
#[cfg(test)]
mod conformance;
#[cfg(test)]
#[path = "../common/conversation.rs"]
mod conversation;
#[cfg(test)]
mod core_mute;
#[cfg(test)]
#[path = "../common/core_ports.rs"]
mod core_ports;
#[cfg(test)]
mod displays;
#[cfg(test)]
mod fixture_shapes;
#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
mod handlers;
#[cfg(test)]
mod keep_awake;
#[cfg(test)]
mod live;
#[cfg(test)]
mod machine_probe;
#[cfg(test)]
mod machines;
#[cfg(test)]
mod memory;
#[cfg(test)]
mod notifications;
#[cfg(test)]
#[path = "../common/on_bus.rs"]
mod on_bus;
#[cfg(test)]
mod path_classes;
#[cfg(test)]
mod path_places;
#[cfg(test)]
mod paths;
#[cfg(test)]
mod portal_returns;
#[cfg(test)]
mod run_admission;
#[cfg(test)]
mod run_callers;
#[cfg(test)]
mod run_job;
#[cfg(test)]
mod run_stop;
#[cfg(test)]
mod session_lock;
#[cfg(test)]
mod shell_activity;
#[cfg(test)]
mod shell_component;
#[cfg(test)]
mod shell_host;
#[cfg(test)]
mod shell_inputs;
#[cfg(test)]
mod shell_mutes;
#[cfg(test)]
mod shell_shortcuts;
#[cfg(test)]
mod shell_unmute;
#[cfg(test)]
mod shortcuts;
#[cfg(test)]
mod tray;
#[cfg(test)]
mod tree;
#[cfg(test)]
mod upower;
#[cfg(test)]
mod zone;
