//! Integration tests of `eileen-audioserver-linux` through its public API: the handshake, the
//! requests after it, the streams and the defaults watch against a fake server on a Unix socket in
//! a folder of each test's own, which a guard removes (`handshake`, `info`, `record`, `playback`,
//! `defaults`, `fake`), and the fuzz seed corpus (`fuzz_corpus`). Linux only, as the crate is. Each
//! module is `cfg(test)`, so clippy holds it to the test rules.

#![cfg(target_os = "linux")]

#[cfg(test)]
mod defaults;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
mod handshake;
#[cfg(test)]
mod info;
#[cfg(test)]
mod playback;
#[cfg(test)]
mod record;
