//! Integration tests of `eileen-desktop` through its public API: the fuzz seed corpora, and on a Mac
//! and on Linux the program itself. Each module is `cfg(test)`, so clippy holds it to the test rules
//! (`clippy.toml`'s test allowances and `tests_outside_test_module`).

#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
#[cfg(target_os = "linux")]
mod linux;
#[cfg(test)]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod mac {
    // nextest runs the tests of a module with this name one at a time (`.config/nextest.toml`).
    mod desktop;
}
