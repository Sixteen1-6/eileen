//! Integration tests of `eileen-contracts` through its public API: one snapshot per module,
//! the text walk, `modules.toml`, the documented wire forms, those of the judge of unnamed speech
//! among them, what a fact leaves out, the call of Codex's hook and the fuzz seed corpora. Each
//! module is `cfg(test)`, so clippy holds it to the test rules (`clippy.toml`'s test allowances
//! and `tests_outside_test_module`).

#[cfg(test)]
mod facts;
#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
mod guard;
#[cfg(test)]
mod modules;
#[cfg(test)]
mod schemas;
#[cfg(test)]
mod text;
#[cfg(test)]
mod unnamed;
#[cfg(test)]
mod wire;
