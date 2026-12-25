//! The `tool_list` fuzz target, beside those of BUILD.md section 4.7.
//! Its input: what an MCP server that was just installed writes when it is asked for its tools.
//! It fails when `eileen_apps::fuzz_entry::tool_list` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_apps::fuzz_entry::tool_list(data) {
        panic!("{broken}");
    }
});
