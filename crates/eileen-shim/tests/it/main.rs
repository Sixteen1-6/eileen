//! Integration tests of `eileen-shim`: the binary end to end. Each module is `cfg(test)`, so
//! clippy holds it to the test rules.

#[cfg(all(test, any(windows, target_os = "linux")))]
mod core;
#[cfg(test)]
mod process;
