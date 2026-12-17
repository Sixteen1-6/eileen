//! The `key_chord` fuzz target of BUILD.md section 4.7.
//! Its input: `desktop_press_keys` chord text from a worker into the chord parser and the key
//! policy.
//! It fails when `eileen_desktop::fuzz_entry::key_chord` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_desktop::fuzz_entry::key_chord(data) {
        panic!("{broken}");
    }
});
