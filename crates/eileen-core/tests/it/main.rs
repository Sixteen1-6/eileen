//! The registry and `Core::step` against a reference model of the job lifecycle.

#[cfg(test)]
use eileen_core::CorePorts;

#[cfg(test)]
mod job_model;
#[cfg(test)]
mod one_stop;
#[cfg(test)]
#[path = "../../src/tests/scripted.rs"]
mod scripted;
