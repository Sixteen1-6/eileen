//! Integration tests of the runtime through its public API.

#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
#[cfg(unix)]
mod shells;
