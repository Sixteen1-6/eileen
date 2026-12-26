//! Integration tests of `eileen-audio-linux` through its public API: the `RealtimeKit` client
//! against a fake rtkit on `eileen-dbus-linux`'s private bus, and `AudioEndpoints` through
//! `LinuxAudioEndpoints` on a bridge to that bus, against the same fake and a fake audio server
//! on a Unix socket (`audio_server`), there and in the `AudioEndpoints` suite of
//! `tests/conformance/`, which runs on `FakeAudioEndpoints` too (`conformance`), and the streams
//! against the same fake audio server (`streams`), with their threads raised (`audio_threads`), and
//! what a child of such a process keeps of its limits. nextest runs each test in a process of its own,
//! so the `RLIMIT_RTTIME` bound a promotion sets stays in that test's process. Linux only, as the
//! crate is. Each module is `cfg(test)`, so clippy holds it to the test rules (`clippy.toml`'s
//! test allowances and `tests_outside_test_module`).

#![cfg(target_os = "linux")]

#[cfg(test)]
mod audio_server;
#[cfg(test)]
mod audio_threads;
#[cfg(test)]
mod conformance;
#[cfg(test)]
mod endpoints;
#[cfg(test)]
mod rtkit;
#[cfg(test)]
mod streams;
#[cfg(test)]
mod thread;
