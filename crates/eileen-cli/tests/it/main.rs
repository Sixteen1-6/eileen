//! Integration tests of `eileen-cli`: every command of section 3.5 through the library, and the
//! binary itself. Each module is `cfg(test)`, so clippy holds it to the test rules.

#[cfg(test)]
mod commands;
#[cfg(test)]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod local_time;
#[cfg(test)]
mod process;
#[cfg(test)]
mod run;
