//! The `session_file` fuzz target of BUILD.md section 4.7.
//! Its input: the file that tells the user's own sessions where Eileen is.
//! It fails when `eileen_contracts::fuzz_entry::session_file` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_contracts::fuzz_entry::session_file(data) {
        panic!("{broken}");
    }
});
