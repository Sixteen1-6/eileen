//! Integration tests of the HUD crate: its protocol and the demo's story, without a window or a
//! core, and on a Mac the program with its windows.

#[cfg(test)]
mod demo;
#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod mac {
    // nextest runs the tests of a module with this name one at a time (`.config/nextest.toml`).
    mod desktop;
}
