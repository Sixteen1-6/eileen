//! The `npm_lock` fuzz target of BUILD.md section 4.7.
//! Its input: the lockfile an approved MCP server's npm install resolves.
//! It fails when `eileen_apps::fuzz_entry::npm_lock` reports a broken invariant.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = eileen_apps::fuzz_entry::npm_lock(data) {
        panic!("{broken}");
    }
});
