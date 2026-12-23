//! The session tests of `eileen-audioserver-linux`: the crate against a real audio server, the
//! `pipewire-pulse` of the Linux desktop lane's session, which `.github/linux-desktop/session.sh`
//! makes with two null sinks: Eileen's speakers, and a microphone feed, from whose monitor it
//! remaps the default source. They play a tone, record the default source and change the default
//! sink, so they are for that session alone: each looks first for the lane's own speakers and
//! microphone as the server's defaults and does nothing where it does not find them, so on a
//! developer's own desktop no tone is heard and no microphone is opened.
//!
//! The lane's workflow, `.github/workflows/linux-desktop.yml`, runs them inside that session with
//! nextest's `linux-session` profile. Every other profile's default filter leaves out
//! `linux_session` modules, except the `owner` profile's `all()`, which takes them: on the owner's
//! Windows PC this binary is empty (BUILD.md section 4.7). `tone`, the tone and how a test knows it
//! again, has a test of its own on made samples, which every profile but the lane's runs.
//! `eileen-audio-linux`'s session tests include it and `lane`, which finds the session and puts it
//! back, by `#[path]`, so neither uses anything of this binary but the other. Linux only, as the
//! crate is. The modules are `cfg(test)`, so clippy holds them to the test rules, as in
//! `tests/it`.

#![cfg(target_os = "linux")]

#[cfg(test)]
mod lane;
#[cfg(test)]
mod linux_session;
#[cfg(test)]
mod tone;
