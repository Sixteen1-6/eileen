//! The `linux_desktop_target` fuzz target of BUILD.md section 4.7.
//! Its input: a desktop entry file, into the path probe's reading of what it names
//! (`shortcut_target`) and of the application it starts (`handler`).
//! It fails when `eileen_shell_linux::fuzz_entry::linux_desktop_target` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_shell_linux::fuzz_entry::linux_desktop_target(data) {
        panic!("{broken}");
    }
});
