//! Integration tests of `eileen-core` through its public API: the job registry, and then
//! `Core::step` with many jobs, each against a reference model of the job lifecycle. Each module
//! is `cfg(test)`, so clippy holds it to the test rules.

#[cfg(test)]
mod job_model;
