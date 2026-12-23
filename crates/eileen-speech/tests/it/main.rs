//! Integration tests of the speech process, without models or audio devices: its pipe protocol,
//! and the binary end to end.

#[cfg(test)]
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod core;
#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
mod process;
