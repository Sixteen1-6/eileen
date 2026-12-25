//! Integration tests of the HUD crate: its protocol and the demo's story, without a window or a
//! core, and on a Mac the program with its windows.

#[cfg(test)]
mod demo;
#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod mac {
    mod desktop;
}
