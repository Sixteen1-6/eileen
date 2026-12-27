//! The `address_bar` fuzz target of BUILD.md section 4.7.
//! Its input: what UI Automation reads from a browser's address bar or its page, into the page's
//! host, which decides the page's category, and its whole address, which the ledger keeps.
//! It fails when `eileen_desktop::fuzz_entry::address_bar` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_desktop::fuzz_entry::address_bar(data) {
        panic!("{broken}");
    }
});
