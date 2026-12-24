//! The `media_link` fuzz target, beside those of BUILD.md section 4.7.
//! Its input: a link Eileen opens, the title it expects and one a media session shows.
//! It fails when `eileen_apps::fuzz_entry::media_link` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_apps::fuzz_entry::media_link(data) {
        panic!("{broken}");
    }
});
