//! The `pypi_install` fuzz target, beside those of BUILD.md section 4.7.
//! Its input: an approved server on `PyPI`, and what uv writes while it installs it.
//! It fails when `eileen_apps::fuzz_entry::pypi_install` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_apps::fuzz_entry::pypi_install(data) {
        panic!("{broken}");
    }
});
