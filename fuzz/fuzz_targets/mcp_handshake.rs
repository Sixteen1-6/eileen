//! The `mcp_handshake` fuzz target for the shim's stdio requests (BUILD.md section 3.3.9).
//! It fails when `eileen_mcp::fuzz_entry::mcp_handshake` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_mcp::fuzz_entry::mcp_handshake(data) {
        panic!("{broken}");
    }
});
