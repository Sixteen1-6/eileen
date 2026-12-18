//! Integration tests of `eileen-supervisor` through its public API: the seed corpora of the
//! fuzz targets of the Linux caller checks, which replay on Linux only, where their entries are
//! built. The process tests are the crate's unit tests (`src/tests`), since they run the unit
//! test binary again as a helper child. Each module is `cfg(test)`, so clippy holds it to the
//! test rules (`clippy.toml`'s test allowances and `tests_outside_test_module`).

#[cfg(test)]
#[cfg(target_os = "linux")]
mod fuzz_corpus;
