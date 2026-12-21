//! Integration tests of `eileen-shell-win` through its public API. They make a real tray
//! icon, so the whole binary is in nextest's `desktop` group and runs under `desktop.lock`
//! (BUILD.md sections 4.7 and 6.1). Each module is `cfg(test)`, so clippy holds it to the test
//! rules.

#![cfg(windows)]

#[cfg(test)]
mod desktop;
