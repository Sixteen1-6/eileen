//! The `thumbnail_text` fuzz target of BUILD.md section 4.7.
//! Its input: a thumbnail's PNG file, from the freedesktop thumbnail cache, into the reader of
//! its text chunks.
//! It fails when `eileen_apps_linux::fuzz_entry::thumbnail_text` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_apps_linux::fuzz_entry::thumbnail_text(data) {
        panic!("{broken}");
    }
});
