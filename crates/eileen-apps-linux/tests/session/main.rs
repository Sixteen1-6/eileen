//! The session tests of `eileen-apps-linux`: the crate against the real services of a desktop
//! session, on the real session bus. The session is the Linux desktop lane's, which
//! `.github/linux-desktop/session.sh` makes, with an MPRIS player (mpv, paused, playing a tone
//! into a null sink) and xdg-desktop-portal with its GTK backend, and they are for it alone: on a
//! developer's own desktop they would play and pause the user's players, and register a URI
//! handler of their own with the user's portal.
//!
//! The lane's workflow, `.github/workflows/linux-desktop.yml`, runs them inside that session with
//! nextest's `linux-session` profile. Every other profile's default filter leaves out
//! `linux_session` modules, except the `owner` profile's `all()`, which takes them: on the owner's
//! Windows PC this binary is empty, and the profile must not run them on a Linux desktop (BUILD.md
//! section 4.7). Linux only, as the crate is. The module is `cfg(test)`, so clippy holds it to the
//! test rules, as in `tests/it`.

#![cfg(target_os = "linux")]

#[cfg(test)]
mod linux_session;
