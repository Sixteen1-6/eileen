//! The `ShellHost` conformance suite (`tests/conformance/`, docs/LINUX.md section 6) on
//! `eileen-platform`'s `FakeShellHost` (`fake`), which shows that the suite asks only what the
//! trait documents, and on `LinuxShell` through a bridge on the private bus, against the fake
//! logind, GNOME session manager and notification server of the clients' own tests (`linux`).
//! The session tests run it against the desktop lane's real services. A case the fake breaks or
//! cannot run is a finding for WP0, never a case bent to pass.

mod fake;
mod linux;

#[path = "../conformance/verdict.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod verdict;

#[path = "../conformance/shell_host.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;
