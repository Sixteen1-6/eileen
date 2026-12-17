//! The `linux_proc_stat` fuzz target of BUILD.md section 4.7.
//! Its input: `/proc/<pid>/stat` into the parser of the Linux caller checks.
//! It fails when `eileen_supervisor::fuzz_entry::linux_proc_stat` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_supervisor::fuzz_entry::linux_proc_stat(data) {
        panic!("{broken}");
    }
});
