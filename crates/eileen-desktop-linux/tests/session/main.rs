//! The session tests of `eileen-desktop-linux`: the program that serves the desktop tools, against
//! the windows of a real app. The session is the Linux desktop lane's, which
//! `.github/linux-desktop/session.sh` makes. They open a window of their own and read the titles of
//! every other one, which a failure prints, so they are for that session alone.
//!
//! The lane's workflow, `.github/workflows/linux-desktop.yml`, runs them inside that session with
//! nextest's `linux-session` profile. Every other profile's default filter leaves out
//! `linux_session` modules, except the `owner` profile's `all()`, which takes them: on the owner's
//! Windows PC this binary is empty (BUILD.md section 4.7). Linux only, as the crate is. The module
//! is `cfg(test)`, so clippy holds it to the test rules, as in `tests/it`.

#![cfg(target_os = "linux")]

#[cfg(test)]
mod linux_session;
