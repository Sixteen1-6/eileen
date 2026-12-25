//! Integration tests of the runtime through its public API.

#[cfg(test)]
mod fuzz_corpus;
#[cfg(all(test, unix))]
mod shells;
