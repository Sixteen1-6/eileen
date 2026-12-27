//! Integration tests run the supervised stub on its own, through the worker and brain drivers
//! and as the model-alias probe. They also replay the scripts in `tests/harness-scripts/` and
//! the `stub_script` fuzz corpus. Each module is `cfg(test)` so clippy holds it to the test
//! rules.

#[cfg(test)]
mod brain;
#[cfg(test)]
mod bypass;
#[cfg(test)]
mod component;
#[cfg(test)]
mod component_brain;
#[cfg(test)]
mod corpus;
#[cfg(test)]
mod first_turn;
#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
mod guard;
#[cfg(test)]
mod models;
#[cfg(test)]
mod play;
#[cfg(test)]
mod service;
#[cfg(test)]
mod signed_out;
#[cfg(test)]
mod worker;
