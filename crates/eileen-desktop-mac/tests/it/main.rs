//! Integration tests of the Mac's desktop backend: what it reads and does on a real screen, with an
//! app of the tests' own, and how loud the Mac is.

#[cfg(test)]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod mac {
    // nextest runs the tests of a module with this name one at a time (`.config/nextest.toml`).
    mod desktop;
    mod volume;
}
