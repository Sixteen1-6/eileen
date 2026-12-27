//! The registry and `Core::step` against a reference model of the job lifecycle, and the fuzz seeds
//! of the shell reader.

#[cfg(test)]
use eileen_core::CorePorts;

#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
mod job_model;
#[cfg(test)]
mod one_stop;
#[cfg(test)]
#[path = "../../src/tests/scripted.rs"]
mod scripted;
