//! The `linux_uevent` fuzz target of BUILD.md section 4.7.
//! Its input: a message from the kernel's uevent socket, into the display watch's parser.
//! It fails when `eileen_shell_linux::fuzz_entry::linux_uevent` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_shell_linux::fuzz_entry::linux_uevent(data) {
        panic!("{broken}");
    }
});
