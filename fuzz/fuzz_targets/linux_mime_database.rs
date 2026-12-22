//! The `linux_mime_database` fuzz target of BUILD.md section 4.7.
//! Its input: an extension and shared-mime-info's `globs2`, `aliases` and `subclasses` files,
//! split at NULs, into the MIME database's reading behind the path probe's `handler`.
//! It fails when `eileen_shell_linux::fuzz_entry::linux_mime_database` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_shell_linux::fuzz_entry::linux_mime_database(data) {
        panic!("{broken}");
    }
});
