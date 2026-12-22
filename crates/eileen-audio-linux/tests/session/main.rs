//! The session tests of `eileen-audio-linux`: the default microphone, loopback and speakers, as an
//! audio host opens them, against a real audio server, the `pipewire-pulse` of the Linux desktop
//! lane's session, whose default sink and source `.github/linux-desktop/session.sh` makes of null
//! sinks. They play a tone and change the default source, so they are for that session alone: each
//! looks first for the lane's own speakers and microphone as the server's defaults and does nothing
//! where it does not find them, so on a developer's own desktop no tone is heard and no microphone
//! is opened.
//!
//! The lane's workflow, `.github/workflows/linux-desktop.yml`, runs them inside that session with
//! nextest's `linux-session` profile. Every other profile's default filter leaves out
//! `linux_session` modules, except the `owner` profile's `all()`, which takes them: on the owner's
//! Windows PC this binary is empty (BUILD.md section 4.7). `lane` and `tone` are files of
//! `eileen-audioserver-linux`'s session tests, included by `#[path]`: they need no more of that
//! crate than its public API, which this one builds on. They sit under its `tests/session/`, whose
//! changes start the lane. Linux only, as the crate is. The modules are `cfg(test)`, so clippy holds
//! them to the test rules, as in `tests/it`.

#![cfg(target_os = "linux")]

#[cfg(test)]
#[path = "../../../eileen-audioserver-linux/tests/session/lane.rs"]
mod lane;
#[cfg(test)]
mod linux_session;
#[cfg(test)]
#[path = "../../../eileen-audioserver-linux/tests/session/tone.rs"]
mod tone;
