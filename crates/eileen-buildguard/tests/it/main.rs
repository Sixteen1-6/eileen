//! Integration tests of `eileen-buildguard` through its public API (acceptance 4 of BUILD.md
//! section 6.2): admission with fake memory and a manual clock, a computer with room for more
//! builds and the older guards beside it, the cross-process files, the
//! stale holder, and what a guarded cargo runs in (the kill-on-close job, or on Unix the
//! process group a watchdog kills) and at what priority. Tests that need a second process run
//! this test binary again as a helper (`helper::entry`). Each module is `cfg(test)`, so clippy
//! holds it to the test rules.

#[cfg(test)]
mod admission;
#[cfg(test)]
mod helper;
#[cfg(test)]
mod processes;
#[cfg(test)]
mod roomy;
#[cfg(test)]
mod support;
