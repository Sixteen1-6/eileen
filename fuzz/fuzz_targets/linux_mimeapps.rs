//! The `linux_mimeapps` fuzz target of BUILD.md section 4.7.
//! Its input: a MIME type, an `aliases` file, and `mimeapps.list`, `defaults.list` and
//! `mimeinfo.cache` files, split at NULs, into the path probe's reading of the applications they
//! list for the type (`handler`).
//! It fails when `eileen_shell_linux::fuzz_entry::linux_mimeapps` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_shell_linux::fuzz_entry::linux_mimeapps(data) {
        panic!("{broken}");
    }
});
