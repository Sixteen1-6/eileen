//! Integration tests run the supervised stub on its own and through the worker and brain
//! drivers. They also replay the scripts in `tests/harness-scripts/` and the `stub_script`
//! fuzz corpus. Each module is `cfg(test)` so clippy holds it to the test rules.

#[cfg(test)]
mod brain;
#[cfg(test)]
mod corpus;
#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
mod play;
#[cfg(test)]
mod worker;
