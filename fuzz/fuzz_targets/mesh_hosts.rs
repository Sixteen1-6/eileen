//! Contributed Mesh files, including malformed URLs, source code and binary data.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if let Err(broken) = xtask::fuzz_entry::mesh_hosts(data) {
        panic!("{broken}");
    }
});
