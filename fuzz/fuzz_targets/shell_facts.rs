//! The `shell_facts` fuzz target (WP2, BUILD.md section 2.12), which section 4.7 does not list yet.
//! Its input: a worker's shell line and the `.git` file, `HEAD`, `commondir` and configuration that
//! its git commands meet, each after a byte `0xff`.
//! It fails when `eileen_runtime::fuzz_entry::shell_facts` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_runtime::fuzz_entry::shell_facts(data) {
        panic!("{broken}");
    }
});
