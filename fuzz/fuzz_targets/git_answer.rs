//! The `git_answer` fuzz target, which WP3 adds to those of BUILD.md section 4.7.
//! Its input: what `git config` and `git ls-files` say of a repository.
//! It fails when `eileen_harness::fuzz_entry::git_answer` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_harness::fuzz_entry::git_answer(data) {
        panic!("{broken}");
    }
});
