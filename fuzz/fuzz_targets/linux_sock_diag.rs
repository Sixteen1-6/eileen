//! The `linux_sock_diag` fuzz target of BUILD.md section 4.7.
//! Its input: the kernel's `sock_diag` answer into the parser behind `tcp_client_pid`.
//! It fails when `eileen_supervisor::fuzz_entry::linux_sock_diag` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_supervisor::fuzz_entry::linux_sock_diag(data) {
        panic!("{broken}");
    }
});
