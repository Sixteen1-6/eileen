//! The `codex_line` fuzz target, which WP3 adds to those of BUILD.md section 4.7.
//! Its input: lines from `codex app-server`.
//! It fails when `eileen_harness::fuzz_entry::codex_line` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_harness::fuzz_entry::codex_line(data) {
        panic!("{broken}");
    }
});
