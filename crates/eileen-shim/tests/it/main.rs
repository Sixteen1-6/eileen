//! Integration tests of `eileen-shim`: the binary end to end. Each module is `cfg(test)`, so
//! clippy holds it to the test rules.

#[cfg(test)]
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod core;
#[cfg(test)]
mod process;
