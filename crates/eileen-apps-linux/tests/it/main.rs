//! Integration tests of `eileen-apps-linux` through its public API: the app index over the fixture
//! session in `tests/fixtures/session/`, and once over the session the tests run in; the fuzz seed
//! corpus; the opener against a fake `OpenURI` portal and fake D-Bus-activatable apps, the launch
//! of other apps, and opening files with them, against a fake systemd user manager (`launch`,
//! `launch::open_with`), and media sessions against fake
//! MPRIS players, on `eileen-dbus-linux`'s private bus; the recent files over
//! the bookmark files in `tests/fixtures/recent/`; the `Apps` and `RecentSources` implementations
//! over the same fixtures and fakes (`apps`, `recent_sources`); the recent files' watch over lists
//! in scratch folders (`recent_watch`); and the `MediaSessions` conformance suite of
//! `tests/conformance/` on `eileen-platform`'s fake (`conformance`) and on `LinuxMedia` over fake
//! players (`mpris::conformance`). `tests/fixtures/`'s README says how each fixture was made. Linux
//! only, as the crate is. Each module is `cfg(test)`, so clippy holds it to the test rules
//! (`clippy.toml`'s test allowances and `tests_outside_test_module`).

#![cfg(target_os = "linux")]

#[cfg(test)]
mod apps;
#[cfg(test)]
mod conformance;
#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
mod index;
#[cfg(test)]
mod launch;
#[cfg(test)]
mod mpris;
#[cfg(test)]
mod open;
#[cfg(test)]
mod recent;
#[cfg(test)]
mod recent_sources;
#[cfg(test)]
mod recent_watch;
