//! The `resolve_settings` fuzz target, beside those of BUILD.md section 4.7.
//! Its input: the settings file Resolve writes.
//! It fails when `eileen_apps::fuzz_entry::resolve_settings` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_apps::fuzz_entry::resolve_settings(data) {
        panic!("{broken}");
    }
});
