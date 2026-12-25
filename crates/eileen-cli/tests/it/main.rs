//! Integration tests of `eileen-cli`: every command of section 3.5 through the library, and the
//! binary itself. Each module is `cfg(test)`, so clippy holds it to the test rules.
//!
//! No test here can open a real microphone or speakers: every `eileen` these tests start, and
//! every command line they run in this process, goes through [`support::no_real_device`] first.

#[cfg(test)]
mod commands;
#[cfg(test)]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod local_time;
#[cfg(test)]
mod mesh;
#[cfg(test)]
mod process;
#[cfg(test)]
mod run;
#[cfg(test)]
mod support;
