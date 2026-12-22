//! The `recent_xbel` fuzz target of BUILD.md section 4.7.
//! Its input: `recently-used.xbel`, the list of recent files any app of the user's writes, into
//! the reader of its bookmarks.
//! It fails when `eileen_apps_linux::fuzz_entry::recent_xbel` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_apps_linux::fuzz_entry::recent_xbel(data) {
        panic!("{broken}");
    }
});
