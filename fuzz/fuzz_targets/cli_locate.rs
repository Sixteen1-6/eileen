//! The `cli_locate` fuzz target for CLI discovery (BUILD.md section 6.5).
//! It covers `claude --version` output, npm shims and `package.json`.
//! It fails when `eileen_harness::fuzz_entry::cli_locate` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_harness::fuzz_entry::cli_locate(data) {
        panic!("{broken}");
    }
});
