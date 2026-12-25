//! The `job_log` fuzz target (BUILD.md section 4.7).
//! Its input: the log of a job on GitHub or of a run of the tests.
//! It fails when `xtask::fuzz_entry::job_log` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = xtask::fuzz_entry::job_log(data) {
        panic!("{broken}");
    }
});
