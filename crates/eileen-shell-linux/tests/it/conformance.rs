//! The conformance suites of `tests/conformance/` (docs/LINUX.md section 6) on `eileen-platform`'s
//! fakes, the references WP0 keeps beside each trait, and on the Linux backends: the `ShellHost`
//! suite on `FakeShellHost` (`fake`) and on `LinuxShell` through a bridge on the private bus,
//! against the fake logind, GNOME session manager, notification server, `GlobalShortcuts` portal,
//! idle monitor and tray watcher of the clients' own tests, with an autostart folder of its own
//! (`linux`); the `SystemMemory` suite (`memory`) and the `MachineProbe` suite with the power facts
//! (`machine`), each on its fake and on the backend over fixture machines; the `PathProbe` suite
//! (`paths`) on its fake and on `LinuxPathProbe` over real files; the `MachineIdentity` suite
//! (`identity`) on its fake and on `eileen-platform`'s `FileMachineIdentity`, which serves it on
//! Linux, over a root of each test's own; and the `SecretStore` suite (`secret_store`) on its fake
//! and on `LinuxSecretStore` against the fake Secret Service of the store's own tests. The session
//! tests run all but the last two against the desktop lane's real machine and services. A case
//! the fake breaks or cannot run is a finding for WP0, never a case bent to pass.

mod fake;
mod identity;
mod linux;
mod machine;
mod memory;
mod paths;
mod secret_store;

#[path = "../conformance/verdict.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod verdict;

#[path = "../conformance/shell_host.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;
